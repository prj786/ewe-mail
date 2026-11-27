//! IMAP with async-imap (docs/PLAN.md §4.3): TLS from the first byte on 993,
//! STARTTLS when the record says so, plain only to loopback with
//! `EWE_MAIL_INSECURE=1`. One `Conn` is one command connection; the IDLE
//! watcher opens its own. Every command has a time limit. The list fetch
//! takes each message's whole header block, so the metadata goes through
//! the same mail-parser path as an opened message.

use std::collections::HashSet;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};
use std::time::Duration;

use async_imap::imap_proto::rfc4315::UidSetMember;
use async_imap::imap_proto::{
    AttributeValue, BodyStructure, ContentEncoding, MessageSection, NameAttribute, Response,
    ResponseCode, SectionPath, Status,
};
use async_imap::types::{Capability, Fetch, Flag, Name};
use async_imap::{Client, Session};
use base64::Engine;
use futures_util::TryStreamExt;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;

use crate::accounts::ImapRecord;
use crate::cache::MetaRow;
use crate::types::Folder;
use crate::{clean, mime};

pub const CONNECT_LIMIT: Duration = Duration::from_secs(15);
pub const COMMAND_LIMIT: Duration = Duration::from_secs(60);
/// How many messages one list window takes from the server.
pub const WINDOW: u32 = 100;
const SNIPPET_BYTES: usize = 600;

// ── the stream ──────────────────────────────────────────────────────────────

/// A plain or a TLS socket, one type for async-imap.
pub enum Stream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Stream::Plain(_) => "Stream::Plain",
            Stream::Tls(_) => "Stream::Tls",
        })
    }
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_flush(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

fn tls_connector() -> TlsConnector {
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    let config = CONFIG.get_or_init(|| {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        Arc::new(
            rustls::ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    });
    TlsConnector::from(config.clone())
}

async fn wrap_tls(tcp: TcpStream, host: &str) -> Result<Stream, Fail> {
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| Fail::Network(format!("\"{host}\" is not a host name TLS can check.")))?;
    let tls = tokio::time::timeout(CONNECT_LIMIT, tls_connector().connect(name, tcp))
        .await
        .map_err(|_| {
            Fail::Network(format!(
                "The connection to {host} could not be secured in time."
            ))
        })?
        .map_err(|e| {
            Fail::Network(format!(
                "The connection to {host} could not be secured: {e}"
            ))
        })?;
    Ok(Stream::Tls(Box::new(tls)))
}

// ── errors ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// the server is not there, or stopped answering
    Network(String),
    /// LOGIN was refused
    Auth,
    /// a NO/BAD for something else
    Server(String),
}

impl Fail {
    pub fn sentence(&self, email: &str, host: &str) -> String {
        match self {
            Fail::Network(_) => format!("Could not reach the mail server {host}."),
            Fail::Auth => format!("The server rejected the password for {email}."),
            Fail::Server(m) => format!("The mail server answered with an error: {m}"),
        }
    }
}

impl From<async_imap::error::Error> for Fail {
    fn from(e: async_imap::error::Error) -> Fail {
        use async_imap::error::Error as E;
        match e {
            E::Io(e) => Fail::Network(e.to_string()),
            E::ConnectionLost => Fail::Network("connection lost".into()),
            E::No(m) | E::Bad(m) => Fail::Server(one_line(&m)),
            other => Fail::Server(one_line(&other.to_string())),
        }
    }
}

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Fail {
        Fail::Network(e.to_string())
    }
}

fn one_line(s: &str) -> String {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    t.chars().take(200).collect()
}

async fn limited<T, E: Into<Fail>>(
    fut: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, Fail> {
    match tokio::time::timeout(COMMAND_LIMIT, fut).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(e.into()),
        Err(_) => Err(Fail::Network("the server did not answer in time".into())),
    }
}

// ── small helpers ───────────────────────────────────────────────────────────

