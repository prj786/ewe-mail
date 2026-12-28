//! The engine (docs/PLAN.md §4): accounts and their state, the connections,
//! the cache-first lists with their background refresh, the watchers (IMAP
//! IDLE, Gmail history) and every action the window can take. Plain async
//! Rust over tokio — nothing here knows about Tauri; `commands.rs` wraps it
//! and `lib.rs` forwards its events. The tests drive it the same way.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::{broadcast, Mutex as AsyncMutex};

use crate::accounts::{self, GoogleInfo, ImapRecord, Source};
use crate::cache::{Cache, FolderState, MetaRow};
use crate::gmail::{self, Gmail, ThreadMeta};
use crate::imap::{self, Conn};
use crate::mime;
use crate::threads;
use crate::types::*;
use crate::{settings, smtp, tools};

/// What the window is told (§3.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Accounts,
    Folders { account: String },
    Changed { account: String, folder: String },
    New { account: String, count: usize },
}

impl Event {
    pub fn payload(&self) -> Value {
        match self {
            Event::Accounts => json!({ "kind": "accounts" }),
            Event::Folders { account } => json!({ "kind": "folders", "account": account }),
            Event::Changed { account, folder } => {
                json!({ "kind": "changed", "account": account, "folder": folder })
            }
            Event::New { account, count } => {
                json!({ "kind": "new", "account": account, "count": count })
            }
        }
    }
}

pub const PAGE: i64 = 50;
const ACCOUNTS_STALE: Duration = Duration::from_secs(30);
const REFRESH_STALE: Duration = Duration::from_secs(30);
const IDLE_SPAN: Duration = Duration::from_secs(25 * 60);
const POLL_IMAP: Duration = Duration::from_secs(120);
const POLL_GMAIL: Duration = Duration::from_secs(60);
const CONN_IDLE_CHECK: Duration = Duration::from_secs(60);
const MAX_ATTACHMENTS_BYTES: u64 = 25 * 1024 * 1024;
/// Gmail's "All mail": listed without a label, under this id (§4.2).
pub const ALL_MAIL: &str = "ALL";

/// How long the watchers wait between tries; tests shorten it.
fn watch_interval(default: Duration) -> Duration {
    std::env::var("EWE_MAIL_POLL_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .map(Duration::from_secs)
        .unwrap_or(default)
}

struct Held {
    account: Account,
    source: Source,
}

struct Slot {
    conn: Option<Conn>,
    used: Instant,
}

/// A secret, in memory only.
enum Secret {
    Token { token: String, expires_at: f64 },
}

struct Inner {
    cache: Cache,
    gmail: Gmail,
    events: broadcast::Sender<Event>,
    accounts: Mutex<Vec<Held>>,
    google: Mutex<GoogleInfo>,
    accounts_read_at: Mutex<Option<Instant>>,
    conns: AsyncMutex<HashMap<String, Arc<AsyncMutex<Slot>>>>,
    secrets: Mutex<HashMap<String, Secret>>,
    refreshing: Mutex<HashSet<String>>,
    last_refresh: Mutex<HashMap<String, Instant>>,
    watchers: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    offered: Mutex<HashMap<String, PathBuf>>,
    dropped: Mutex<HashSet<PathBuf>>,
}

#[derive(Clone)]
pub struct Mail(Arc<Inner>);

fn key(account: &str, folder: &str) -> String {
    format!("{account}|{folder}")
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Gmail's snippets come HTML-escaped.
fn unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

/// Who wrote in a thread: newest first, no duplicates, me last.
fn people_of(mut writers: Vec<Person>, me: &str) -> Vec<Person> {
    let mut out: Vec<Person> = Vec::new();
    let mut mine: Option<Person> = None;
    writers.retain(|p| !p.email.is_empty());
    for p in writers {
        if out.iter().any(|q| q.email == p.email)
            || mine.as_ref().is_some_and(|m| m.email == p.email)
        {
            continue;
        }
        if p.email == me {
            mine = Some(p);
        } else {
            out.push(p);
        }
    }
    out.extend(mine);
    out
}

/// Rows from a folder's IMAP metadata (threads computed here).
pub fn rows_from_meta(account: &str, folder: &str, me: &str, metas: &[MetaRow]) -> Vec<Row> {
    let tm: Vec<threads::Meta> = metas
        .iter()
        .map(|m| threads::Meta {
            uid: m.uid,
            message_id: m.message_id.clone(),
            in_reply_to: m.in_reply_to.clone(),
            references: m.references.clone(),
            subject: m.subject.clone(),
            date: m.date,
        })
        .collect();
    let by_uid: HashMap<u32, &MetaRow> = metas.iter().map(|m| (m.uid, m)).collect();
    threads::thread(&tm)
        .into_iter()
        .filter_map(|t| {
            let members: Vec<&MetaRow> = t
                .uids
                .iter()
                .filter_map(|u| by_uid.get(u).copied())
                .collect();
            let oldest = members.first()?;
            let newest = members.last()?;
            let mut writers: Vec<Person> = members.iter().rev().map(|m| m.from.clone()).collect();
            writers.dedup();
            Some(Row {
                key: format!("{account}|{folder}|{}", t.key),
                account: account.to_string(),
                folder: folder.to_string(),
                thread: t.key.clone(),
                subject: oldest.subject.clone(),
                snippet: newest.snippet.clone(),
                people: people_of(writers, me),
                count: members.len() as i64,
                date: newest.date,
                unread: members.iter().any(|m| m.unread),
                starred: members.iter().any(|m| m.starred),
                attachments: members.iter().any(|m| m.has_attachment),
                ids: members.iter().map(|m| m.uid.to_string()).collect(),
            })
        })
        .collect()
}

/// A row from a Gmail thread's metadata.
pub fn row_from_gmail(account: &str, folder: &str, me: &str, t: &ThreadMeta) -> Option<Row> {
    let first = t.messages.first()?;
    let last = t.messages.last()?;
    let writers: Vec<Person> = t.messages.iter().rev().map(|m| m.from.clone()).collect();
    Some(Row {
        key: format!("{account}|{folder}|{}", t.id),
        account: account.to_string(),
        folder: folder.to_string(),
        thread: t.id.clone(),
        subject: first.subject.clone(),
        snippet: clean_snippet(&unescape(&last.snippet)),
        people: people_of(writers, me),
        count: t.messages.len() as i64,
        date: t.messages.iter().map(|m| m.date).max().unwrap_or(0),
        unread: t
            .messages
            .iter()
            .any(|m| m.labels.iter().any(|l| l == "UNREAD")),
        starred: t
            .messages
            .iter()
            .any(|m| m.labels.iter().any(|l| l == "STARRED")),
        attachments: false,
        ids: t.messages.iter().map(|m| m.id.clone()).collect(),
    })
}

fn clean_snippet(s: &str) -> String {
    crate::clean::snippet(s, 200)
}

/// The `--status` line's accounts (§4.8): from the tools alone.
pub fn status_accounts(sources: &[Source]) -> Vec<Value> {
    sources
        .iter()
        .map(|s| match s {
            Source::Gmail { email, mail, .. } => json!({
                "id": format!("google:{email}"), "kind": "gmail", "email": email,
                "state": if mail == "full" { "ok" } else { "scope" },
                "can_send": mail == "full",
            }),
            Source::Imap(r) => json!({
                "id": r.id, "kind": "imap", "email": r.from_email(),
                "state": if r.keyring { "ok" } else { "keyring" },
                "can_send": r.can_send() && r.keyring,
            }),
        })
        .collect()
}

fn account_of(source: &Source) -> Account {
    match source {
        Source::Gmail { email, name, mail } => {
            let (state, message, can_send) = match mail.as_str() {
                "full" => ("ok", "", true),
                "read" => (
                    "scope",
                    "Reconnect Google in ewe Sync to send and organise mail.",
                    false,
                ),
                _ => (
                    "scope",
                    "Reconnect Google in ewe Sync and allow mail.",
                    false,
                ),
            };
            Account {
                id: format!("google:{email}"),
                kind: "gmail".into(),
                email: email.clone(),
                name: name.clone(),
                state: state.into(),
                message: message.into(),
                can_send,
                unread: 0,
            }
        }
        Source::Imap(r) => {
            let (state, mut message) = if r.keyring {
                ("connecting", String::new())
            } else {
                (
                    "keyring",
                    format!(
                        "The password for {} is not in the keyring — sign in again in ewe Sync.",
                        r.from_email()
                    ),
                )
            };
            if !r.can_send() && message.is_empty() {
                message =
                    "Add the outgoing server for this account in ewe Sync to send mail.".into();
            }
            Account {
                id: r.id.clone(),
                kind: "imap".into(),
                email: r.from_email(),
                name: r.name.clone(),
                state: state.into(),
                message,
                can_send: r.can_send() && r.keyring,
                unread: 0,
            }
        }
    }
}

fn mime_of(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "md" | "log" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "json" => "application/json",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        _ => "application/octet-stream",
    }
}

/// Types that run when opened: Save only (§4.6).
pub fn runnable(name: &str, mime: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let m = mime.to_ascii_lowercase();
    [
        ".desktop",
        ".sh",
        ".exe",
        ".appimage",
        ".jar",
        ".py",
        ".bat",
        ".cmd",
        ".com",
        ".msi",
        ".scr",
        ".ps1",
        ".run",
        ".bin",
    ]
    .iter()
    .any(|e| n.ends_with(e))
        || m.contains("x-executable")
        || m.contains("x-shellscript")
        || m.contains("x-desktop")
        || m.contains("x-msdownload")
        || m.contains("java-archive")
        || m.contains("x-python")
        || m.contains("x-sharedlib")
}

/// What the bytes say, whatever the name and type claim: a script (`#!`),
/// a program (ELF, PE) or a launcher (`[Desktop Entry]`) is Save-only too —
/// the name and the type are the sender's word, the opener sniffs content.
pub fn runs_by_content(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    head.starts_with(b"#!")
        || head.starts_with(b"\x7fELF")
        || head.starts_with(b"MZ")
        || head
            .windows(b"[Desktop Entry]".len())
            .any(|w| w == b"[Desktop Entry]")
}

/// A file name that is one path element, no leading dot (§4.6).
pub fn clean_name(name: &str) -> String {
    // the path parts a sender may have written ("../../x", "a\\b") become one
    // plain name: no separators, no "." or ".." parts, no leading dot
    let n: String = name.chars().filter(|c| !c.is_control()).collect();
    let n = n
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect::<Vec<_>>()
        .join("_");
    let n = n.trim_start_matches('.').trim().to_string();
    if n.is_empty() {
        "attachment".into()
    } else {
        n.chars().take(200).collect()
    }
}

fn random_hex() -> String {
    let n: u128 = rand::random();
    format!("{n:032x}")
}

fn address_ok(email: &str) -> bool {
    let e = email.trim();
    !e.is_empty()
        && e.len() <= 254
        && e.contains('@')
        && !e
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == ',' || c == '<' || c == '>')
}

fn parse_offset(cursor: Option<&str>) -> i64 {
    cursor
        .and_then(|c| c.strip_prefix("o:"))
        .and_then(|n| n.parse::<i64>().ok())
        .filter(|n| *n >= 0 && *n <= 100_000)
        .unwrap_or(0)
}

/// The messages' ids of a thread fetched live; also which came from Sent.
struct Fetched {
    folder: String,
    id: String,
    raw: Vec<u8>,
    unread: bool,
    starred: bool,
}

