//! MIME in and out (docs/PLAN.md §4.5): a raw message parsed with mail-parser
//! into the fields the window shows, and a new message built with lettre —
//! one builder for SMTP and for Gmail's `raw`. The parse is the same for a
//! message from IMAP and one from Gmail: both hand over RFC 5322 bytes.

use std::collections::HashMap;

use base64::Engine;
use mail_parser::{MessageParser, PartKind};

use crate::clean;
use crate::types::{AttachmentInfo, Message, Person};

/// One attachment, with its bytes (kept out of `Message`).
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    pub info: AttachmentInfo,
    pub cid: String,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for Attachment {
    // what the mail says (people, subject, text) stays out of `{:?}`
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attachment")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

/// Everything a parse yields. `html` is the raw HTML — `to_message` cleans
/// it; the raw form is what a snippet or a forward needs.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Parsed {
    pub message_id: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub from: Person,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    pub reply_to: Vec<Person>,
    pub subject: String,
    pub date: i64,
    pub text: String,
    pub html: Option<String>,
    pub attachments: Vec<Attachment>,
    pub unsubscribe: String,
}

impl std::fmt::Debug for Parsed {
    // what the mail says (people, subject, text) stays out of `{:?}`
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parsed")
            .field("date", &self.date)
            .finish_non_exhaustive()
    }
}

fn people(list: Option<mail_parser::AddressList<'_>>) -> Vec<Person> {
    let Some(list) = list else {
        return vec![];
    };
    let mut out: Vec<Person> = Vec::new();
    for mb in list.mailboxes() {
        let Some(addr) = mb.address() else {
            continue;
        };
        let p = Person::new(mb.name().unwrap_or(""), addr);
        if !out.iter().any(|q| q.email == p.email) {
            out.push(p);
        }
    }
    out
}

fn text_list(list: Option<mail_parser::TextList<'_>>) -> Vec<String> {
    list.map(|l| {
        l.iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(angle)
            .collect()
    })
    .unwrap_or_default()
}

/// Message ids are compared with their angle brackets on.
fn angle(id: &str) -> String {
    let id = id.trim();
    if id.starts_with('<') {
        id.to_string()
    } else {
        format!("<{id}>")
    }
}

/// `List-Unsubscribe: <mailto:…>, <https://…>` — the first usable URL,
/// https before mailto (one click, nothing sent).
fn unsubscribe_of(raw: &str) -> String {
    let mut best = String::new();
    for part in raw.split(',') {
        let u = part
            .trim()
            .trim_start_matches('<')
            .trim_end_matches('>')
            .trim();
        let l = u.to_ascii_lowercase();
        if l.starts_with("https://") || l.starts_with("http://") {
            return u.to_string();
        }
        if l.starts_with("mailto:") && best.is_empty() {
            best = u.to_string();
        }
    }
    best
}