/// `1,2,3,7,8` → `1:3,7:8`.
pub fn uid_set(uids: &[u32]) -> String {
    let mut v: Vec<u32> = uids.to_vec();
    v.sort_unstable();
    v.dedup();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let start = v[i];
        let mut end = start;
        while i + 1 < v.len() && v[i + 1] == end + 1 {
            i += 1;
            end = v[i];
        }
        out.push(if start == end {
            start.to_string()
        } else {
            format!("{start}:{end}")
        });
        i += 1;
    }
    out.join(",")
}

/// An IMAP quoted string.
pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The role of a mailbox from its SPECIAL-USE attributes, else from the
/// names servers without the extension tend to use (§4.3).
pub fn role_of(attrs: &[String], name: &str) -> &'static str {
    for a in attrs {
        match a.to_ascii_lowercase().as_str() {
            "\\sent" => return "sent",
            "\\drafts" => return "drafts",
            "\\trash" => return "trash",
            "\\junk" => return "spam",
            "\\archive" => return "archive",
            "\\all" => return "all",
            "\\flagged" => return "starred",
            _ => {}
        }
    }
    let last = name
        .rsplit(['/', '.'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase();
    if name.eq_ignore_ascii_case("inbox") {
        return "inbox";
    }
    match last.as_str() {
        "sent" | "sent items" | "sent messages" | "sent mail" => "sent",
        "drafts" | "draft" => "drafts",
        "trash" | "deleted items" | "deleted messages" | "deleted" | "bin" => "trash",
        "junk" | "spam" | "junk e-mail" | "junk email" => "spam",
        "archive" | "archives" | "all mail" if last != "all mail" => "archive",
        "all mail" => "all",
        _ => "",
    }
}

fn walk<'a>(
    bs: &'a BodyStructure<'a>,
    path: &mut Vec<u32>,
    out: &mut Vec<(Vec<u32>, &'a BodyStructure<'a>)>,
) {
    match bs {
        BodyStructure::Multipart { bodies, .. } => {
            for (i, b) in bodies.iter().enumerate() {
                path.push(i as u32 + 1);
                walk(b, path, out);
                path.pop();
            }
        }
        other => out.push((path.clone(), other)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetPart {
    pub section: Vec<u32>,
    pub base64: bool,
    pub qp: bool,
    pub html: bool,
}

/// From a BODYSTRUCTURE: does the message carry a real attachment, and
/// which leaf holds the text a snippet comes from.
pub fn inspect(bs: &BodyStructure<'_>) -> (bool, Option<SnippetPart>) {
    let mut leaves = Vec::new();
    let mut path = Vec::new();
    walk(bs, &mut path, &mut leaves);
    let mut has_attachment = false;
    let mut text: Option<SnippetPart> = None;
    let mut html: Option<SnippetPart> = None;
    for (p, leaf) in leaves {
        let section = if p.is_empty() { vec![1] } else { p };
        match leaf {
            BodyStructure::Text { common, other, .. } => {
                let disp = common
                    .disposition
                    .as_ref()
                    .map(|d| d.ty.to_ascii_lowercase())
                    .unwrap_or_default();
                let sub = common.ty.subtype.to_ascii_lowercase();
                if disp == "attachment" {
                    has_attachment = true;
                    continue;
                }
                let part = SnippetPart {
                    section,
                    base64: matches!(other.transfer_encoding, ContentEncoding::Base64),
                    qp: matches!(other.transfer_encoding, ContentEncoding::QuotedPrintable),
                    html: sub == "html",
                };
                if sub == "plain" && text.is_none() {
                    text = Some(part);
                } else if sub == "html" && html.is_none() {
                    html = Some(part);
                }
            }
            BodyStructure::Basic { common, other, .. } => {
                let disp = common
                    .disposition
                    .as_ref()
                    .map(|d| d.ty.to_ascii_lowercase())
                    .unwrap_or_default();
                let ty = common.ty.ty.to_ascii_lowercase();
                let inline_picture = ty == "image" && other.id.is_some() && disp != "attachment";
                if ty == "application" && common.ty.subtype.eq_ignore_ascii_case("pgp-signature") {
                    continue;
                }
                if !inline_picture {
                    has_attachment = true;
                }
            }
            BodyStructure::Message { .. } => has_attachment = true,
            BodyStructure::Multipart { .. } => {}
        }
    }
    (has_attachment, text.or(html))
}

fn flags_of(f: &Fetch) -> (bool, bool) {
    let mut seen = false;
    let mut flagged = false;
    for fl in f.flags() {
        match fl {
            Flag::Seen => seen = true,
            Flag::Flagged => flagged = true,
            _ => {}
        }
    }
    (!seen, flagged)
}

/// A snippet from the first bytes of a text part.
pub fn decode_snippet(data: &[u8], part: &SnippetPart) -> String {
    let bytes: Vec<u8> = if part.base64 {
        let clean: Vec<u8> = data
            .iter()
            .copied()
            .filter(|b| !b.is_ascii_whitespace())
            .collect();
        let cut = clean.len() / 4 * 4;
        base64::engine::general_purpose::STANDARD
            .decode(&clean[..cut])
            .unwrap_or_default()
    } else if part.qp {
        qp_decode(data)
    } else {
        data.to_vec()
    };
    let text = String::from_utf8_lossy(&bytes);
    let text = if part.html {
        clean::html_to_text(&text)
    } else {
        text.into_owned()
    };
    clean::snippet(&text, 200)
}

fn qp_decode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'=' {
            if data.get(i + 1) == Some(&b'\r') && data.get(i + 2) == Some(&b'\n') {
                i += 3;
                continue;
            }
            if data.get(i + 1) == Some(&b'\n') {
                i += 2;
                continue;
            }
            if let Some(h) = data
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(h);
                i += 3;
                continue;
            }
            // a cut-off escape at the end of the window
            break;
        }
        out.push(data[i]);
        i += 1;
    }
    out
}