impl Mail {
    pub fn new(cache: Cache) -> Mail {
        let (events, _) = broadcast::channel(256);
        Mail(Arc::new(Inner {
            cache,
            gmail: Gmail::new(),
            events,
            accounts: Mutex::new(Vec::new()),
            google: Mutex::new(GoogleInfo::default()),
            accounts_read_at: Mutex::new(None),
            conns: AsyncMutex::new(HashMap::new()),
            secrets: Mutex::new(HashMap::new()),
            refreshing: Mutex::new(HashSet::new()),
            last_refresh: Mutex::new(HashMap::new()),
            watchers: Mutex::new(HashMap::new()),
            offered: Mutex::new(HashMap::new()),
            dropped: Mutex::new(HashSet::new()),
        }))
    }

    /// The cache at its place under `$XDG_CACHE_HOME`.
    pub fn open() -> Result<Mail, String> {
        Ok(Mail::new(Cache::open(
            &tools::cache_dir().join("mail.sqlite"),
        )?))
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.0.events.subscribe()
    }

    fn emit(&self, e: Event) {
        let _ = self.0.events.send(e);
    }

    // ── accounts ────────────────────────────────────────────────────────

    fn held(&self, id: &str) -> Option<(Account, Source)> {
        self.0
            .accounts
            .lock()
            .ok()?
            .iter()
            .find(|h| h.account.id == id)
            .map(|h| (h.account.clone(), h.source.clone()))
    }

    fn account_ids(&self) -> Vec<String> {
        self.0
            .accounts
            .lock()
            .map(|a| a.iter().map(|h| h.account.id.clone()).collect())
            .unwrap_or_default()
    }

    fn record(&self, id: &str) -> Result<ImapRecord, String> {
        match self.held(id) {
            Some((_, Source::Imap(r))) => Ok(r),
            Some(_) => Err("That is not a mail server account.".into()),
            None => Err("That account is not in the list.".into()),
        }
    }

    fn require(&self, id: &str) -> Result<Account, String> {
        self.held(id)
            .map(|(a, _)| a)
            .ok_or_else(|| "That account is not in the list.".to_string())
    }

    fn set_state(&self, id: &str, state: &str, message: &str) {
        let mut changed = false;
        if let Ok(mut all) = self.0.accounts.lock() {
            if let Some(h) = all.iter_mut().find(|h| h.account.id == id) {
                if h.account.state != state || h.account.message != message {
                    h.account.state = state.to_string();
                    h.account.message = message.to_string();
                    changed = true;
                }
            }
        }
        if changed {
            self.emit(Event::Accounts);
        }
    }

    fn set_unread(&self, id: &str, unread: i64) {
        let mut changed = false;
        if let Ok(mut all) = self.0.accounts.lock() {
            if let Some(h) = all.iter_mut().find(|h| h.account.id == id) {
                if h.account.unread != unread {
                    h.account.unread = unread;
                    changed = true;
                }
            }
        }
        if changed {
            self.emit(Event::Accounts);
        }
    }

    fn accounts_value(&self) -> Value {
        let accounts: Vec<Account> = self
            .0
            .accounts
            .lock()
            .map(|a| a.iter().map(|h| h.account.clone()).collect())
            .unwrap_or_default();
        let g = self.0.google.lock().map(|g| g.clone()).unwrap_or_default();
        json!({
            "accounts": accounts,
            "google": { "client": g.client, "signed_in": g.signed_in, "mail": g.mail },
            "sync_app": accounts::sync_app_installed(),
        })
    }

    /// Read the tools again and reconcile the list (§2).
    pub async fn load_accounts(&self) -> Value {
        self.load_accounts_with(true).await
    }

    /// `background`: start the watchers and warm new accounts (the window).
    /// A one-shot look (`--inbox`) reads the list and nothing else.
    async fn load_accounts_with(&self, background: bool) -> Value {
        let (sources, info) = accounts::read_all().await;
        let mut fresh: Vec<String> = Vec::new();
        let ids: Vec<String> = sources
            .iter()
            .map(|s| match s {
                Source::Gmail { email, .. } => format!("google:{email}"),
                Source::Imap(r) => r.id.clone(),
            })
            .collect();
        {
            let mut all = self.0.accounts.lock().unwrap_or_else(|p| p.into_inner());
            let mut next: Vec<Held> = Vec::new();
            for s in &sources {
                let mut a = account_of(s);
                if let Some(old) = all.iter().find(|h| h.account.id == a.id) {
                    // keep what the connection learnt, unless the record itself changed
                    if old.source == *s {
                        a.state = old.account.state.clone();
                        a.message = old.account.message.clone();
                    }
                    a.unread = old.account.unread;
                } else {
                    fresh.push(a.id.clone());
                }
                next.push(Held {
                    account: a,
                    source: s.clone(),
                });
            }
            *all = next;
        }
        if let Ok(mut g) = self.0.google.lock() {
            *g = info;
        }
        if let Ok(mut t) = self.0.accounts_read_at.lock() {
            *t = Some(Instant::now());
        }
        let _ = self.0.cache.keep_accounts(&ids);
        // connections and watchers of accounts that left
        {
            let mut conns = self.0.conns.lock().await;
            conns.retain(|id, _| ids.contains(id));
        }
        if let Ok(mut w) = self.0.watchers.lock() {
            w.retain(|id, handle| {
                let keep = ids.contains(id);
                if !keep {
                    handle.abort();
                }
                keep
            });
        }
        self.emit(Event::Accounts);
        if !background {
            return self.accounts_value();
        }
        for id in &ids {
            self.start_watcher(id);
        }
        for id in fresh {
            let me = self.clone();
            tokio::spawn(async move {
                me.warm(&id).await;
            });
        }
        self.accounts_value()
    }

    /// First contact with an account: its folders, and the inbox cached.
    async fn warm(&self, id: &str) {
        if self.refresh_folders(id).await.is_ok() {
            if let Ok(inbox) = self.resolve(id, "inbox").await {
                self.refresh_folder(id, &inbox).await;
            }
        }
    }

    /// `--inbox` — the Mail plugin's source (docs/PLAN.md §6), no window:
    /// every account's inbox looked at now (Gmail by its history, one
    /// request when nothing moved; IMAP by the newest window of INBOX),
    /// then read from the cache the window shares. One JSON value.
    pub async fn inbox_look(&self, limit: usize) -> Value {
        let _ = self.load_accounts_with(false).await;
        let ids = self.account_ids();
        let looks = ids.iter().map(|id| async move {
            let look = async {
                if Mail::is_gmail(id) {
                    self.poll_history(id).await;
                } else if let Ok(inbox) = self.resolve(id, "inbox").await {
                    let _ = self.refresh_folder(id, &inbox).await;
                }
            };
            // a server that hangs costs this account its fresh look, not the answer
            let _ = tokio::time::timeout(Duration::from_secs(30), look).await;
            let fid = self.resolve(id, "inbox").await.ok();
            let rows = fid
                .as_ref()
                .and_then(|f| self.0.cache.rows(id, f, 0, limit as i64).ok())
                .unwrap_or_default();
            let unread = self
                .0
                .cache
                .folders(id)
                .ok()
                .flatten()
                .and_then(|fs| fs.into_iter().find(|f| f.role == "inbox"))
                .map(|f| f.unread.max(0))
                .unwrap_or(0);
            (id.clone(), fid.unwrap_or_default(), rows, unread)
        });
        let parts = futures_util::future::join_all(looks).await;

        let mut list: Vec<Value> = Vec::new();
        let mut total = 0i64;
        let mut accounts_out: Vec<Value> = Vec::new();
        for (id, fid, rows, unread) in parts {
            total += unread;
            let Some((a, src)) = self.held(&id) else {
                continue;
            };
            let mut v = json!({
                "id": a.id, "kind": a.kind, "email": a.email, "name": a.name,
                "state": a.state, "message": a.message, "can_send": a.can_send,
                "unread": unread,
            });
            if let Source::Imap(r) = &src {
                v["host"] = json!(r.host);
                v["user"] = json!(r.user);
            }
            accounts_out.push(v);
            for r in rows {
                let who = r.people.first();
                list.push(json!({
                    "account": id,
                    "folder": fid,
                    // the newest message: a reply in a known thread is a new id
                    "id": r.ids.last().cloned().unwrap_or_default(),
                    "thread": r.thread,
                    "from": who.map(|p| if p.name.is_empty() { p.email.clone() } else { p.name.clone() }).unwrap_or_default(),
                    "subject": r.subject,
                    "snippet": r.snippet,
                    "date": r.date,
                    "unread": r.unread,
                }));
            }
        }
        list.sort_by(|x, y| y["date"].as_i64().cmp(&x["date"].as_i64()));
        list.truncate(limit);
        let g = self.0.google.lock().map(|g| g.clone()).unwrap_or_default();
        json!({
            "ok": true,
            "unread": total,
            "accounts": accounts_out,
            "google": { "client": g.client, "signed_in": g.signed_in, "mail": g.mail },
            "list": list,
            "fetched_at": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        })
    }

    /// `accounts`: the list, read once at start.
    pub async fn accounts(&self) -> Value {
        let read = self
            .0
            .accounts_read_at
            .lock()
            .map(|t| t.is_some())
            .unwrap_or(false);
        if !read {
            return self.load_accounts().await;
        }
        self.accounts_value()
    }

    /// The window got focus: re-read the list when it is older than 30 s,
    /// and look for new mail now.
    pub async fn focus(&self) {
        let stale = self
            .0
            .accounts_read_at
            .lock()
            .map(|t| t.is_none_or(|t| t.elapsed() > ACCOUNTS_STALE))
            .unwrap_or(true);
        if stale {
            self.load_accounts().await;
        }
        for id in self.account_ids() {
            let me = self.clone();
            tokio::spawn(async move {
                if id.starts_with("google:") {
                    me.poll_history(&id).await;
                } else if let Ok(inbox) = me.resolve(&id, "inbox").await {
                    let (changed, _) = me.refresh_folder(&id, &inbox).await;
                    if changed {
                        me.emit(Event::Changed {
                            account: id.clone(),
                            folder: inbox,
                        });
                    }
                }
            });
        }
    }

    // ── connections and tokens ──────────────────────────────────────────

    async fn slot(&self, id: &str) -> Arc<AsyncMutex<Slot>> {
        let mut conns = self.0.conns.lock().await;
        conns
            .entry(id.to_string())
            .or_insert_with(|| {
                Arc::new(AsyncMutex::new(Slot {
                    conn: None,
                    used: Instant::now(),
                }))
            })
            .clone()
    }