pub fn parse(raw: &[u8]) -> Parsed {
    let Some(m) = MessageParser::default().parse(raw) else {
        return Parsed::default();
    };
    let mut p = Parsed {
        message_id: m.message_id().map(angle).unwrap_or_default(),
        in_reply_to: text_list(m.in_reply_to())
            .first()
            .cloned()
            .unwrap_or_default(),
        references: text_list(m.references()),
        from: people(m.from()).into_iter().next().unwrap_or_default(),
        to: people(m.to()),
        cc: people(m.cc()),
        bcc: people(m.bcc()),
        reply_to: people(m.reply_to()),
        subject: m.subject().unwrap_or("").trim().to_string(),
        date: m.date().map(|d| d.to_timestamp() * 1000).unwrap_or(0),
        ..Parsed::default()
    };
    if p.from.email.is_empty() {
        p.from = people(m.sender()).into_iter().next().unwrap_or_default();
    }
    if let Some(h) = m.headers().get("List-Unsubscribe") {
        p.unsubscribe = unsubscribe_of(&String::from_utf8_lossy(h.raw_value()));
    }

    // mail-parser offers each body in the other form too (HTML made from
    // text, text made from HTML); only a real text/html part is HTML here,
    // and a real text/plain part is the text — else the HTML as text
    let html = m
        .html_body()
        .find(|part| matches!(part.kind(), PartKind::Html))
        .and_then(|part| part.text().map(|t| t.into_owned()))
        .filter(|h| !h.trim().is_empty());
    let plain_part = m
        .text_body()
        .find(|part| matches!(part.kind(), PartKind::Text));
    p.text = match (plain_part, &html) {
        (Some(part), _) => part.text().map(|t| t.into_owned()).unwrap_or_default(),
        (None, Some(h)) => clean::html_to_text(h),
        (None, None) => m.body_text(0).map(|c| c.into_owned()).unwrap_or_default(),
    }
    .replace("\r\n", "\n");
    p.html = html;

    let html_lower = p
        .html
        .as_deref()
        .map(|h| h.to_ascii_lowercase())
        .unwrap_or_default();
    for (index, part) in m.attachments().enumerate() {
        let ct = part.content_type();
        let mime = match &ct {
            Some(ct) => match ct.subtype() {
                Some(sub) => format!("{}/{}", ct.ctype(), sub).to_ascii_lowercase(),
                None => ct.ctype().to_ascii_lowercase(),
            },
            None => "application/octet-stream".to_string(),
        };
        let cid = part
            .content_id()
            .map(|c| {
                c.trim()
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .to_string()
            })
            .unwrap_or_default();
        let referenced =
            !cid.is_empty() && html_lower.contains(&format!("cid:{}", cid.to_ascii_lowercase()));
        let inline =
            referenced || (part.is_inline() && mime.starts_with("image/") && !cid.is_empty());
        let data = part.decoded().into_owned();
        let name = part
            .attachment_name()
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| default_name(index, &mime));
        p.attachments.push(Attachment {
            info: AttachmentInfo {
                index,
                name,
                mime,
                size: data.len(),
                inline,
            },
            cid,
            data,
        });
    }
    p
}

fn default_name(index: usize, mime: &str) -> String {
    let ext = match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        "text/html" => "html",
        "message/rfc822" => "eml",
        _ => "bin",
    };
    format!("attachment-{}.{ext}", index + 1)
}

/// The pictures the HTML may reference by cid, as data: URLs (§4.5, ≤ 5 MB).
pub fn cid_map(p: &Parsed) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for a in &p.attachments {
        if a.cid.is_empty()
            || !a.info.mime.starts_with("image/")
            || a.data.len() > clean::MAX_CID_BYTES
        {
            continue;
        }
        let url = format!(
            "data:{};base64,{}",
            a.info.mime,
            base64::engine::general_purpose::STANDARD.encode(&a.data)
        );
        map.insert(a.cid.clone(), url);
    }
    map
}

/// The window's `Message` from a parse: the HTML cleaned, the pictures
/// inlined, the attachment bytes left behind.
#[allow(clippy::too_many_arguments)]
pub fn to_message(
    p: &Parsed,
    account: &str,
    folder: &str,
    id: &str,
    thread: &str,
    unread: bool,
    starred: bool,
    trusted: bool,
) -> Message {
    let (html, remote) = match &p.html {
        Some(h) => {
            let c = clean::clean(h, &cid_map(p));
            (Some(c.html), c.remote)
        }
        None => (None, false),
    };
    Message {
        account: account.to_string(),
        folder: folder.to_string(),
        id: id.to_string(),
        thread: thread.to_string(),
        message_id: p.message_id.clone(),
        in_reply_to: p.in_reply_to.clone(),
        references: p.references.clone(),
        from: p.from.clone(),
        to: p.to.clone(),
        cc: p.cc.clone(),
        bcc: p.bcc.clone(),
        reply_to: p.reply_to.clone(),
        subject: p.subject.clone(),
        date: p.date,
        unread,
        starred,
        text: p.text.clone(),
        html,
        remote,
        trusted,
        attachments: p.attachments.iter().map(|a| a.info.clone()).collect(),
        unsubscribe: p.unsubscribe.clone(),
    }
}