fn expand(set: &[UidSetMember]) -> Vec<u32> {
    let mut out = Vec::new();
    for m in set {
        match m {
            UidSetMember::Uid(u) => out.push(*u),
            UidSetMember::UidRange(r) => out.extend(r.clone().take(10_000)),
        }
    }
    out
}

// ── the connection ──────────────────────────────────────────────────────────

pub struct Selected {
    pub uidvalidity: u32,
    pub uidnext: u32,
    pub exists: u32,
}

pub struct Conn {
    session: Session<Stream>,
    caps: HashSet<String>,
    selected: Option<String>,
    pub host: String,
    pub email: String,
}

impl Conn {
    /// Connect and log in. The password is used here and dropped.
    pub async fn connect(rec: &ImapRecord, password: &str) -> Result<Conn, Fail> {
        let host = rec.host.as_str();
        let insecure = crate::smtp::insecure_ok(host);
        let tcp = tokio::time::timeout(CONNECT_LIMIT, TcpStream::connect((host, rec.port)))
            .await
            .map_err(|_| Fail::Network(format!("{host} did not answer in time")))?
            .map_err(|e| Fail::Network(e.to_string()))?;
        let client = if rec.starttls {
            let mut plain = Client::new(Stream::Plain(tcp));
            limited(plain.read_response())
                .await?
                .ok_or_else(|| Fail::Network("no greeting".into()))?;
            limited(plain.run_command_and_check_ok("STARTTLS", None)).await?;
            let Stream::Plain(tcp) = plain.into_inner() else {
                unreachable!()
            };
            let tls = wrap_tls(tcp, host).await?;
            Client::new(tls)
        } else if insecure {
            let mut plain = Client::new(Stream::Plain(tcp));
            limited(plain.read_response())
                .await?
                .ok_or_else(|| Fail::Network("no greeting".into()))?;
            plain
        } else {
            let mut tls = Client::new(wrap_tls(tcp, host).await?);
            limited(tls.read_response())
                .await?
                .ok_or_else(|| Fail::Network("no greeting".into()))?;
            tls
        };
        let session =
            match tokio::time::timeout(COMMAND_LIMIT, client.login(&rec.user, password)).await {
                Ok(Ok(s)) => s,
                Ok(Err((e, _client))) => {
                    return Err(match e {
                        async_imap::error::Error::No(_) => Fail::Auth,
                        other => other.into(),
                    })
                }
                Err(_) => return Err(Fail::Network("the login did not answer in time".into())),
            };
        let mut conn = Conn {
            session,
            caps: HashSet::new(),
            selected: None,
            host: host.to_string(),
            email: rec.from_email(),
        };
        let caps = limited(conn.session.capabilities()).await?;
        conn.caps = caps
            .iter()
            .map(|c| match c {
                Capability::Imap4rev1 => "IMAP4REV1".to_string(),
                Capability::Auth(a) => format!("AUTH={}", a.to_ascii_uppercase()),
                Capability::Atom(a) => a.to_ascii_uppercase(),
            })
            .collect();
        Ok(conn)
    }