    /// A live connection in the slot (opened now if needed). Network
    /// trouble marks the account offline, a refused login `auth`.
    async fn ensure_conn<'a>(&self, id: &str, slot: &'a mut Slot) -> Result<&'a mut Conn, String> {
        let rec = self.record(id)?;
        if slot.conn.is_some() && slot.used.elapsed() > CONN_IDLE_CHECK {
            // a connection nobody used for a while may be gone
            if let Some(c) = slot.conn.as_mut() {
                if c.noop().await.is_err() {
                    slot.conn = None;
                }
            }
        }
        if slot.conn.is_none() {
            if !rec.keyring {
                let msg = format!(
                    "The password for {} is not in the keyring — sign in again in ewe Sync.",
                    rec.from_email()
                );
                self.set_state(id, "keyring", &msg);
                return Err(msg);
            }
            let password = accounts::password(&rec.host, &rec.user).await;
            if password.is_empty() {
                let msg = format!(
                    "The password for {} is not in the keyring — sign in again in ewe Sync.",
                    rec.from_email()
                );
                self.set_state(id, "keyring", &msg);
                return Err(msg);
            }
            match Conn::connect(&rec, &password).await {
                Ok(c) => {
                    slot.conn = Some(c);
                    self.set_state(id, "ok", "");
                }
                Err(f) => {
                    let msg = f.sentence(&rec.from_email(), &rec.host);
                    self.set_state(
                        id,
                        if f == imap::Fail::Auth {
                            "auth"
                        } else {
                            "offline"
                        },
                        &msg,
                    );
                    return Err(msg);
                }
            }
        }
        slot.used = Instant::now();
        Ok(slot.conn.as_mut().expect("just set"))
    }

    /// A failed command: the sentence for the page; a network failure also
    /// drops the connection and marks the account offline.
    fn imap_failed(&self, id: &str, slot: &mut Slot, f: imap::Fail) -> String {
        let (email, host) = match self.record(id) {
            Ok(r) => (r.from_email(), r.host),
            Err(_) => (String::new(), String::new()),
        };
        let msg = f.sentence(&email, &host);
        if let imap::Fail::Network(_) = f {
            slot.conn = None;
            self.set_state(id, "offline", &msg);
        }
        msg
    }

    /// The Google token, asked again 60 s before it expires.
    async fn token(&self, id: &str) -> Result<String, String> {
        if let Ok(s) = self.0.secrets.lock() {
            if let Some(Secret::Token { token, expires_at }) = s.get(id) {
                if *expires_at - now_secs() > 60.0 {
                    return Ok(token.clone());
                }
            }
        }
        match accounts::gmail_token().await {
            Ok((token, expires_at)) => {
                if let Ok(mut s) = self.0.secrets.lock() {
                    s.insert(
                        id.to_string(),
                        Secret::Token {
                            token: token.clone(),
                            expires_at,
                        },
                    );
                }
                let (state, _) = self
                    .held(id)
                    .map(|(a, _)| (a.state, ()))
                    .unwrap_or_default();
                if state == "auth" || state == "offline" {
                    self.set_state(id, "ok", "");
                }
                Ok(token)
            }
            Err(msg) => {
                self.set_state(id, "auth", &msg);
                Err(msg)
            }
        }
    }

    fn gmail_failed(&self, id: &str, f: &gmail::Fail) -> String {
        let email = self.held(id).map(|(a, _)| a.email).unwrap_or_default();
        let msg = f.sentence(&email);
        match f {
            gmail::Fail::Auth => {
                if let Ok(mut s) = self.0.secrets.lock() {
                    s.remove(id);
                }
                self.set_state(id, "auth", &msg);
            }
            gmail::Fail::Scope => self.set_state(id, "scope", &msg),
            gmail::Fail::Network(_) => self.set_state(id, "offline", &msg),
            _ => {}
        }
        msg
    }

    fn is_gmail(id: &str) -> bool {
        id.starts_with("google:")
    }

    // ── folders ─────────────────────────────────────────────────────────

    fn sort_folders(folders: &mut [Folder]) {
        folders.sort_by(|a, b| {
            role_rank(&a.role)
                .cmp(&role_rank(&b.role))
                .then_with(|| a.id.to_lowercase().cmp(&b.id.to_lowercase()))
        });
    }

    /// `folders`: the cache at once, refreshed behind.
    pub async fn folders(&self, account: &str) -> Result<Vec<Folder>, String> {
        self.require(account)?;
        if let Ok(Some(mut cached)) = self.0.cache.folders(account) {
            Mail::sort_folders(&mut cached);
            let me = self.clone();
            let id = account.to_string();
            tokio::spawn(async move {
                let _ = me.refresh_folders(&id).await;
            });
            return Ok(cached);
        }
        self.refresh_folders(account).await
    }

    async fn refresh_folders(&self, account: &str) -> Result<Vec<Folder>, String> {
        let k = key(account, "\u{0}folders");
        if !self.begin(&k) {
            // one at a time; a second caller waits for the first and reads
            // what it left in the cache
            self.wait_free(&k).await;
            return self.0.cache.folders(account).map(|f| f.unwrap_or_default());
        }
        let out = self.refresh_folders_inner(account).await;
        self.end(&k);
        out
    }

    async fn refresh_folders_inner(&self, account: &str) -> Result<Vec<Folder>, String> {
        let mut folders = if Mail::is_gmail(account) {
            let token = self.token(account).await?;
            let labels = self
                .0
                .gmail
                .labels(&token)
                .await
                .map_err(|f| self.gmail_failed(account, &f))?;
            self.set_state(
                account,
                if self.held(account).map(|(a, _)| a.can_send).unwrap_or(false) {
                    "ok"
                } else {
                    "scope"
                },
                "",
            );
            let mut out: Vec<Folder> = Vec::new();
            for l in labels {
                let Some(role) = gmail::role_of_label(&l.id) else {
                    continue;
                };
                if !l.system && gmail_label_ok(&l.id) || l.system {
                    let name = if l.system {
                        // Gmail's own names are ids ("DRAFT"): say them the
                        // way every other account's folders read
                        match role {
                            "inbox" => "Inbox".to_string(),
                            "starred" => "Starred".to_string(),
                            "sent" => "Sent".to_string(),
                            "drafts" => "Drafts".to_string(),
                            "spam" => "Spam".to_string(),
                            "trash" => "Trash".to_string(),
                            "important" => "Important".to_string(),
                            _ => {
                                let n = l.name.to_lowercase();
                                let mut c = n.chars();
                                match c.next() {
                                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                                    None => String::new(),
                                }
                            }
                        }
                    } else {
                        l.name.rsplit('/').next().unwrap_or(&l.name).to_string()
                    };
                    out.push(Folder {
                        account: account.to_string(),
                        id: l.id.clone(),
                        name,
                        role: role.to_string(),
                        unread: l.unread,
                        total: l.total,
                        depth: if l.system {
                            0
                        } else {
                            l.name.matches('/').count() as i64
                        },
                    });
                }
            }
            out.push(Folder {
                account: account.to_string(),
                id: ALL_MAIL.into(),
                name: "All mail".into(),
                role: "all".into(),
                unread: 0,
                total: -1,
                depth: 0,
            });
            out
        } else {
            let slot = self.slot(account).await;
            let mut guard = slot.lock().await;
            let conn = self.ensure_conn(account, &mut guard).await?;
            match conn.folders(account).await {
                Ok(f) => f,
                Err(f) => return Err(self.imap_failed(account, &mut guard, f)),
            }
        };
        Mail::sort_folders(&mut folders);
        let before = self.0.cache.folders(account).ok().flatten();
        let _ = self.0.cache.set_folders(account, &folders);
        if before.as_ref() != Some(&folders) {
            self.emit(Event::Folders {
                account: account.to_string(),
            });
        }
        if let Some(inbox) = folders.iter().find(|f| f.role == "inbox") {
            self.set_unread(account, inbox.unread);
        }
        Ok(folders)
    }

    /// A folder id or a role → the folder id, checked against the list.
    async fn resolve(&self, account: &str, folder: &str) -> Result<String, String> {
        let folders = match self.0.cache.folders(account) {
            Ok(Some(f)) => f,
            _ => self.refresh_folders(account).await?,
        };
        if let Some(f) = folders.iter().find(|f| f.id == folder) {
            return Ok(f.id.clone());
        }
        if is_role(folder) {
            if let Some(f) = folders.iter().find(|f| f.role == folder) {
                return Ok(f.id.clone());
            }
            if Mail::is_gmail(account) {
                return Ok(match folder {
                    "inbox" => "INBOX",
                    "starred" => "STARRED",
                    "sent" => "SENT",
                    "drafts" => "DRAFT",
                    "spam" => "SPAM",
                    "trash" => "TRASH",
                    "important" => "IMPORTANT",
                    _ => ALL_MAIL,
                }
                .to_string());
            }
            if folder == "inbox" {
                return Ok("INBOX".into());
            }
            return Err(format!("This account has no {folder} folder."));
        }
        Err("That folder is not one of the account's.".into())
    }

    fn folder_ok(account: &str, folder: &str) -> bool {
        if Mail::is_gmail(account) {
            gmail_label_ok(folder)
        } else {
            imap_folder_ok(folder)
        }
    }

    fn ids_ok(account: &str, ids: &[String]) -> Result<(), String> {
        if ids.is_empty() || ids.len() > 500 {
            return Err("Pick between one and five hundred messages.".into());
        }
        let ok = if Mail::is_gmail(account) {
            ids.iter().all(|i| gmail_id_ok(i))
        } else {
            ids.iter().all(|i| imap_id_ok(i))
        };
        if ok {
            Ok(())
        } else {
            Err("That message id is not valid.".into())
        }
    }

    fn update_folder_counts(
        &self,
        account: &str,
        folder: &str,
        unread: Option<i64>,
        total: Option<i64>,
    ) {
        let Ok(Some(mut folders)) = self.0.cache.folders(account) else {
            return;
        };
        let mut changed = false;
        let mut inbox_unread = None;
        for f in folders.iter_mut() {
            if f.id == folder {
                if let Some(u) = unread {
                    changed |= f.unread != u;
                    f.unread = u;
                }
                if let Some(t) = total {
                    changed |= f.total != t;
                    f.total = t;
                }
                if f.role == "inbox" {
                    inbox_unread = Some(f.unread);
                }
            }
        }
        if changed {
            let _ = self.0.cache.set_folders(account, &folders);
            self.emit(Event::Folders {
                account: account.to_string(),
            });
        }
        if let Some(u) = inbox_unread {
            self.set_unread(account, u);
        }
    }

    // ── one refresh at a time per folder ────────────────────────────────

    fn begin(&self, k: &str) -> bool {
        self.0
            .refreshing
            .lock()
            .map(|mut r| r.insert(k.to_string()))
            .unwrap_or(false)
    }

    fn end(&self, k: &str) {
        if let Ok(mut r) = self.0.refreshing.lock() {
            r.remove(k);
        }
        if let Ok(mut l) = self.0.last_refresh.lock() {
            l.insert(k.to_string(), Instant::now());
        }
    }

    /// Wait for a refresh someone else is running on `k` to finish.
    async fn wait_free(&self, k: &str) {
        let until = Instant::now() + Duration::from_secs(120);
        while Instant::now() < until {
            let busy = self
                .0
                .refreshing
                .lock()
                .map(|r| r.contains(k))
                .unwrap_or(false);
            if !busy {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    fn stale(&self, k: &str) -> bool {
        self.0
            .last_refresh
            .lock()
            .map(|l| l.get(k).is_none_or(|t| t.elapsed() > REFRESH_STALE))
            .unwrap_or(true)
    }

    /// A folder changed under us (a move's destination, Sent after a send):
    /// refresh it behind, and say `changed` once the cache really differs.
    fn refresh_later(&self, account: &str, folder: &str) {
        self.forget_refresh(&key(account, folder));
        let me = self.clone();
        let (a, f) = (account.to_string(), folder.to_string());
        tokio::spawn(async move {
            let (changed, _) = me.refresh_folder(&a, &f).await;
            if changed {
                me.emit(Event::Changed {
                    account: a,
                    folder: f,
                });
            }
        });
    }

    fn forget_refresh(&self, k: &str) {
        if let Ok(mut l) = self.0.last_refresh.lock() {
            l.remove(k);
        }
    }

    // ── the lists ───────────────────────────────────────────────────────

    /// `conversations` (§3.2): the cache first, a refresh behind it.
    pub async fn conversations(
        &self,
        account: Option<&str>,
        folder: &str,
        query: &str,
        cursor: Option<&str>,
    ) -> Result<Value, String> {
        let query = query.trim();
        if query.chars().count() > 500 {
            return Err("That search is too long.".into());
        }
        match account {
            Some(id) => {
                self.require(id)?;
                if !Mail::folder_ok(id, folder) && !is_role(folder) {
                    return Err("That folder is not one of the account's.".into());
                }
                let fid = self.resolve(id, folder).await?;
                if !query.is_empty() {
                    return self.search(id, &fid, query, cursor).await;
                }
                self.list_one(id, &fid, cursor).await
            }
            None => {
                let role = if is_role(folder) { folder } else { "inbox" };
                self.list_all(role, query, cursor).await
            }
        }
    }

    async fn list_one(&self, id: &str, fid: &str, cursor: Option<&str>) -> Result<Value, String> {
        let offset = parse_offset(cursor);
        let (used_live, offline) = self.ensure_rows(id, fid, offset + PAGE).await;
        let rows = self.0.cache.rows(id, fid, offset, PAGE)?;
        let count = self.0.cache.row_count(id, fid)?;
        let complete = self
            .0
            .cache
            .state(id, fid)?
            .map(|s| s.complete)
            .unwrap_or(false);
        let more = count > offset + PAGE || (!complete && !offline && !rows.is_empty());
        let k = key(id, fid);
        if !used_live && self.stale(&k) {
            let me = self.clone();
            let (a, f) = (id.to_string(), fid.to_string());
            tokio::spawn(async move {
                let (changed, _) = me.refresh_folder(&a, &f).await;
                if changed {
                    me.emit(Event::Changed {
                        account: a,
                        folder: f,
                    });
                }
            });
        }
        Ok(json!({
            "rows": rows,
            "cursor": if more { Value::from(format!("o:{}", offset + PAGE)) } else { Value::Null },
            "source": if used_live { "live" } else { "cache" },
            "offline": offline,
        }))
    }

    /// Make sure the cache holds at least `needed` rows of a folder, or
    /// everything the folder has → (live used, offline).
    async fn ensure_rows(&self, id: &str, fid: &str, needed: i64) -> (bool, bool) {
        let mut used_live = false;
        let mut offline = false;
        for _ in 0..6 {
            let count = self.0.cache.row_count(id, fid).unwrap_or(0);
            let state = self.0.cache.state(id, fid).ok().flatten();
            match state {
                None => {
                    used_live = true;
                    let (_, _) = self.refresh_folder(id, fid).await;
                    if self.0.cache.state(id, fid).ok().flatten().is_none() {
                        offline = true;
                        break;
                    }
                }
                Some(s) if count < needed && !s.complete => {
                    used_live = true;
                    if !self.load_older(id, fid).await {
                        offline = true;
                        break;
                    }
                }
                _ => break,
            }
        }
        if offline {
            let state = self.held(id).map(|(a, _)| a.state).unwrap_or_default();
            offline = state == "offline";
        }
        (used_live, offline)
    }

    async fn list_all(
        &self,
        role: &str,
        query: &str,
        cursor: Option<&str>,
    ) -> Result<Value, String> {
        let offset = parse_offset(cursor);
        let ids = self.account_ids();

        let mut rows: Vec<Row> = Vec::new();
        let mut any_live = false;
        let mut any_offline = false;
        let mut more = false;
        let futs = ids.iter().map(|id| async move {
            let fid = self.resolve(id, role).await.ok()?;
            if !query.is_empty() {
                let v = self.search(id, &fid, query, None).await.ok()?;
                let rs: Vec<Row> = serde_json::from_value(v["rows"].clone()).unwrap_or_default();
                return Some((rs, true, false, false, id.clone(), fid));
            }
            let (live, offline) = self.ensure_rows(id, &fid, offset + PAGE).await;
            let rs = self.0.cache.rows(id, &fid, 0, offset + PAGE).ok()?;
            let count = self.0.cache.row_count(id, &fid).unwrap_or(0);
            let complete = self
                .0
                .cache
                .state(id, &fid)
                .ok()
                .flatten()
                .map(|s| s.complete)
                .unwrap_or(false);
            Some((
                rs,
                live,
                offline,
                count > offset + PAGE || !complete,
                id.clone(),
                fid,
            ))
        });
        for part in futures_util::future::join_all(futs)
            .await
            .into_iter()
            .flatten()
        {
            let (rs, live, offline, has_more, id, fid) = part;

            rows.extend(rs);
            any_live |= live;
            any_offline |= offline;
            more |= has_more;
            let k = key(&id, &fid);
            if query.is_empty() && !live && self.stale(&k) {
                let me = self.clone();
                tokio::spawn(async move {
                    let (changed, _) = me.refresh_folder(&id, &fid).await;
                    if changed {
                        me.emit(Event::Changed {
                            account: id,
                            folder: fid,
                        });
                    }
                });
            }
        }
        rows.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.key.cmp(&b.key)));
        let total = rows.len() as i64;
        let page: Vec<Row> = rows
            .into_iter()
            .skip(offset as usize)
            .take(PAGE as usize)
            .collect();
        more = more || total > offset + PAGE;
        Ok(json!({
            "rows": page,
            "cursor": if more && !page.is_empty() { Value::from(format!("o:{}", offset + PAGE)) } else { Value::Null },
            "source": if any_live { "live" } else { "cache" },
            "offline": any_offline,
        }))
    }

    /// Refresh a folder's first window from the server → (rows changed,
    /// messages that are new since the last look).
    pub async fn refresh_folder(&self, id: &str, fid: &str) -> (bool, usize) {
        let k = key(id, fid);
        if !self.begin(&k) {
            self.wait_free(&k).await;
            return (false, 0);
        }
        let out = if Mail::is_gmail(id) {
            self.refresh_gmail(id, fid).await
        } else {
            self.refresh_imap(id, fid).await
        };
        self.end(&k);
        out.unwrap_or((false, 0))
    }

    async fn refresh_imap(&self, id: &str, fid: &str) -> Result<(bool, usize), String> {
        let rec = self.record(id)?;
        let me = rec.from_email();
        let slot = self.slot(id).await;
        let mut guard = slot.lock().await;
        let conn = self.ensure_conn(id, &mut guard).await?;
        let sel = match conn.select(fid).await {
            Ok(s) => s,
            Err(f) => return Err(self.imap_failed(id, &mut guard, f)),
        };
        let before = self.0.cache.all_rows(id, fid)?;
        let mut state = self.0.cache.state(id, fid)?;
        if let Some(s) = &state {
            if s.uidvalidity != sel.uidvalidity {
                self.0.cache.clear_folder(id, fid)?;
                state = None;
            }
        }
        let mut new_count = 0usize;
        let mut state = match state {
            None => {
                let lo = sel.uidnext.saturating_sub(imap::WINDOW).max(1);
                let (metas, parts) = match conn.fetch_meta(&format!("{lo}:*"), id, fid).await {
                    Ok(v) => v,
                    Err(f) => return Err(self.imap_failed(id, &mut guard, f)),
                };
                let highest = metas
                    .iter()
                    .map(|m| m.uid)
                    .max()
                    .unwrap_or(sel.uidnext.saturating_sub(1));
                self.0.cache.upsert_meta(&metas)?;
                for (uid, snippet) in conn.fetch_snippets(&parts).await {
                    let _ = self.0.cache.set_snippet(id, fid, uid, &snippet);
                }
                FolderState {
                    account: id.to_string(),
                    folder: fid.to_string(),
                    uidvalidity: sel.uidvalidity,
                    highest_uid: highest,
                    lowest_uid: lo,
                    complete: lo <= 1,
                    history_id: 0,
                    page_token: String::new(),
                }
            }
            Some(mut s) => {
                if sel.uidnext > s.highest_uid + 1 {
                    let (metas, parts) = match conn
                        .fetch_meta(&format!("{}:*", s.highest_uid + 1), id, fid)
                        .await
                    {
                        Ok(v) => v,
                        Err(f) => return Err(self.imap_failed(id, &mut guard, f)),
                    };
                    let known: HashSet<u32> =
                        self.0.cache.meta(id, fid)?.iter().map(|m| m.uid).collect();
                    let fresh: Vec<MetaRow> = metas
                        .into_iter()
                        .filter(|m| m.uid > s.highest_uid && !known.contains(&m.uid))
                        .collect();
                    // news is what arrived unread; a read message moved back
                    // into the inbox is not
                    new_count = fresh.iter().filter(|m| m.unread).count();
                    s.highest_uid = fresh.iter().map(|m| m.uid).max().unwrap_or(s.highest_uid);
                    self.0.cache.upsert_meta(&fresh)?;
                    for (uid, snippet) in conn.fetch_snippets(&parts).await {
                        let _ = self.0.cache.set_snippet(id, fid, uid, &snippet);
                    }
                }
                // flags from elsewhere, and what was moved away
                if s.highest_uid >= s.lowest_uid && sel.exists > 0 {
                    let flags = match conn
                        .fetch_flags(&format!("{}:{}", s.lowest_uid, s.highest_uid))
                        .await
                    {
                        Ok(v) => v,
                        Err(f) => return Err(self.imap_failed(id, &mut guard, f)),
                    };
                    let present: HashSet<u32> = flags.iter().map(|(u, _, _)| *u).collect();
                    for (uid, unread, starred) in &flags {
                        let _ = self.0.cache.set_meta_flags(
                            id,
                            fid,
                            *uid,
                            Some(*unread),
                            Some(*starred),
                        );
                    }
                    let gone: Vec<u32> = self
                        .0
                        .cache
                        .meta(id, fid)?
                        .iter()
                        .map(|m| m.uid)
                        .filter(|u| !present.contains(u))
                        .collect();
                    if !gone.is_empty() {
                        self.0.cache.delete_meta(id, fid, &gone)?;
                        for u in &gone {
                            let _ = self.0.cache.forget_raw(id, fid, &u.to_string());
                        }
                    }
                } else if sel.exists == 0 {
                    let all: Vec<u32> = self.0.cache.meta(id, fid)?.iter().map(|m| m.uid).collect();
                    self.0.cache.delete_meta(id, fid, &all)?;
                }
                s
            }
        };
        if sel.exists == 0 {
            state.complete = true;
        }
        self.0.cache.set_state(&state)?;
        let metas = self.0.cache.meta(id, fid)?;
        let rows = rows_from_meta(id, fid, &me, &metas);
        self.0.cache.replace_rows(id, fid, &rows)?;
        let unread = conn.unseen_count().await.ok().map(|u| u as i64);
        drop(guard);
        self.update_folder_counts(id, fid, unread, Some(sel.exists as i64));
        Ok((before != rows, new_count))
    }

    async fn refresh_gmail(&self, id: &str, fid: &str) -> Result<(bool, usize), String> {
        let token = self.token(id).await?;
        let me = self.held(id).map(|(a, _)| a.email).unwrap_or_default();
        let label = (fid != ALL_MAIL).then_some(fid);
        let (listed, next) = self
            .0
            .gmail
            .threads_page(&token, label, "", None)
            .await
            .map_err(|f| self.gmail_failed(id, &f))?;
        let before = self.0.cache.all_rows(id, fid)?;
        let known: HashSet<String> = before.iter().flat_map(|r| r.ids.iter().cloned()).collect();
        // a thread whose historyId has not moved is the row already here:
        // only the others are asked for (a quiet inbox costs one request)
        let seen = self.0.cache.thread_history(id).unwrap_or_default();
        let mut kept: Vec<Row> = Vec::new();
        let mut ask: Vec<String> = Vec::new();
        for (t, h) in &listed {
            let same = *h > 0 && seen.get(t) == Some(h);
            match before.iter().find(|r| &r.thread == t) {
                Some(r) if same => kept.push(r.clone()),
                _ => ask.push(t.clone()),
            }
        }
        let (mut rows, mut history) = self.gmail_rows(id, fid, &me, &token, &ask).await?;
        let fetched: Vec<(String, u64)> = listed
            .iter()
            .filter(|(t, _)| ask.contains(t))
            .cloned()
            .collect();
        let _ = self.0.cache.set_thread_history(id, &fetched);
        history = history.max(listed.iter().map(|(_, h)| *h).max().unwrap_or(0));
        rows.extend(kept);
        let new_count = rows
            .iter()
            .flat_map(|r| r.ids.iter())
            .filter(|i| !known.contains(*i))
            .count();
        self.0.cache.merge_rows(id, fid, &rows, true)?;
        let mut state = self.0.cache.state(id, fid)?.unwrap_or(FolderState {
            account: id.to_string(),
            folder: fid.to_string(),
            ..FolderState::default()
        });
        state.page_token = next.clone().unwrap_or_default();
        state.complete = next.is_none();
        state.uidvalidity = 1;
        self.0.cache.set_state(&state)?;
        self.baseline_history(id, history)?;
        let after = self.0.cache.all_rows(id, fid)?;
        // counts
        if fid != ALL_MAIL {
            if let Ok(l) = self.0.gmail.label(&token, fid).await {
                self.update_folder_counts(id, fid, Some(l.unread), Some(l.total));
            }
        }
        if !self
            .held(id)
            .map(|(a, _)| a.state == "ok" || a.state == "scope")
            .unwrap_or(false)
        {
            self.set_state(id, "ok", "");
        }
        Ok((
            before != after,
            if before.is_empty() { 0 } else { new_count },
        ))
    }

    /// The account-level historyId lives under folder "".
    fn baseline_history(&self, id: &str, seen: u64) -> Result<(), String> {
        let mut s = self.0.cache.state(id, "")?.unwrap_or(FolderState {
            account: id.to_string(),
            folder: String::new(),
            ..FolderState::default()
        });
        if s.history_id == 0 && seen > 0 {
            s.history_id = seen;
            self.0.cache.set_state(&s)?;
        }
        Ok(())
    }

    /// Thread metadata for a page of thread ids, 8 at a time → rows and the
    /// highest historyId seen.
    async fn gmail_rows(
        &self,
        id: &str,
        fid: &str,
        me: &str,
        token: &str,
        ids: &[String],
    ) -> Result<(Vec<Row>, u64), String> {
        let mut rows = Vec::new();
        let mut history = 0u64;
        for chunk in ids.chunks(gmail::CONCURRENCY) {
            let gets = chunk.iter().map(|t| self.0.gmail.thread_meta(token, t));
            for r in futures_util::future::join_all(gets).await {
                let t = r.map_err(|f| self.gmail_failed(id, &f))?;
                history = history.max(t.history_id);
                if let Some(row) = row_from_gmail(id, fid, me, &t) {
                    rows.push(row);
                }
            }
        }
        Ok((rows, history))
    }

    /// Older rows: the next IMAP window / Gmail page → false when nothing
    /// could be fetched.
    async fn load_older(&self, id: &str, fid: &str) -> bool {
        let k = format!("{}\u{0}older", key(id, fid));
        if !self.begin(&k) {
            return false;
        }
        let out = if Mail::is_gmail(id) {
            self.older_gmail(id, fid).await
        } else {
            self.older_imap(id, fid).await
        };
        self.end(&k);
        out.is_ok()
    }

    async fn older_imap(&self, id: &str, fid: &str) -> Result<(), String> {
        let rec = self.record(id)?;
        let Some(mut state) = self.0.cache.state(id, fid)? else {
            return Err("no state".into());
        };
        if state.complete || state.lowest_uid <= 1 {
            state.complete = true;
            return self.0.cache.set_state(&state);
        }
        let slot = self.slot(id).await;
        let mut guard = slot.lock().await;
        let conn = self.ensure_conn(id, &mut guard).await?;
        if let Err(f) = conn.ensure_selected(fid).await {
            return Err(self.imap_failed(id, &mut guard, f));
        }
        let hi = state.lowest_uid - 1;
        let lo = hi.saturating_sub(imap::WINDOW).max(1);
        let (metas, parts) = match conn.fetch_meta(&format!("{lo}:{hi}"), id, fid).await {
            Ok(v) => v,
            Err(f) => return Err(self.imap_failed(id, &mut guard, f)),
        };
        self.0.cache.upsert_meta(&metas)?;
        for (uid, snippet) in conn.fetch_snippets(&parts).await {
            let _ = self.0.cache.set_snippet(id, fid, uid, &snippet);
        }
        drop(guard);
        state.lowest_uid = lo;
        state.complete = lo <= 1;
        self.0.cache.set_state(&state)?;
        let all = self.0.cache.meta(id, fid)?;
        let rows = rows_from_meta(id, fid, &rec.from_email(), &all);
        self.0.cache.replace_rows(id, fid, &rows)
    }

    async fn older_gmail(&self, id: &str, fid: &str) -> Result<(), String> {
        let Some(mut state) = self.0.cache.state(id, fid)? else {
            return Err("no state".into());
        };
        if state.complete || state.page_token.is_empty() {
            state.complete = true;
            return self.0.cache.set_state(&state);
        }
        let token = self.token(id).await?;
        let me = self.held(id).map(|(a, _)| a.email).unwrap_or_default();
        let label = (fid != ALL_MAIL).then_some(fid);
        let (ids, next) = self
            .0
            .gmail
            .threads_list(&token, label, "", Some(&state.page_token))
            .await
            .map_err(|f| self.gmail_failed(id, &f))?;
        let (rows, _) = self.gmail_rows(id, fid, &me, &token, &ids).await?;
        self.0.cache.merge_rows(id, fid, &rows, false)?;
        state.page_token = next.clone().unwrap_or_default();
        state.complete = next.is_none();
        self.0.cache.set_state(&state)
    }

    /// A search is live and uncached; the cursor is the server's.
    async fn search(
        &self,
        id: &str,
        fid: &str,
        q: &str,
        cursor: Option<&str>,
    ) -> Result<Value, String> {
        if Mail::is_gmail(id) {
            let token = self.token(id).await?;
            let me = self.held(id).map(|(a, _)| a.email).unwrap_or_default();
            let label = (fid != ALL_MAIL).then_some(fid);
            let page = cursor.and_then(|c| c.strip_prefix("g:"));
            let (ids, next) = self
                .0
                .gmail
                .threads_list(&token, label, q, page)
                .await
                .map_err(|f| self.gmail_failed(id, &f))?;
            let (rows, _) = self.gmail_rows(id, fid, &me, &token, &ids).await?;
            return Ok(json!({
                "rows": rows,
                "cursor": next.map(|n| Value::from(format!("g:{n}"))).unwrap_or(Value::Null),
                "source": "live",
                "offline": false,
            }));
        }
        let rec = self.record(id)?;
        let offset = parse_offset(cursor) as usize;
        let slot = self.slot(id).await;
        let mut guard = slot.lock().await;
        let conn = self.ensure_conn(id, &mut guard).await?;
        if let Err(f) = conn.ensure_selected(fid).await {
            return Err(self.imap_failed(id, &mut guard, f));
        }
        let uids = match conn.search_text(q).await {
            Ok(u) => u,
            Err(f) => return Err(self.imap_failed(id, &mut guard, f)),
        };
        let page: Vec<u32> = uids
            .iter()
            .skip(offset)
            .take(PAGE as usize)
            .copied()
            .collect();
        let mut rows = Vec::new();
        if !page.is_empty() {
            let (metas, parts) = match conn.fetch_meta(&imap::uid_set(&page), id, fid).await {
                Ok(v) => v,
                Err(f) => return Err(self.imap_failed(id, &mut guard, f)),
            };
            let snippets = conn.fetch_snippets(&parts).await;
            let metas: Vec<MetaRow> = metas
                .into_iter()
                .map(|mut m| {
                    if let Some((_, s)) = snippets.iter().find(|(u, _)| *u == m.uid) {
                        m.snippet = s.clone();
                    }
                    m
                })
                .collect();
            // real metadata of the folder: worth keeping for `thread`
            let _ = self.0.cache.upsert_meta(&metas);
            rows = rows_from_meta(id, fid, &rec.from_email(), &metas);
        }
        drop(guard);
        Ok(json!({
            "rows": rows,
            "cursor": if uids.len() > offset + PAGE as usize { Value::from(format!("o:{}", offset + PAGE as usize)) } else { Value::Null },
            "source": "live",
            "offline": false,
        }))
    }

    // ── messages ────────────────────────────────────────────────────────

    /// The raw bytes of one message, from the cache or the server.
    async fn raw_of(&self, id: &str, fid: &str, mid: &str) -> Result<Fetched, String> {
        if Mail::is_gmail(id) {
            if !gmail_id_ok(mid) {
                return Err("That message id is not valid.".into());
            }
            let token = self.token(id).await?;
            // labels are fresh from Gmail even when the bytes are cached
            let (raw, labels) = match self.0.cache.raw(id, fid, mid)? {
                Some(raw) => {
                    let labels = self
                        .0
                        .gmail
                        .thread_messages(&token, mid)
                        .await
                        .ok()
                        .and_then(|ms| ms.into_iter().find(|(i, _)| i == mid).map(|(_, l)| l))
                        .unwrap_or_default();
                    (raw, labels)
                }
                None => {
                    let (raw, labels, _) = self
                        .0
                        .gmail
                        .message_raw(&token, mid)
                        .await
                        .map_err(|f| self.gmail_failed(id, &f))?;
                    self.0.cache.put_raw(id, fid, mid, &raw)?;
                    (raw, labels)
                }
            };
            return Ok(Fetched {
                folder: fid.to_string(),
                id: mid.to_string(),
                raw,
                unread: labels.iter().any(|l| l == "UNREAD"),
                starred: labels.iter().any(|l| l == "STARRED"),
            });
        }
        if !imap_id_ok(mid) {
            return Err("That message id is not valid.".into());
        }
        let uid: u32 = mid
            .parse()
            .map_err(|_| "That message id is not valid.".to_string())?;
        let meta = self
            .0
            .cache
            .meta(id, fid)?
            .into_iter()
            .find(|m| m.uid == uid);
        if let Some(raw) = self.0.cache.raw(id, fid, mid)? {
            return Ok(Fetched {
                folder: fid.to_string(),
                id: mid.to_string(),
                raw,
                unread: meta.as_ref().map(|m| m.unread).unwrap_or(false),
                starred: meta.as_ref().map(|m| m.starred).unwrap_or(false),
            });
        }
        let slot = self.slot(id).await;
        let mut guard = slot.lock().await;
        let conn = self.ensure_conn(id, &mut guard).await?;
        if let Err(f) = conn.ensure_selected(fid).await {
            return Err(self.imap_failed(id, &mut guard, f));
        }
        let (raw, unread, starred) = match conn.fetch_raw(uid).await {
            Ok(v) => v,
            Err(f) => return Err(self.imap_failed(id, &mut guard, f)),
        };
        drop(guard);
        self.0.cache.put_raw(id, fid, mid, &raw)?;
        Ok(Fetched {
            folder: fid.to_string(),
            id: mid.to_string(),
            raw,
            unread,
            starred,
        })
    }

    fn to_message(&self, id: &str, f: &Fetched, thread: &str) -> Message {
        let p = mime::parse(&f.raw);
        let trusted = self.0.cache.trusted(&p.from.email).unwrap_or(false);
        let mut people = vec![p.from.clone()];
        people.extend(p.to.iter().cloned());
        people.extend(p.cc.iter().cloned());
        let _ = self.0.cache.saw_people(&people, false);
        mime::to_message(
            &p, id, &f.folder, &f.id, thread, f.unread, f.starred, trusted,
        )
    }

    /// `thread`: the messages, oldest first.
    pub async fn thread(&self, account: &str, folder: &str, thread: &str) -> Result<Value, String> {
        self.require(account)?;
        if !Mail::folder_ok(account, folder) {
            return Err("That folder is not one of the account's.".into());
        }
        let fid = self.resolve(account, folder).await?;
        let mut messages: Vec<Message> = Vec::new();
        if Mail::is_gmail(account) {
            if !gmail_id_ok(thread) {
                return Err("That thread id is not valid.".into());
            }
            let token = self.token(account).await?;
            let members = self
                .0
                .gmail
                .thread_messages(&token, thread)
                .await
                .map_err(|f| self.gmail_failed(account, &f))?;
            for (mid, labels) in members {
                let raw = match self.0.cache.raw(account, &fid, &mid)? {
                    Some(r) => r,
                    None => {
                        let (raw, _, _) = self
                            .0
                            .gmail
                            .message_raw(&token, &mid)
                            .await
                            .map_err(|f| self.gmail_failed(account, &f))?;
                        self.0.cache.put_raw(account, &fid, &mid, &raw)?;
                        raw
                    }
                };
                let f = Fetched {
                    folder: fid.clone(),
                    id: mid,
                    raw,
                    unread: labels.iter().any(|l| l == "UNREAD"),
                    starred: labels.iter().any(|l| l == "STARRED"),
                };
                messages.push(self.to_message(account, &f, thread));
            }
        } else {
            if thread.len() > 998 || thread.chars().any(char::is_control) {
                return Err("That thread id is not valid.".into());
            }
            let rec = self.record(account)?;
            let metas = self.0.cache.meta(account, &fid)?;
            let rows = rows_from_meta(account, &fid, &rec.from_email(), &metas);
            let Some(row) = rows.into_iter().find(|r| r.thread == thread) else {
                return Err("That conversation is no longer in the folder.".into());
            };
            for mid in &row.ids {
                let f = self.raw_of(account, &fid, mid).await?;
                messages.push(self.to_message(account, &f, thread));
            }
            // my replies live in Sent (§4.4)
            let sent = self
                .0
                .cache
                .folders(account)?
                .unwrap_or_default()
                .into_iter()
                .find(|f| f.role == "sent")
                .map(|f| f.id);
            if let Some(sent) = sent.filter(|s| *s != fid) {
                let present: HashSet<String> =
                    messages.iter().map(|m| m.message_id.clone()).collect();
                let mut terms: Vec<String> = Vec::new();
                for m in &messages {
                    if !m.message_id.is_empty() {
                        terms.push(format!("HEADER In-Reply-To {}", imap::quote(&m.message_id)));
                    }
                    for r in m.references.iter().chain(std::iter::once(&m.in_reply_to)) {
                        if !r.is_empty() && !present.contains(r) {
                            terms.push(format!("HEADER Message-ID {}", imap::quote(r)));
                        }
                    }
                }
                terms.sort();
                terms.dedup();
                terms.truncate(12);
                if !terms.is_empty() {
                    let mut criteria = terms.pop().unwrap_or_default();
                    while let Some(t) = terms.pop() {
                        criteria = format!("OR {t} {criteria}");
                    }
                    if let Ok(uids) = self.sent_search(account, &sent, &criteria).await {
                        for uid in uids.into_iter().take(50) {
                            if let Ok(f) = self.raw_of(account, &sent, &uid.to_string()).await {
                                let m = self.to_message(account, &f, thread);
                                if !present.contains(&m.message_id) {
                                    messages.push(m);
                                }
                            }
                        }
                    }
                }
            }
            messages.sort_by_key(|m| (m.date, m.id.parse::<u32>().unwrap_or(0)));
        }
        // a thread opened tells whether it carries attachments (Gmail's
        // metadata did not say)
        if let Ok(Some(mut row)) = self.0.cache.row(account, &fid, thread) {
            let has = messages
                .iter()
                .any(|m| m.attachments.iter().any(|a| !a.inline));
            if row.attachments != has {
                row.attachments = has;
                let _ = self.0.cache.put_row(&row);
            }
        }
        Ok(json!({ "messages": messages }))
    }

    async fn sent_search(&self, id: &str, sent: &str, criteria: &str) -> Result<Vec<u32>, String> {
        let slot = self.slot(id).await;
        let mut guard = slot.lock().await;
        let conn = self.ensure_conn(id, &mut guard).await?;
        if let Err(f) = conn.ensure_selected(sent).await {
            return Err(self.imap_failed(id, &mut guard, f));
        }
        conn.search(criteria)
            .await
            .map_err(|f| self.imap_failed(id, &mut guard, f))
    }

    /// `message`: one message by id.
    pub async fn message(&self, account: &str, folder: &str, mid: &str) -> Result<Value, String> {
        self.require(account)?;
        if !Mail::folder_ok(account, folder) {
            return Err("That folder is not one of the account's.".into());
        }
        let fid = self.resolve(account, folder).await?;
        let f = self.raw_of(account, &fid, mid).await?;
        let thread = self.thread_of(account, &fid, mid).await;
        Ok(serde_json::to_value(self.to_message(account, &f, &thread)).unwrap_or(Value::Null))
    }

    async fn thread_of(&self, account: &str, fid: &str, mid: &str) -> String {
        if let Ok(rows) = self.0.cache.all_rows(account, fid) {
            if let Some(r) = rows.iter().find(|r| r.ids.iter().any(|i| i == mid)) {
                return r.thread.clone();
            }
        }
        if Mail::is_gmail(account) {
            if let Ok(token) = self.token(account).await {
                if let Ok((_, _, t)) = self.0.gmail.message_raw(&token, mid).await {
                    return t;
                }
            }
            return mid.to_string();
        }
        let rec = self.record(account).ok();
        let metas = self.0.cache.meta(account, fid).unwrap_or_default();
        let me = rec.map(|r| r.from_email()).unwrap_or_default();
        rows_from_meta(account, fid, &me, &metas)
            .into_iter()
            .find(|r| r.ids.iter().any(|i| i == mid))
            .map(|r| r.thread)
            .unwrap_or_else(|| format!("uid:{mid}"))
    }

    // ── actions ─────────────────────────────────────────────────────────

    /// `mark`: read/unread/star/unstar.
    pub async fn mark(
        &self,
        account: &str,
        folder: &str,
        ids: &[String],
        what: &str,
    ) -> Result<(), String> {
        self.require(account)?;
        Mail::ids_ok(account, ids)?;
        if !Mail::folder_ok(account, folder) {
            return Err("That folder is not one of the account's.".into());
        }
        let fid = self.resolve(account, folder).await?;
        let (unread, starred): (Option<bool>, Option<bool>) = match what {
            "read" => (Some(false), None),
            "unread" => (Some(true), None),
            "star" => (None, Some(true)),
            "unstar" => (None, Some(false)),
            _ => return Err("mark is read, unread, star or unstar.".into()),
        };
        if Mail::is_gmail(account) {
            let token = self.token(account).await?;
            let (add, remove): (Vec<&str>, Vec<&str>) = match what {
                "read" => (vec![], vec!["UNREAD"]),
                "unread" => (vec!["UNREAD"], vec![]),
                "star" => (vec!["STARRED"], vec![]),
                _ => (vec![], vec!["STARRED"]),
            };
            self.0
                .gmail
                .batch_modify(&token, ids, &add, &remove)
                .await
                .map_err(|f| self.gmail_failed(account, &f))?;
            // the cached rows follow, so the list is right at once
            for mut row in self.0.cache.all_rows(account, &fid)? {
                if row.ids.iter().any(|i| ids.contains(i)) {
                    if let Some(u) = unread {
                        row.unread = u;
                    }
                    if let Some(s) = starred {
                        row.starred = s;
                    }
                    let _ = self.0.cache.put_row(&row);
                }
            }
        } else {
            let uids: Vec<u32> = ids.iter().filter_map(|i| i.parse().ok()).collect();
            let set = imap::uid_set(&uids);
            let (flag, add) = match what {
                "read" => ("\\Seen", true),
                "unread" => ("\\Seen", false),
                "star" => ("\\Flagged", true),
                _ => ("\\Flagged", false),
            };
            let slot = self.slot(account).await;
            let mut guard = slot.lock().await;
            let conn = self.ensure_conn(account, &mut guard).await?;
            if let Err(f) = conn.ensure_selected(&fid).await {
                return Err(self.imap_failed(account, &mut guard, f));
            }
            if let Err(f) = conn.store(&set, flag, add).await {
                return Err(self.imap_failed(account, &mut guard, f));
            }
            let count = conn.unseen_count().await.ok().map(|u| u as i64);
            drop(guard);
            for u in &uids {
                let _ = self
                    .0
                    .cache
                    .set_meta_flags(account, &fid, *u, unread, starred);
            }
            let rec = self.record(account)?;
            let metas = self.0.cache.meta(account, &fid)?;
            let _ = self.0.cache.replace_rows(
                account,
                &fid,
                &rows_from_meta(account, &fid, &rec.from_email(), &metas),
            );
            self.update_folder_counts(account, &fid, count, None);
        }
        Ok(())
    }

    /// `move_to`: archive, trash, inbox, spam or a folder → where they are
    /// now, for undo.
    pub async fn move_to(
        &self,
        account: &str,
        folder: &str,
        ids: &[String],
        to: &str,
    ) -> Result<Value, String> {
        self.require(account)?;
        Mail::ids_ok(account, ids)?;
        if !Mail::folder_ok(account, folder) || (!Mail::folder_ok(account, to) && !is_role(to)) {
            return Err("That folder is not one of the account's.".into());
        }
        let fid = self.resolve(account, folder).await?;
        if Mail::is_gmail(account) {
            let token = self.token(account).await?;
            let g = &self.0.gmail;
            let fail = |f: gmail::Fail| self.gmail_failed(account, &f);
            let now_in: String = match to {
                "archive" => {
                    g.batch_modify(&token, ids, &[], &["INBOX"])
                        .await
                        .map_err(fail)?;
                    ALL_MAIL.into()
                }
                "trash" => {
                    for chunk in ids.chunks(gmail::CONCURRENCY) {
                        let ops = chunk.iter().map(|i| g.trash(&token, i));
                        for r in futures_util::future::join_all(ops).await {
                            r.map_err(fail)?;
                        }
                    }
                    "TRASH".into()
                }
                "inbox" | "INBOX" => {
                    if fid == "TRASH" {
                        for chunk in ids.chunks(gmail::CONCURRENCY) {
                            let ops = chunk.iter().map(|i| g.untrash(&token, i));
                            for r in futures_util::future::join_all(ops).await {
                                r.map_err(fail)?;
                            }
                        }
                    }
                    let remove: Vec<&str> = if fid == "SPAM" { vec!["SPAM"] } else { vec![] };
                    g.batch_modify(&token, ids, &["INBOX"], &remove)
                        .await
                        .map_err(fail)?;
                    "INBOX".into()
                }
                "spam" | "SPAM" => {
                    g.batch_modify(&token, ids, &["SPAM"], &["INBOX"])
                        .await
                        .map_err(fail)?;
                    "SPAM".into()
                }
                label => {
                    let dest = self.resolve(account, label).await?;
                    if dest == ALL_MAIL {
                        g.batch_modify(&token, ids, &[], &["INBOX"])
                            .await
                            .map_err(fail)?;
                    } else {
                        let remove: Vec<&str> = if fid == ALL_MAIL || fid == dest {
                            vec![]
                        } else {
                            vec![fid.as_str()]
                        };
                        g.batch_modify(&token, ids, &[dest.as_str()], &remove)
                            .await
                            .map_err(fail)?;
                    }
                    dest
                }
            };
            if now_in != fid {
                for row in self.0.cache.all_rows(account, &fid)? {
                    if row.ids.iter().all(|i| ids.contains(i))
                        && row.ids.iter().any(|i| ids.contains(i))
                    {
                        let _ = self.0.cache.delete_row(account, &fid, &row.thread);
                    }
                }
                if now_in != ALL_MAIL {
                    self.refresh_later(account, &now_in);
                }
                self.update_folder_counts(account, &fid, None, None);
            }
            return Ok(json!({ "ok": true, "undo": { "folder": now_in, "ids": ids } }));
        }
        // IMAP
        let dest = match to {
            "archive" | "trash" | "inbox" | "spam" => {
                self.resolve(account, to).await.map_err(|_| {
                    format!(
                        "This account has no {} folder.",
                        match to {
                            "archive" => "Archive",
                            "trash" => "Trash",
                            "spam" => "Spam",
                            _ => "Inbox",
                        }
                    )
                })?
            }
            other => self.resolve(account, other).await?,
        };
        if dest == fid {
            return Ok(json!({ "ok": true, "undo": Value::Null }));
        }
        let uids: Vec<u32> = ids.iter().filter_map(|i| i.parse().ok()).collect();
        let slot = self.slot(account).await;
        let mut guard = slot.lock().await;
        let conn = self.ensure_conn(account, &mut guard).await?;
        if let Err(f) = conn.ensure_selected(&fid).await {
            return Err(self.imap_failed(account, &mut guard, f));
        }
        let moved = match conn.move_to(&imap::uid_set(&uids), &dest).await {
            Ok(v) => v,
            Err(f) => return Err(self.imap_failed(account, &mut guard, f)),
        };
        let count = conn.unseen_count().await.ok().map(|u| u as i64);
        drop(guard);
        self.0.cache.delete_meta(account, &fid, &uids)?;
        for u in &uids {
            let _ = self.0.cache.forget_raw(account, &fid, &u.to_string());
        }
        let rec = self.record(account)?;
        let metas = self.0.cache.meta(account, &fid)?;
        let _ = self.0.cache.replace_rows(
            account,
            &fid,
            &rows_from_meta(account, &fid, &rec.from_email(), &metas),
        );
        self.update_folder_counts(account, &fid, count, None);
        self.refresh_later(account, &dest);
        let undo = if moved.len() == uids.len() {
            json!({ "folder": dest, "ids": moved.iter().map(|u| u.to_string()).collect::<Vec<_>>() })
        } else {
            Value::Null
        };
        Ok(json!({ "ok": true, "undo": undo }))
    }

    /// `send`: build, send, file in Sent.
    pub async fn send(&self, draft: &Draft) -> Result<(), String> {
        let account = self.require(&draft.account)?;
        if !account.can_send {
            return Err(if account.message.is_empty() {
                "This account cannot send mail.".into()
            } else {
                account.message.clone()
            });
        }
        for p in draft.to.iter().chain(&draft.cc).chain(&draft.bcc) {
            if !address_ok(&p.email) {
                return Err(format!("\"{}\" is not a valid email address.", p.email));
            }
        }
        if draft.subject.chars().any(|c| c == '\r' || c == '\n') {
            return Err("The subject is one line.".into());
        }
        let mut out = mime::Outgoing {
            from: Person::new(&account.name, &account.email),
            to: draft.to.clone(),
            cc: draft.cc.clone(),
            bcc: draft.bcc.clone(),
            subject: draft.subject.clone(),
            text: draft.text.clone(),
            html: draft.html.clone(),
            ..mime::Outgoing::default()
        };
        // the files the picker or a drop handed over
        let mut total = 0u64;
        for token in &draft.attachments {
            let path = self
                .0
                .offered
                .lock()
                .ok()
                .and_then(|o| o.get(token).cloned())
                .ok_or_else(|| {
                    "One of the attachments is not a file this window was given.".to_string()
                })?;
            let meta = std::fs::metadata(&path)
                .map_err(|_| format!("{} cannot be read.", path.display()))?;
            total += meta.len();
            if total > MAX_ATTACHMENTS_BYTES {
                return Err(
                    "The attachments are over 25 MB together — most servers refuse that.".into(),
                );
            }
            let bytes =
                std::fs::read(&path).map_err(|_| format!("{} cannot be read.", path.display()))?;
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "file".into());
            out.attachments
                .push((name.clone(), mime_of(&name).to_string(), bytes));
        }
        // the message this answers or forwards
        let mut gmail_thread: Option<String> = None;
        if let Some(r) = &draft.reply {
            if r.account != draft.account {
                return Err("A reply goes out from the account that received the message.".into());
            }
            if !Mail::folder_ok(&r.account, &r.folder) {
                return Err("That folder is not one of the account's.".into());
            }
            let fid = self.resolve(&r.account, &r.folder).await?;
            let f = self.raw_of(&r.account, &fid, &r.id).await?;
            let p = mime::parse(&f.raw);
            if !draft.forward {
                let (irt, refs) = mime::reply_headers(&p.message_id, &p.references, &p.in_reply_to);
                out.in_reply_to = irt;
                out.references = refs;
                if Mail::is_gmail(&draft.account) {
                    gmail_thread = Some(self.thread_of(&draft.account, &fid, &r.id).await);
                }
            } else {
                for a in p.attachments.iter().filter(|a| !a.info.inline) {
                    total += a.data.len() as u64;
                    if total > MAX_ATTACHMENTS_BYTES {
                        return Err(
                            "The attachments are over 25 MB together — most servers refuse that."
                                .into(),
                        );
                    }
                    out.attachments.push((
                        a.info.name.clone(),
                        a.info.mime.clone(),
                        a.data.clone(),
                    ));
                }
            }
        }
        let (raw, _message_id) = mime::build(&out)?;
        let rcpts: Vec<String> = out
            .to
            .iter()
            .chain(&out.cc)
            .chain(&out.bcc)
            .map(|p| p.email.clone())
            .collect();
        if Mail::is_gmail(&draft.account) {
            let token = self.token(&draft.account).await?;
            let with_bcc = mime::with_bcc(&raw, &out.bcc);
            self.0
                .gmail
                .send(&token, &with_bcc, gmail_thread.as_deref())
                .await
                .map_err(|f| self.gmail_failed(&draft.account, &f))?;
            self.refresh_later(&draft.account, "SENT");
            if gmail_thread.is_some() {
                if let Some(r) = &draft.reply {
                    if let Ok(fid) = self.resolve(&r.account, &r.folder).await {
                        self.refresh_later(&draft.account, &fid);
                    }
                }
            }
        } else {
            let rec = self.record(&draft.account)?;
            let password = accounts::smtp_password(&rec).await;
            if password.is_empty() {
                return Err(format!(
                    "The password for {} is not in the keyring — sign in again in ewe Sync.",
                    rec.from_email()
                ));
            }
            smtp::send(&rec, &password, &account.email, &rcpts, &raw).await?;
            drop(password);
            if !smtp::files_sent_itself(&rec.smtp_host) {
                let sent = self
                    .0
                    .cache
                    .folders(&draft.account)?
                    .unwrap_or_default()
                    .into_iter()
                    .find(|f| f.role == "sent")
                    .map(|f| f.id);
                if let Some(sent) = sent {
                    let slot = self.slot(&draft.account).await;
                    let mut guard = slot.lock().await;
                    let conn = self.ensure_conn(&draft.account, &mut guard).await?;
                    if let Err(f) = conn.append(&sent, &raw).await {
                        let why = self.imap_failed(&draft.account, &mut guard, f);
                        return Err(format!(
                            "The message went out, but its copy could not be filed in Sent: {why}"
                        ));
                    }
                    drop(guard);
                    self.refresh_later(&draft.account, &sent);
                }
            }
        }
        let mut people = out.to.clone();
        people.extend(out.cc.iter().cloned());
        people.extend(out.bcc.iter().cloned());
        let _ = self.0.cache.saw_people(&people, true);
        Ok(())
    }

    // ── attachments ─────────────────────────────────────────────────────

    /// Files the window system reported dropped on this window.
    pub fn dropped(&self, paths: &[PathBuf]) {
        if let Ok(mut d) = self.0.dropped.lock() {
            if d.len() > 4096 {
                d.clear();
            }
            d.extend(paths.iter().cloned());
        }
    }

    /// Tokens for files someone chose → `[{token, name, size}]`.
    pub fn offer(&self, paths: &[PathBuf]) -> Vec<Value> {
        let mut out = Vec::new();
        for p in paths {
            let Ok(meta) = std::fs::metadata(p) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let token = random_hex();
            if let Ok(mut o) = self.0.offered.lock() {
                if o.len() > 4096 {
                    o.clear();
                }
                o.insert(token.clone(), p.clone());
            }
            out.push(json!({
                "token": token,
                "name": p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                "size": meta.len(),
            }));
        }
        out
    }

    /// `attach_dropped`: only paths that were really dropped here.
    pub fn attach_dropped(&self, paths: &[String]) -> Vec<Value> {
        let allowed: Vec<PathBuf> = paths
            .iter()
            .map(PathBuf::from)
            .filter(|p| {
                self.0
                    .dropped
                    .lock()
                    .map(|d| d.contains(p))
                    .unwrap_or(false)
            })
            .collect();
        self.offer(&allowed)
    }

    /// One attachment's (name, mime, bytes).
    pub async fn attachment(
        &self,
        account: &str,
        folder: &str,
        mid: &str,
        index: usize,
    ) -> Result<(String, String, Vec<u8>), String> {
        self.require(account)?;
        if !Mail::folder_ok(account, folder) {
            return Err("That folder is not one of the account's.".into());
        }
        let fid = self.resolve(account, folder).await?;
        let f = self.raw_of(account, &fid, mid).await?;
        let p = mime::parse(&f.raw);
        let a = p
            .attachments
            .into_iter()
            .nth(index)
            .ok_or_else(|| "That message has no such attachment.".to_string())?;
        Ok((clean_name(&a.info.name), a.info.mime, a.data))
    }

    /// `attachment_open`: written under the cache with mode 0600, opened
    /// with xdg-open; runnable types are Save-only (§4.6).
    pub async fn attachment_open(
        &self,
        account: &str,
        folder: &str,
        mid: &str,
        index: usize,
    ) -> Result<(), String> {
        let (name, mime, bytes) = self.attachment(account, folder, mid, index).await?;
        if runnable(&name, &mime) || runs_by_content(&bytes) {
            return Err("That file could run when opened — save it instead.".into());
        }
        let open = tools::cache_dir().join("open");
        let dir = open.join(random_hex());
        tools::private_dir(&open)
            .and_then(|_| tools::private_dir(&dir))
            .map_err(|e| format!("The file could not be written: {e}"))?;
        let path = dir.join(&name);
        write_private(&path, &bytes)?;
        if !tools::spawn_reaped("xdg-open", &[&path.to_string_lossy()]) {
            return Err("xdg-open is not installed.".into());
        }
        Ok(())
    }

    // ── people, trust, settings, links ──────────────────────────────────

    pub fn suggest(&self, prefix: &str) -> Vec<Person> {
        self.0.cache.suggest(prefix, 8).unwrap_or_default()
    }

    pub fn trust_sender(&self, email: &str) -> Result<(), String> {
        if !address_ok(email) {
            return Err("That is not an email address.".into());
        }
        self.0.cache.trust(email)
    }

    pub async fn settings(&self) -> Value {
        settings::all().await
    }

    pub async fn set_setting(&self, key: &str, value: &Value) -> Result<(), String> {
        settings::set(key, value).await
    }

    pub fn open_link(&self, url: &str) -> Result<(), String> {
        let u = url.trim();
        let lower = u.to_ascii_lowercase();
        if u.len() > 2048
            || u.chars().any(|c| c.is_control() || c.is_whitespace())
            || !(lower.starts_with("http://") || lower.starts_with("https://"))
        {
            return Err("Only web links open from here.".into());
        }
        if tools::spawn_reaped("xdg-open", &[u]) {
            Ok(())
        } else {
            Err("xdg-open is not installed.".into())
        }
    }

    pub fn open_sync(&self, pane: &str) -> Result<(), String> {
        if !["mail", "google"].contains(&pane) {
            return Err("ewe Sync has no such page.".into());
        }
        if !accounts::sync_app_installed() {
            return Err("ewe Sync is not installed.".into());
        }
        if tools::spawn_reaped("ewe-sync", &["--pane", pane]) {
            Ok(())
        } else {
            Err("ewe Sync could not be started.".into())
        }
    }

    // ── watchers ────────────────────────────────────────────────────────

    fn start_watcher(&self, id: &str) {
        let running = self
            .0
            .watchers
            .lock()
            .map(|w| w.contains_key(id))
            .unwrap_or(true);
        if running {
            return;
        }
        let me = self.clone();
        let account = id.to_string();
        let handle = tokio::spawn(async move {
            if Mail::is_gmail(&account) {
                me.watch_gmail(&account).await;
            } else {
                me.watch_imap(&account).await;
            }
        });
        if let Ok(mut w) = self.0.watchers.lock() {
            w.insert(id.to_string(), handle);
        }
    }

    /// New mail over IDLE on its own connection; a server without IDLE is
    /// polled every 2 minutes (§4.3).
    async fn watch_imap(&self, id: &str) {
        loop {
            let Ok(rec) = self.record(id) else {
                return;
            };
            if !rec.keyring {
                tokio::time::sleep(watch_interval(Duration::from_secs(60))).await;
                continue;
            }
            let password = accounts::password(&rec.host, &rec.user).await;
            if password.is_empty() {
                tokio::time::sleep(watch_interval(Duration::from_secs(60))).await;
                continue;
            }
            let inbox = self
                .resolve(id, "inbox")
                .await
                .unwrap_or_else(|_| "INBOX".into());
            let mut conn = match Conn::connect(&rec, &password).await {
                Ok(c) => c,
                Err(_) => {
                    tokio::time::sleep(watch_interval(Duration::from_secs(60))).await;
                    continue;
                }
            };
            drop(password);
            if conn.select(&inbox).await.is_err() {
                conn.logout().await;
                tokio::time::sleep(watch_interval(Duration::from_secs(60))).await;
                continue;
            }
            let idle = conn.has("IDLE");
            let mut live = Some(conn);
            loop {
                let Some(mut conn) = live.take() else {
                    break;
                };
                let woke = if idle {
                    match conn.idle(watch_interval(IDLE_SPAN)).await {
                        Ok((c, changed)) => {
                            live = Some(c);
                            changed
                        }
                        // the connection is gone with the error
                        Err(_) => break,
                    }
                } else {
                    tokio::time::sleep(watch_interval(POLL_IMAP)).await;
                    if conn.noop().await.is_err() {
                        break;
                    }
                    live = Some(conn);
                    true
                };
                if woke {
                    let (changed, new) = self.refresh_folder(id, &inbox).await;
                    if changed {
                        self.emit(Event::Changed {
                            account: id.to_string(),
                            folder: inbox.clone(),
                        });
                    }
                    if new > 0 {
                        self.emit(Event::New {
                            account: id.to_string(),
                            count: new,
                        });
                    }
                }
            }
            if let Some(c) = live {
                c.logout().await;
            }
            tokio::time::sleep(watch_interval(Duration::from_secs(30))).await;
        }
    }

    /// Gmail: `history.list` every 60 s (§4.2).
    async fn watch_gmail(&self, id: &str) {
        loop {
            tokio::time::sleep(watch_interval(POLL_GMAIL)).await;
            self.poll_history(id).await;
        }
    }

    pub async fn poll_history(&self, id: &str) {
        let Ok(token) = self.token(id).await else {
            return;
        };
        let inbox = "INBOX".to_string();
        let state = self.0.cache.state(id, "").ok().flatten();
        let start = state.as_ref().map(|s| s.history_id).unwrap_or(0);
        if start == 0 {
            // no baseline yet: the inbox refresh sets one
            let (changed, _) = self.refresh_folder(id, &inbox).await;
            if changed {
                self.emit(Event::Changed {
                    account: id.to_string(),
                    folder: inbox,
                });
            }
            return;
        }
        match self.0.gmail.history(&token, start).await {
            Ok(Some(h)) => {
                if h.any {
                    let (changed, _) = self.refresh_folder(id, &inbox).await;
                    let _ = self.refresh_folders(id).await;
                    if changed {
                        self.emit(Event::Changed {
                            account: id.to_string(),
                            folder: inbox.clone(),
                        });
                    }
                    if !h.new_inbox.is_empty() {
                        self.emit(Event::New {
                            account: id.to_string(),
                            count: h.new_inbox.len(),
                        });
                    }
                }
                if h.latest > start {
                    if let Some(mut s) = state {
                        s.history_id = h.latest;
                        let _ = self.0.cache.set_state(&s);
                    }
                }
            }
            Ok(None) => {
                // 404: Gmail no longer knows that id — re-baseline quietly,
                // but what the inbox has that the cache had not is still new
                // mail: the new baseline must not jump over it
                if let Some(mut s) = state {
                    s.history_id = 0;
                    let _ = self.0.cache.set_state(&s);
                }
                let (changed, new) = self.refresh_folder(id, &inbox).await;
                if changed {
                    self.emit(Event::Changed {
                        account: id.to_string(),
                        folder: inbox,
                    });
                }
                if new > 0 {
                    self.emit(Event::New {
                        account: id.to_string(),
                        count: new,
                    });
                }
            }
            Err(f) => {
                self.gmail_failed(id, &f);
            }
        }
    }
}