/// One header's worth of addresses ("Name <a@x>, b@y", RFC 2047 words
/// decoded) — what IMAP's ENVELOPE and Gmail's metadata hand over as text.
pub fn address_line(line: &str) -> Vec<Person> {
    if line.trim().is_empty() {
        return vec![];
    }
    let raw = format!("To: {}\r\n\r\n", line.replace(['\r', '\n'], " "));
    MessageParser::default()
        .parse(raw.as_bytes())
        .map(|m| people(m.to()))
        .unwrap_or_default()
}

/// One header's text with its encoded words decoded (a Subject).
pub fn decode_line(line: &str) -> String {
    if !line.contains("=?") {
        return line.trim().to_string();
    }
    let raw = format!("Subject: {}\r\n\r\n", line.replace(['\r', '\n'], " "));
    MessageParser::default()
        .parse(raw.as_bytes())
        .and_then(|m| m.subject().map(|s| s.trim().to_string()))
        .unwrap_or_else(|| line.trim().to_string())
}

/// A Date header's text → ms (0 when unreadable).
pub fn date_line(line: &str) -> i64 {
    if line.trim().is_empty() {
        return 0;
    }
    let raw = format!("Date: {}\r\n\r\n", line.trim());
    MessageParser::default()
        .parse(raw.as_bytes())
        .and_then(|m| m.date().map(|d| d.to_timestamp() * 1000))
        .unwrap_or(0)
}

/// The threading headers of an answer to `parent` (RFC 5322 §3.6.4):
/// In-Reply-To is the parent's id; References is the parent's chain plus it.
pub fn reply_headers(
    parent_message_id: &str,
    parent_references: &[String],
    parent_in_reply_to: &str,
) -> (String, Vec<String>) {
    let parent = parent_message_id.trim();
    let mut refs: Vec<String> = parent_references
        .iter()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .collect();
    if refs.is_empty() && !parent_in_reply_to.trim().is_empty() {
        refs.push(parent_in_reply_to.trim().to_string());
    }
    if !parent.is_empty() && !refs.iter().any(|r| r == parent) {
        refs.push(parent.to_string());
    }
    (parent.to_string(), refs)
}

/// What goes out.
#[derive(Clone, Default)]
pub struct Outgoing {
    pub from: Person,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    pub subject: String,
    pub text: String,
    /// The same message formatted, sent beside the text; empty: text only.
    pub html: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    /// (file name, mime, bytes)
    pub attachments: Vec<(String, String, Vec<u8>)>,
}

impl std::fmt::Debug for Outgoing {
    // what the mail says (people, subject, text) stays out of `{:?}`
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Outgoing").finish_non_exhaustive()
    }
}

fn mailbox(p: &Person) -> Result<lettre::message::Mailbox, String> {
    let addr: lettre::Address = p
        .email
        .parse()
        .map_err(|_| format!("\"{}\" is not a valid email address.", p.email))?;
    let name = p.name.trim();
    Ok(lettre::message::Mailbox::new(
        (!name.is_empty()).then(|| name.to_string()),
        addr,
    ))
}

/// A fresh Message-ID under the sender's domain.
pub fn new_message_id(from_email: &str) -> String {
    let domain = from_email
        .rsplit('@')
        .next()
        .filter(|d| !d.is_empty())
        .unwrap_or("ewe-mail");
    let n: u128 = rand::random();
    format!("<{n:032x}@{domain}>")
}