    pub fn has(&self, cap: &str) -> bool {
        self.caps.contains(&cap.to_ascii_uppercase())
    }

    /// `LIST "" "*"` with SPECIAL-USE, counts by STATUS, roles filled in.
    pub async fn folders(&mut self, account: &str) -> Result<Vec<Folder>, Fail> {
        let names: Vec<Name> = limited(async {
            let stream = self.session.list(Some(""), Some("*")).await?;
            stream.try_collect::<Vec<Name>>().await
        })
        .await?;
        let mut out: Vec<Folder> = Vec::new();
        let mut seen_roles: HashSet<&'static str> = HashSet::new();
        for n in &names {
            let attrs: Vec<String> = n
                .attributes()
                .iter()
                .map(|a| match a {
                    NameAttribute::NoInferiors => "\\Noinferiors".to_string(),
                    NameAttribute::NoSelect => "\\Noselect".to_string(),
                    NameAttribute::Marked => "\\Marked".to_string(),
                    NameAttribute::Unmarked => "\\Unmarked".to_string(),
                    NameAttribute::All => "\\All".to_string(),
                    NameAttribute::Archive => "\\Archive".to_string(),
                    NameAttribute::Drafts => "\\Drafts".to_string(),
                    NameAttribute::Flagged => "\\Flagged".to_string(),
                    NameAttribute::Junk => "\\Junk".to_string(),
                    NameAttribute::Sent => "\\Sent".to_string(),
                    NameAttribute::Trash => "\\Trash".to_string(),
                    other => format!("{other:?}"),
                })
                .collect();
            if attrs.iter().any(|a| a == "\\Noselect") {
                continue;
            }
            let name = n.name().to_string();
            let delim = n.delimiter().unwrap_or("/").to_string();
            let depth = if delim.is_empty() {
                0
            } else {
                name.matches(delim.as_str()).count() as i64
            };
            let mut role = role_of(&attrs, &name);
            if !role.is_empty() && !seen_roles.insert(role) {
                role = ""; // one folder per role; a second "Sent" is just a folder
            }
            let shown = if role == "inbox" {
                "Inbox".to_string()
            } else {
                name.rsplit(delim.as_str())
                    .next()
                    .unwrap_or(&name)
                    .to_string()
            };
            out.push(Folder {
                account: account.to_string(),
                id: name,
                name: shown,
                role: role.to_string(),
                unread: 0,
                total: -1,
                depth,
            });
        }
        for f in out.iter_mut() {
            if let Ok(mb) = limited(self.session.status(&f.id, "(MESSAGES UNSEEN)")).await {
                f.total = mb.exists as i64;
                f.unread = mb.unseen.unwrap_or(0) as i64;
            }
        }
        // STATUS leaves no mailbox selected; the next select re-selects
        self.selected = None;
        Ok(out)
    }

    pub async fn select(&mut self, folder: &str) -> Result<Selected, Fail> {
        let mb = limited(self.session.select(folder)).await?;
        self.selected = Some(folder.to_string());
        Ok(Selected {
            uidvalidity: mb.uid_validity.unwrap_or(0),
            uidnext: mb.uid_next.unwrap_or(mb.exists + 1),
            exists: mb.exists,
        })
    }