/// Write a file nobody else can read (mode 0600).
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("The file could not be written: {e}"))?;
    f.write_all(bytes)
        .map_err(|e| format!("The file could not be written: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned_and_runnables_known() {
        assert_eq!(clean_name("../../etc/passwd"), "etc_passwd");
        assert_eq!(clean_name(".hidden"), "hidden");
        assert_eq!(clean_name(""), "attachment");
        assert_eq!(clean_name("a/b\\c.txt"), "a_b_c.txt");
        assert!(runnable("x.sh", "text/plain"));
        assert!(runnable("Setup.EXE", "application/octet-stream"));
        assert!(runnable("thing", "application/x-executable"));
        assert!(runnable("a.AppImage", ""));
        assert!(!runnable("photo.jpg", "image/jpeg"));
        assert!(!runnable("notes.pdf", "application/pdf"));
        assert!(runs_by_content(b"#!/bin/sh\nrm -rf ~"));
        assert!(runs_by_content(b"\x7fELF\x02\x01"));
        assert!(runs_by_content(b"\n[Desktop Entry]\nExec=sh"));
        assert!(!runs_by_content(b"\x89PNG\r\n"));
        assert!(!runs_by_content(b"%PDF-1.7"));
    }

    #[test]
    fn people_newest_first_me_last() {
        let out = people_of(
            vec![
                Person::new("B", "b@x"),
                Person::new("Me", "me@x"),
                Person::new("A", "a@x"),
                Person::new("B2", "b@x"),
            ],
            "me@x",
        );
        assert_eq!(
            out.iter().map(|p| p.email.as_str()).collect::<Vec<_>>(),
            vec!["b@x", "a@x", "me@x"]
        );
    }

    #[test]
    fn rows_come_from_meta() {
        let m = |uid: u32, id: &str, refs: &[&str], from: &str, date: i64, unread: bool| MetaRow {
            account: "imap:me@x".into(),
            folder: "INBOX".into(),
            uid,
            message_id: id.into(),
            in_reply_to: refs.last().map(|s| s.to_string()).unwrap_or_default(),
            references: refs.iter().map(|s| s.to_string()).collect(),
            subject: "Dinner".into(),
            from: Person::new("", from),
            date,
            unread,
            starred: false,
            has_attachment: uid == 2,
            snippet: format!("s{uid}"),
        };
        let rows = rows_from_meta(
            "imap:me@x",
            "INBOX",
            "me@x",
            &[
                m(1, "<a@x>", &[], "nino@x", 10, false),
                m(2, "<b@x>", &["<a@x>"], "me@x", 20, true),
                m(3, "<c@x>", &[], "other@x", 15, false),
            ],
        );
        assert_eq!(rows.len(), 2);
        let r = &rows[0];
        assert_eq!(r.thread, "<a@x>");
        assert_eq!(r.key, "imap:me@x|INBOX|<a@x>");
        assert_eq!(r.ids, vec!["1", "2"]);
        assert_eq!(r.snippet, "s2");
        assert!(r.unread && r.attachments);
        assert_eq!(
            r.people
                .iter()
                .map(|p| p.email.as_str())
                .collect::<Vec<_>>(),
            vec!["nino@x", "me@x"]
        );
        assert_eq!(r.count, 2);
        assert_eq!(rows[1].thread, "<c@x>");
    }

    #[test]
    fn status_line_accounts() {
        let v = status_accounts(&[
            Source::Gmail {
                email: "me@gmail.com".into(),
                name: "Me".into(),
                mail: "read".into(),
            },
            Source::Imap(ImapRecord {
                id: "imap:me@example.org".into(),
                email: "me@example.org".into(),
                name: "".into(),
                host: "imap.example.org".into(),
                port: 993,
                starttls: false,
                user: "me@example.org".into(),
                smtp_host: "smtp.example.org".into(),
                smtp_port: 465,
                smtp_security: "tls".into(),
                smtp_user: "me@example.org".into(),
                keyring: false,
            }),
        ]);
        assert_eq!(v[0]["state"], "scope");
        assert_eq!(v[0]["can_send"], false);
        assert_eq!(v[1]["state"], "keyring");
        assert_eq!(v[1]["id"], "imap:me@example.org");
    }

    #[test]
    fn cursors_and_links() {
        assert_eq!(parse_offset(Some("o:50")), 50);
        assert_eq!(parse_offset(Some("junk")), 0);
        assert_eq!(parse_offset(None), 0);
        assert!(address_ok("a@b.c"));
        assert!(!address_ok("a b@c"));
        assert!(!address_ok("<a@b>"));
    }
}