/// Build the RFC 5322 bytes and the Message-ID they carry.
pub fn build(o: &Outgoing) -> Result<(Vec<u8>, String), String> {
    use lettre::message::{header::ContentType, Attachment as LAttachment, MultiPart, SinglePart};
    if o.to.is_empty() && o.cc.is_empty() && o.bcc.is_empty() {
        return Err("The message has nobody to go to.".into());
    }
    let id = new_message_id(&o.from.email);
    let mut b = lettre::Message::builder()
        .from(mailbox(&o.from)?)
        .subject(o.subject.clone())
        .message_id(Some(id.clone()))
        .date_now()
        .user_agent(format!("ewe Mail {}", env!("CARGO_PKG_VERSION")));
    for p in &o.to {
        b = b.to(mailbox(p)?);
    }
    for p in &o.cc {
        b = b.cc(mailbox(p)?);
    }
    for p in &o.bcc {
        b = b.bcc(mailbox(p)?);
    }
    if !o.in_reply_to.is_empty() {
        b = b.in_reply_to(o.in_reply_to.clone());
    }
    if !o.references.is_empty() {
        b = b.references(o.references.join(" "));
    }
    // formatted: the text and the HTML as alternatives, the reader's choice
    let rich = (!o.html.is_empty())
        .then(|| MultiPart::alternative_plain_html(o.text.clone(), o.html.clone()));
    let text = SinglePart::plain(o.text.clone());
    let msg = if o.attachments.is_empty() {
        match rich {
            Some(both) => b.multipart(both),
            None => b.singlepart(text),
        }
    } else {
        let mixed = MultiPart::mixed();
        let mut mp = match rich {
            Some(both) => mixed.multipart(both),
            None => mixed.singlepart(text),
        };
        for (name, mime, bytes) in &o.attachments {
            let ct = ContentType::parse(mime)
                .unwrap_or(ContentType::parse("application/octet-stream").unwrap());
            mp = mp.singlepart(LAttachment::new(name.clone()).body(bytes.clone(), ct));
        }
        b.multipart(mp)
    }
    .map_err(|e| format!("The message could not be built: {e}"))?;
    Ok((msg.formatted(), id))
}