    pub async fn ensure_selected(&mut self, folder: &str) -> Result<(), Fail> {
        if self.selected.as_deref() != Some(folder) {
            self.select(folder).await?;
        }
        Ok(())
    }

    pub async fn unseen_count(&mut self) -> Result<u32, Fail> {
        let set = limited(self.session.uid_search("UNSEEN")).await?;
        Ok(set.len() as u32)
    }

    /// The list window: flags, size, structure and the header block.
    pub async fn fetch_meta(
        &mut self,
        set: &str,
        account: &str,
        folder: &str,
    ) -> Result<(Vec<MetaRow>, Vec<(u32, SnippetPart)>), Fail> {
        let fetches: Vec<Fetch> = limited(async {
            let stream = self
                .session
                .uid_fetch(
                    set,
                    "(UID FLAGS RFC822.SIZE BODYSTRUCTURE BODY.PEEK[HEADER])",
                )
                .await?;
            stream.try_collect::<Vec<Fetch>>().await
        })
        .await?;
        let mut rows = Vec::new();
        let mut snippets = Vec::new();
        for f in &fetches {
            let Some(uid) = f.uid else {
                continue;
            };
            let header = f.header().unwrap_or(b"");
            let p = mime::parse(header);
            let (unread, starred) = flags_of(f);
            let (has_attachment, part) = f.bodystructure().map(inspect).unwrap_or((false, None));
            if let Some(part) = part {
                snippets.push((uid, part));
            }
            rows.push(MetaRow {
                account: account.to_string(),
                folder: folder.to_string(),
                uid,
                message_id: p.message_id,
                in_reply_to: p.in_reply_to,
                references: p.references,
                subject: p.subject,
                from: p.from,
                date: if p.date != 0 {
                    p.date
                } else {
                    f.internal_date().map(|d| d.timestamp_millis()).unwrap_or(0)
                },
                unread,
                starred,
                has_attachment,
                snippet: String::new(),
            });
        }
        Ok((rows, snippets))
    }

    /// Flags of a UID range → (uid, unread, starred); a UID that is missing
    /// from the answer is gone from the folder.
    pub async fn fetch_flags(&mut self, set: &str) -> Result<Vec<(u32, bool, bool)>, Fail> {
        let fetches: Vec<Fetch> = limited(async {
            let stream = self.session.uid_fetch(set, "(UID FLAGS)").await?;
            stream.try_collect::<Vec<Fetch>>().await
        })
        .await?;
        Ok(fetches
            .iter()
            .filter_map(|f| {
                let (unread, starred) = flags_of(f);
                f.uid.map(|u| (u, unread, starred))
            })
            .collect())
    }

    /// The first bytes of each message's text part, one FETCH per distinct
    /// section (usually one or two).
    pub async fn fetch_snippets(&mut self, parts: &[(u32, SnippetPart)]) -> Vec<(u32, String)> {
        let mut by_section: Vec<(Vec<u32>, Vec<u32>)> = Vec::new(); // (section, uids)
        for (uid, p) in parts {
            match by_section.iter_mut().find(|(s, _)| *s == p.section) {
                Some((_, uids)) => uids.push(*uid),
                None => by_section.push((p.section.clone(), vec![*uid])),
            }
        }
        let mut out = Vec::new();
        for (section, uids) in by_section {
            let sec = section
                .iter()
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(".");
            let query = format!("(UID BODY.PEEK[{sec}]<0.{SNIPPET_BYTES}>)");
            let path = SectionPath::Part(section.clone(), None);
            for chunk in uids.chunks(200) {
                let fetched: Result<Vec<Fetch>, Fail> = limited(async {
                    let stream = self.session.uid_fetch(uid_set(chunk), &query).await?;
                    stream.try_collect::<Vec<Fetch>>().await
                })
                .await;
                let Ok(fetched) = fetched else {
                    continue;
                };
                for f in &fetched {
                    let Some(uid) = f.uid else {
                        continue;
                    };
                    let Some(part) = parts.iter().find(|(u, _)| *u == uid).map(|(_, p)| p) else {
                        continue;
                    };
                    if let Some(data) = f.section(&path) {
                        out.push((uid, decode_snippet(data, part)));
                    }
                }
            }
        }
        out
    }