/// The `Bcc:` header back into built bytes — for Gmail's `raw`, which is the
/// envelope too. (SMTP never sees it: the envelope names the recipients.)
pub fn with_bcc(raw: &[u8], bcc: &[Person]) -> Vec<u8> {
    if bcc.is_empty() {
        return raw.to_vec();
    }
    let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return raw.to_vec();
    };
    let line = format!(
        "Bcc: {}\r\n",
        bcc.iter()
            .map(|p| {
                if p.name.trim().is_empty() {
                    p.email.clone()
                } else {
                    format!("\"{}\" <{}>", p.name.replace('"', ""), p.email)
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    );
    let mut out = Vec::with_capacity(raw.len() + line.len());
    out.extend_from_slice(&raw[..split + 2]);
    out.extend_from_slice(line.as_bytes());
    out.extend_from_slice(&raw[split + 2..]);
    out
}

/// "Re: " once, never twice.
pub fn reply_subject(subject: &str) -> String {
    let s = subject.trim();
    if s.to_ascii_lowercase().starts_with("re:") {
        s.to_string()
    } else {
        format!("Re: {s}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE: &[u8] = b"From: =?utf-8?q?Nino_Bera=C3=B0?= <nino@example.org>\r\n\
To: Me <me@example.org>, other@example.org\r\n\
Subject: =?UTF-8?B?U2VydmVyIOKAlCBhbGwgZ29vZA==?=\r\n\
Date: Wed, 02 Sep 2026 10:15:00 +0400\r\n\
Message-ID: <abc@example.org>\r\n\
In-Reply-To: <root@example.org>\r\n\
References: <root@example.org>\r\n\
List-Unsubscribe: <mailto:u@example.org>, <https://example.org/u?x=1>\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
Hello there\r\n";

    #[test]
    fn headers_decode() {
        let p = parse(SIMPLE);
        assert_eq!(p.from, Person::new("Nino Berað", "nino@example.org"));
        assert_eq!(p.to.len(), 2);
        assert_eq!(p.to[1].email, "other@example.org");
        assert_eq!(p.subject, "Server — all good");
        assert_eq!(p.message_id, "<abc@example.org>");
        assert_eq!(p.in_reply_to, "<root@example.org>");
        assert_eq!(p.references, vec!["<root@example.org>".to_string()]);
        assert_eq!(p.unsubscribe, "https://example.org/u?x=1");
        assert_eq!(p.date, 1_788_329_700_000); // 2026-09-02T06:15Z
        assert_eq!(p.text.trim(), "Hello there");
        assert!(p.html.is_none());
    }

    fn multipart() -> Vec<u8> {
        let mut raw = String::new();
        raw.push_str("From: a@x.y\r\nTo: b@x.y\r\nSubject: Pics\r\nMessage-ID: <m@x.y>\r\n");
        raw.push_str("Content-Type: multipart/mixed; boundary=\"outer\"\r\n\r\n");
        raw.push_str("--outer\r\nContent-Type: multipart/related; boundary=\"rel\"\r\n\r\n");
        raw.push_str("--rel\r\nContent-Type: multipart/alternative; boundary=\"alt\"\r\n\r\n");
        raw.push_str("--alt\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nPlain body\r\n");
        raw.push_str("--alt\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Rich <b>body</b></p><img src=\"cid:pic1@x.y\"><script>x()</script>\r\n");
        raw.push_str("--alt--\r\n");
        raw.push_str("--rel\r\nContent-Type: image/gif\r\nContent-ID: <pic1@x.y>\r\nContent-Disposition: inline\r\nContent-Transfer-Encoding: base64\r\n\r\nR0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7\r\n");
        raw.push_str("--rel--\r\n");
        raw.push_str("--outer\r\nContent-Type: application/pdf; name=\"notes.pdf\"\r\nContent-Disposition: attachment; filename=\"notes.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n");
        raw.push_str("--outer--\r\n");
        raw.into_bytes()
    }

    #[test]
    fn alternatives_attachments_and_cids() {
        let p = parse(&multipart());
        assert_eq!(p.text.trim(), "Plain body");
        assert!(p.html.as_deref().unwrap().contains("<b>body</b>"));
        assert_eq!(p.attachments.len(), 2);
        let pic = &p.attachments[0];
        assert_eq!(pic.cid, "pic1@x.y");
        assert!(pic.info.inline);
        assert_eq!(pic.info.mime, "image/gif");
        let pdf = &p.attachments[1];
        assert_eq!(pdf.info.name, "notes.pdf");
        assert_eq!(pdf.info.mime, "application/pdf");
        assert!(!pdf.info.inline);
        assert_eq!(pdf.data, b"%PDF-1.4\n");

        let m = to_message(
            &p,
            "imap:a@x.y",
            "INBOX",
            "7",
            "<m@x.y>",
            true,
            false,
            false,
        );
        let html = m.html.unwrap();
        assert!(html.contains("data:image/gif;base64,R0lGODlh"));
        assert!(!html.contains("script"));
        assert!(!m.remote);
        assert_eq!(m.attachments.len(), 2);
        assert_eq!(m.id, "7");
    }

    #[test]
    fn html_only_mail_gets_text() {
        let raw = b"From: a@x.y\r\nTo: b@x.y\r\nSubject: H\r\nContent-Type: text/html\r\n\r\n<p>Only <i>html</i> here</p>";
        let p = parse(raw);
        assert!(p.text.contains("Only html here"));
        assert!(p.html.is_some());
    }

    #[test]
    fn reply_headers_follow_the_rfc() {
        let (irt, refs) = reply_headers("<c@x>", &["<a@x>".into(), "<b@x>".into()], "<b@x>");
        assert_eq!(irt, "<c@x>");
        assert_eq!(refs, vec!["<a@x>", "<b@x>", "<c@x>"]);
        // a parent with no References of its own but an In-Reply-To
        let (_, refs) = reply_headers("<c@x>", &[], "<b@x>");
        assert_eq!(refs, vec!["<b@x>", "<c@x>"]);
        assert_eq!(reply_subject("Re: x"), "Re: x");
        assert_eq!(reply_subject("x"), "Re: x");
    }

    #[test]
    fn a_built_message_parses_back() {
        let o = Outgoing {
            from: Person::new("Me", "me@example.org"),
            to: vec![Person::new("Nino Berað", "nino@example.org")],
            cc: vec![],
            bcc: vec![Person::new("", "hidden@example.org")],
            subject: "Re: Dinner — Friday".into(),
            text: "Yes!\n\n> Are we on?\n".into(),
            html: String::new(),
            in_reply_to: "<root@example.org>".into(),
            references: vec!["<root@example.org>".into()],
            attachments: vec![("a.txt".into(), "text/plain".into(), b"hello".to_vec())],
        };
        let (raw, id) = build(&o).unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(text.contains("In-Reply-To: <root@example.org>"));
        assert!(text.contains("References: <root@example.org>"));
        assert!(text.contains(&format!("Message-ID: {id}")));
        // lettre leaves Bcc out of the bytes (right for SMTP: the envelope
        // names them); Gmail reads recipients from the raw, so it gets them back
        assert!(!text.contains("hidden@example.org"));
        let with = with_bcc(&raw, &o.bcc);
        let with_text = String::from_utf8_lossy(&with);
        assert!(with_text.contains("Bcc: hidden@example.org\r\n"));
        assert_eq!(parse(&with).bcc, o.bcc);
        let p = parse(&raw);
        assert_eq!(p.subject, "Re: Dinner — Friday");
        assert_eq!(p.to[0], Person::new("Nino Berað", "nino@example.org"));
        assert_eq!(p.text.trim(), "Yes!\n\n> Are we on?");
        assert_eq!(p.attachments.len(), 1);
        assert_eq!(p.attachments[0].info.name, "a.txt");
        assert_eq!(p.attachments[0].data, b"hello");
        assert_eq!(p.message_id, id);
    }

    #[test]
    fn a_formatted_message_carries_its_text_and_its_html() {
        let mut o = Outgoing {
            from: Person::new("Me", "me@example.org"),
            to: vec![Person::new("", "nino@example.org")],
            subject: "გამარჯობა".into(),
            text: "Bring:\n• milk".into(),
            html: "<html><body><div>Bring:</div><ul><li><b>milk</b></li></ul></body></html>".into(),
            ..Outgoing::default()
        };
        let kinds = |raw: &[u8]| {
            let s = String::from_utf8_lossy(raw).to_ascii_lowercase();
            [
                "multipart/mixed",
                "multipart/alternative",
                "text/plain",
                "text/html",
                "application/pdf",
            ]
            .map(|k| s.find(&format!("content-type: {k}")))
        };
        let (raw, _) = build(&o).unwrap();
        let [mixed, both, plain, html, _] = kinds(&raw);
        assert!(mixed.is_none() && both.is_some());
        assert!(
            both < plain && plain < html,
            "the text first, the HTML preferred"
        );
        let p = parse(&raw);
        assert_eq!(p.text.trim(), "Bring:\n• milk");
        assert!(p.html.unwrap_or_default().contains("<li><b>milk</b></li>"));
        assert!(p.attachments.is_empty(), "neither part is a file");

        o.attachments = vec![("a.pdf".into(), "application/pdf".into(), b"%PDF".to_vec())];
        let (raw, _) = build(&o).unwrap();
        let [mixed, both, plain, html, pdf] = kinds(&raw);
        assert!(mixed.is_some() && mixed < both && both < plain && plain < html && html < pdf);
        let p = parse(&raw);
        assert!(p.html.unwrap_or_default().contains("<b>milk</b>"));
        assert_eq!(p.attachments.len(), 1);
    }

    #[test]
    fn nobody_to_send_to_is_an_error() {
        let o = Outgoing {
            from: Person::new("", "me@example.org"),
            ..Outgoing::default()
        };
        assert!(build(&o).is_err());
    }
}