    /// The whole message, without marking it read → (bytes, unread, starred).
    pub async fn fetch_raw(&mut self, uid: u32) -> Result<(Vec<u8>, bool, bool), Fail> {
        let fetches: Vec<Fetch> = limited(async {
            let stream = self
                .session
                .uid_fetch(uid.to_string(), "(UID FLAGS BODY.PEEK[])")
                .await?;
            stream.try_collect::<Vec<Fetch>>().await
        })
        .await?;
        let f = fetches
            .iter()
            .find(|f| f.uid == Some(uid))
            .ok_or_else(|| Fail::Server("that message is no longer in the folder".into()))?;
        let (unread, starred) = flags_of(f);
        Ok((f.body().unwrap_or(b"").to_vec(), unread, starred))
    }

    /// `UID STORE ±FLAGS (\Seen | \Flagged)`.
    pub async fn store(&mut self, set: &str, flag: &str, add: bool) -> Result<(), Fail> {
        let q = format!("{}FLAGS.SILENT ({flag})", if add { "+" } else { "-" });
        limited(async {
            let stream = self.session.uid_store(set, &q).await?;
            stream.try_collect::<Vec<Fetch>>().await
        })
        .await?;
        Ok(())
    }

    /// Run one command and read its answers, collecting a COPYUID when the
    /// server gives one (RFC 4315; MOVE puts it in an untagged OK, RFC 6851).
    async fn command_copyuid(&mut self, command: &str) -> Result<Vec<u32>, Fail> {
        let id = limited(self.session.run_command(command)).await?;
        let mut copied: Vec<u32> = Vec::new();
        loop {
            let res = limited(self.session.read_response())
                .await?
                .ok_or(Fail::Network("connection lost".into()))?;
            match res.parsed() {
                Response::Done {
                    tag,
                    status,
                    outcome,
                } if *tag == id => {
                    if let Some(ResponseCode::CopyUid(_, _, dst)) = &outcome.code {
                        copied = expand(dst);
                    }
                    return match status {
                        Status::Ok => Ok(copied),
                        _ => Err(Fail::Server(one_line(
                            outcome.information.as_deref().unwrap_or("refused"),
                        ))),
                    };
                }
                Response::Data { outcome, .. } => {
                    if let Some(ResponseCode::CopyUid(_, _, dst)) = &outcome.code {
                        copied = expand(dst);
                    }
                }
                _ => {}
            }
        }
    }

    /// Move messages to another mailbox → their UIDs there (empty when the
    /// server did not say).
    pub async fn move_to(&mut self, set: &str, dest: &str) -> Result<Vec<u32>, Fail> {
        if self.has("MOVE") {
            return self
                .command_copyuid(&format!("UID MOVE {set} {}", quote(dest)))
                .await;
        }
        let copied = self
            .command_copyuid(&format!("UID COPY {set} {}", quote(dest)))
            .await?;
        self.store(set, "\\Deleted", true).await?;
        if self.has("UIDPLUS") {
            limited(async {
                let stream = self.session.uid_expunge(set).await?;
                stream.try_collect::<Vec<_>>().await
            })
            .await?;
        } else {
            limited(async {
                let stream = self.session.expunge().await?;
                stream.try_collect::<Vec<_>>().await
            })
            .await?;
        }
        Ok(copied)
    }

    /// `APPEND` with `\Seen` (a sent copy).
    pub async fn append(&mut self, folder: &str, raw: &[u8]) -> Result<(), Fail> {
        limited(self.session.append(folder, Some("(\\Seen)"), None, raw)).await?;
        Ok(())
    }

    /// `UID SEARCH` in the selected mailbox, newest UIDs first.
    pub async fn search(&mut self, criteria: &str) -> Result<Vec<u32>, Fail> {
        let set = limited(self.session.uid_search(criteria)).await?;
        let mut v: Vec<u32> = set.into_iter().collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        Ok(v)
    }

    /// Free text search: Gmail's own syntax on Gmail-hosted IMAP, TEXT else.
    pub async fn search_text(&mut self, q: &str) -> Result<Vec<u32>, Fail> {
        let quoted = quote(q);
        if self.has("X-GM-EXT-1") {
            if let Ok(v) = self.search(&format!("X-GM-RAW {quoted}")).await {
                return Ok(v);
            }
        }
        if q.is_ascii() {
            return self.search(&format!("TEXT {quoted}")).await;
        }
        match self.search(&format!("CHARSET UTF-8 TEXT {quoted}")).await {
            Ok(v) => Ok(v),
            Err(_) => self.search(&format!("TEXT {quoted}")).await,
        }
    }

    /// Wait for the server to say something about the selected mailbox
    /// (IDLE, re-issued by the caller every 25 min) → (self, something came).
    pub async fn idle(self, dur: Duration) -> Result<(Conn, bool), Fail> {
        let Conn {
            session,
            caps,
            selected,
            host,
            email,
        } = self;
        let mut handle = session.idle();
        handle.init().await?;
        let changed = {
            let (fut, _stop) = handle.wait_with_timeout(dur);
            matches!(
                fut.await?,
                async_imap::extensions::idle::IdleResponse::NewData(_)
            )
        };
        let session = limited(handle.done()).await?;
        Ok((
            Conn {
                session,
                caps,
                selected,
                host,
                email,
            },
            changed,
        ))
    }

    pub async fn noop(&mut self) -> Result<(), Fail> {
        limited(self.session.noop()).await
    }

    pub async fn logout(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(5), self.session.logout()).await;
    }
}

/// `BODY[HEADER]` is what `fetch.header()` reads; this keeps the compiler
/// honest about the section type we rely on.
#[allow(dead_code)]
const HEADER_SECTION: SectionPath = SectionPath::Full(MessageSection::Header);

#[allow(dead_code)]
fn _attribute_type_check(_: &AttributeValue<'_>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uid_sets_compress() {
        assert_eq!(uid_set(&[3, 1, 2, 7, 8, 10]), "1:3,7:8,10");
        assert_eq!(uid_set(&[5]), "5");
        assert_eq!(uid_set(&[]), "");
    }

    #[test]
    fn quoting_and_roles() {
        assert_eq!(quote(r#"a"b\c"#), r#""a\"b\\c""#);
        assert_eq!(role_of(&["\\Sent".into()], "Whatever"), "sent");
        assert_eq!(role_of(&[], "INBOX"), "inbox");
        assert_eq!(role_of(&[], "Sent Items"), "sent");
        assert_eq!(role_of(&[], "INBOX/Deleted Items"), "trash");
        assert_eq!(role_of(&[], "Junk"), "spam");
        assert_eq!(role_of(&[], "[Gmail]/All Mail"), "all");
        assert_eq!(role_of(&[], "Lists"), "");
    }

    #[test]
    fn snippets_decode() {
        let plain = SnippetPart {
            section: vec![1],
            base64: false,
            qp: false,
            html: false,
        };
        assert_eq!(decode_snippet(b"Hello\r\n  world", &plain), "Hello world");
        let qp = SnippetPart {
            qp: true,
            ..plain.clone()
        };
        assert_eq!(decode_snippet(b"caf=C3=A9 =\r\nok=4", &qp), "café ok");
        let b64 = SnippetPart {
            base64: true,
            ..plain.clone()
        };
        assert_eq!(decode_snippet(b"SGVsbG8gd29y\r\nbGQ", &b64), "Hello wor");
        let html = SnippetPart {
            html: true,
            ..plain
        };
        assert_eq!(decode_snippet(b"<p>Hi <b>there</b></p>", &html), "Hi there");
    }
}
