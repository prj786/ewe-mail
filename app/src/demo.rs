//! The demo back end: the page's dev mock (`src/lib/devmock.js`) in Rust —
//! the same made-up people, accounts, folders and mail, answering the same
//! commands the same way — for `--shot=` scenes, `--demo` UI work and the
//! tests (which read what each control asked for: [`Demo::calls`]).
//!
//! Its clock is pinned (2026-12-13 10:30, Asia/Tbilisi), so the list's times
//! are the reference shots' (scripts/mock-shot.py pins the page's `Date` the
//! same way). It reaches nothing: no network, no files, no tools — a remote
//! picture it is asked for comes from `app/demo/remote/` (two of the
//! newsletter's), an attachment "opens" and "saves" without a file.
//!
//! Everyone in here is made up.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use mail_core::api::{Answer, Backend, PicturesAnswer};
use mail_core::pictures::Pictures;
use mail_core::sync::Event;
use mail_core::types::{Account, AttachmentInfo, Folder, Message, Person, Row};
use serde_json::{Value, json};
use tokio::sync::broadcast;

/// The demo's "now": 2026-12-13 10:30 in Tbilisi (06:30 UTC), in ms.
pub const NOW: i64 = 1_797_143_400_000;
/// Tbilisi is UTC+4 all year.
pub const OFFSET_HOURS: i8 = 4;

const MIN: i64 = 60_000;
const DAY_MIN: i64 = 24 * 60;

pub const G: &str = "google:ana.beridze@gmail.com";
pub const W: &str = "imap:ana@lomidze.studio";

fn person(name: &str, email: &str) -> Person {
    Person {
        name: name.into(),
        email: email.into(),
    }
}

fn me_g() -> Person {
    person("Ana Beridze", "ana.beridze@gmail.com")
}
fn me_w() -> Person {
    person("Ana Beridze", "ana@lomidze.studio")
}
fn nino() -> Person {
    person("Nino Abashidze", "nino@example.org")
}
fn dato() -> Person {
    person("Dato Gelashvili", "dato.gelashvili@example.org")
}
fn giorgi() -> Person {
    person("Giorgi Lomidze", "giorgi@lomidze.studio")
}
fn salome() -> Person {
    person("Salome Kiknadze", "salome@lomidze.studio")
}
fn mariam() -> Person {
    person("მარიამ კაპანაძე", "mariam@example.org")
}
fn wool() -> Person {
    person("The Wool Weekly", "hello@woolweekly.example")
}
fn shop() -> Person {
    person("Shop Sakartvelo", "orders@shop.example")
}
fn air() -> Person {
    person("Georgian Airways", "no-reply@airways.example")
}
fn google() -> Person {
    person("Google", "no-reply@accounts.google.com")
}
fn github() -> Person {
    person("GitHub", "notifications@github.com")
}
fn luka() -> Person {
    person("Luka Meskhi", "luka@example.org")
}

/// What a scene changes in the mock (devmock.js' query, plus what the
/// reference shooter wrapped: scripts/scenes.md).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Params {
    /// `scene=`: "" | "empty" | "one" | "scope" | "offline"
    pub scene: String,
    /// `slow=<command>`: that command never answers.
    pub slow: Option<String>,
    /// `accounts` fails with this sentence.
    pub accounts_fail: Option<String>,
    /// ewe Sync is not installed.
    pub no_sync: bool,
    /// The work account's state (`auth`, `error`) and message.
    pub work_state: Option<(String, String)>,
    /// `conversations` answers no rows (an empty inbox).
    pub no_rows: bool,
    /// Mail arrives after 12 s (`--demo` only; never in shots or tests).
    pub live: bool,
}

impl Params {
    /// devmock.js' query: `scene=one&slow=thread`.
    pub fn parse(q: &str) -> Params {
        let mut p = Params::default();
        for pair in q.split('&').filter(|s| !s.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            match k {
                "scene" => p.scene = v.to_string(),
                "slow" => p.slow = Some(v.to_string()),
                "nosync" => p.no_sync = true,
                "rows" if v == "0" => p.no_rows = true,
                "live" => p.live = true,
                _ => {}
            }
        }
        p
    }
}

/// One message of the mock's store.
#[derive(Clone)]
struct Stored {
    m: Message,
}

struct State {
    accounts: Vec<Account>,
    google: Value,
    folders: HashMap<String, Vec<Folder>>,
    store: Vec<Stored>,
    seq: u64,
    trusted: HashSet<String>,
    settings: Value,
    offline: bool,
}

/// The demo. Clone it to keep a handle on its log after giving it to an Api.
#[derive(Clone)]
pub struct Demo {
    state: Arc<Mutex<State>>,
    params: Params,
    events: broadcast::Sender<Event>,
    calls: Arc<Mutex<Vec<(String, Value)>>>,
    pictures: Arc<Mutex<Vec<String>>>,
}

impl std::fmt::Debug for Demo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Demo")
            .field("params", &self.params)
            .finish_non_exhaustive()
    }
}

fn folder(account: &str, id: &str, name: &str, role: &str, depth: i64) -> Folder {
    Folder {
        account: account.into(),
        id: id.into(),
        name: name.into(),
        role: role.into(),
        unread: 0,
        total: -1,
        depth,
    }
}

fn cleaned(raw: &str) -> (String, bool) {
    let c = mail_core::clean::clean(raw, &HashMap::new());
    (c.html, c.remote)
}

fn snippet_of(t: &str) -> String {
    mail_core::text::glance(t, 200)
}

impl Demo {
    pub fn new(params: Params) -> Demo {
        let (events, _) = broadcast::channel(64);
        let mut accounts = vec![
            Account {
                id: G.into(),
                kind: "gmail".into(),
                email: me_g().email,
                name: me_g().name,
                state: "ok".into(),
                message: String::new(),
                can_send: true,
                unread: 0,
            },
            Account {
                id: W.into(),
                kind: "imap".into(),
                email: me_w().email,
                name: me_w().name,
                state: "ok".into(),
                message: String::new(),
                can_send: true,
                unread: 0,
            },
        ];
        let mut google = json!({ "client": true, "signed_in": true, "mail": "full" });
        let mut offline = false;
        match params.scene.as_str() {
            "empty" => {
                accounts.clear();
                google = json!({ "client": false, "signed_in": false, "mail": "none" });
            }
            "one" => accounts.truncate(1),
            "scope" => {
                let a = &mut accounts[0];
                a.state = "scope".into();
                a.can_send = false;
                a.message = "Reconnect Google in ewe Sync to send and organise mail.".into();
                google["mail"] = json!("read");
            }
            "offline" => {
                offline = true;
                for a in &mut accounts {
                    a.state = "offline".into();
                    a.message = "Showing what was here last.".into();
                }
            }
            _ => {}
        }
        if let Some((state, message)) = &params.work_state
            && let Some(a) = accounts.iter_mut().find(|a| a.id == W)
        {
            a.state = state.clone();
            a.message = message.clone();
        }
        let mut folders = HashMap::new();
        folders.insert(
            G.to_string(),
            vec![
                folder(G, "INBOX", "Inbox", "inbox", 0),
                folder(G, "STARRED", "Starred", "starred", 0),
                folder(G, "SENT", "Sent", "sent", 0),
                folder(G, "DRAFT", "Drafts", "drafts", 0),
                folder(G, "ALL", "All mail", "all", 0),
                folder(G, "SPAM", "Spam", "spam", 0),
                folder(G, "TRASH", "Trash", "trash", 0),
                folder(G, "IMPORTANT", "Important", "important", 0),
                folder(G, "Label_12", "Receipts", "", 0),
                folder(G, "Label_14", "Travel", "", 0),
                folder(G, "Label_15", "2026", "", 1),
            ],
        );
        folders.insert(
            W.to_string(),
            vec![
                folder(W, "INBOX", "Inbox", "inbox", 0),
                folder(W, "Sent", "Sent", "sent", 0),
                folder(W, "Drafts", "Drafts", "drafts", 0),
                folder(W, "Archive", "Archive", "archive", 0),
                folder(W, "Junk", "Junk", "spam", 0),
                folder(W, "Trash", "Trash", "trash", 0),
                folder(W, "Clients", "Clients", "", 0),
                folder(W, "Clients/Lomidze", "Lomidze", "", 1),
                folder(W, "Newsletters", "Newsletters", "", 0),
            ],
        );
        let mut st = State {
            accounts,
            google,
            folders,
            store: Vec::new(),
            seq: 100,
            trusted: HashSet::new(),
            settings: json!({
                "remote_images": "ask",
                "mark_read": "open",
                "signatures": { "ana@lomidze.studio": "Ana Beridze\nLomidze Studio · Tbilisi" }
            }),
            offline,
        };
        fill(&mut st);
        recount(&mut st);
        Demo {
            state: Arc::new(Mutex::new(st)),
            params,
            events,
            calls: Arc::new(Mutex::new(Vec::new())),
            pictures: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Every command asked so far, in order: (name, arguments).
    pub fn calls(&self) -> Vec<(String, Value)> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// The names only.
    pub fn names(&self) -> Vec<String> {
        self.calls().into_iter().map(|(n, _)| n).collect()
    }

    /// Forget what was asked (a test's next step).
    pub fn take(&self) -> Vec<(String, Value)> {
        self.calls
            .lock()
            .map(|mut c| std::mem::take(&mut *c))
            .unwrap_or_default()
    }

    /// Every picture URL the app asked the network for.
    pub fn pictures_asked(&self) -> Vec<String> {
        self.pictures.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// Tell the window something changed (as the engine would).
    pub fn emit(&self, e: Event) {
        let _ = self.events.send(e);
    }

    /// A message of the store by its thread and folder (shots, tests).
    pub fn thread_rows(&self, account: &str, folder: &str) -> Vec<Row> {
        let st = self.state.lock().expect("demo state");
        rows_of(&st, account, folder)
    }

    fn answer(&self, cmd: &str, args: &Value) -> Result<Value, String> {
        let mut st = self
            .state
            .lock()
            .map_err(|_| "The demo broke.".to_string())?;
        let s = |k: &str| {
            args.get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let account_of = |st: &State, id: &str| -> Result<Account, String> {
            st.accounts
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .ok_or_else(|| "That account isn’t set up.".to_string())
        };
        match cmd {
            "accounts" | "refresh_accounts" => {
                if let Some(e) = &self.params.accounts_fail {
                    return Err(e.clone());
                }
                Ok(
                    json!({ "accounts": st.accounts, "google": st.google, "sync_app": !self.params.no_sync }),
                )
            }
            "folders" => {
                let a = account_of(&st, &s("account"))?;
                Ok(json!(st.folders.get(&a.id).cloned().unwrap_or_default()))
            }
            "conversations" => {
                let account = args
                    .get("account")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let f = s("folder");
                let mut rows: Vec<Row> = Vec::new();
                if self.params.no_rows {
                    // the scene: nothing here
                } else if let Some(id) = &account {
                    account_of(&st, id)?;
                    let fo =
                        folder_for(&st, id, &f).ok_or_else(|| "No such folder.".to_string())?;
                    if fo.role == "all" {
                        for x in st.folders.get(id).cloned().unwrap_or_default() {
                            if !["SPAM", "TRASH"].contains(&x.id.as_str()) && x.role != "all" {
                                rows.extend(rows_of(&st, id, &x.id));
                            }
                        }
                    } else {
                        rows = rows_of(&st, id, &fo.id);
                    }
                    if fo.role == "starred" && fo.id == "STARRED" {
                        rows = rows_of(&st, id, "INBOX")
                            .into_iter()
                            .filter(|r| r.starred)
                            .collect();
                    }
                    if fo.id == "IMPORTANT" {
                        rows = rows_of(&st, id, "INBOX")
                            .into_iter()
                            .filter(|r| r.unread || r.starred)
                            .collect();
                    }
                } else {
                    let role = if f.is_empty() {
                        "inbox".to_string()
                    } else {
                        f.clone()
                    };
                    for a in st.accounts.clone() {
                        if let Some(fo) = folder_for(&st, &a.id, &role) {
                            rows.extend(rows_of(&st, &a.id, &fo.id));
                        }
                    }
                }
                let q = s("query").trim().to_lowercase();
                if !q.is_empty() {
                    rows.retain(|r| {
                        r.subject.to_lowercase().contains(&q)
                            || r.snippet.to_lowercase().contains(&q)
                            || r.people.iter().any(|p| {
                                format!("{} {}", p.name, p.email)
                                    .to_lowercase()
                                    .contains(&q)
                            })
                    });
                }
                rows.sort_by_key(|r| std::cmp::Reverse(r.date));
                let start: usize = args
                    .get("cursor")
                    .and_then(Value::as_str)
                    .and_then(|c| c.parse().ok())
                    .unwrap_or(0);
                let page: Vec<Row> = rows.iter().skip(start).take(50).cloned().collect();
                let cursor = (start + 50 < rows.len()).then(|| (start + 50).to_string());
                Ok(json!({
                    "rows": page,
                    "cursor": cursor,
                    "source": if st.offline { "cache" } else { "live" },
                    "offline": st.offline,
                }))
            }
            "thread" => {
                let id = s("account");
                account_of(&st, &id)?;
                let (f, t) = (s("folder"), s("thread"));
                if st.offline && t == "t-wool" {
                    return Err("Offline — this message isn’t in the cache yet.".into());
                }
                let mut list: Vec<Message> = st
                    .store
                    .iter()
                    .filter(|x| x.m.account == id && x.m.folder == f && x.m.thread == t)
                    .map(|x| with_trust(&st, &x.m))
                    .collect();
                list.sort_by_key(|m| m.date);
                Ok(json!({ "messages": list }))
            }
            "message" => {
                let id = s("account");
                account_of(&st, &id)?;
                let (f, mid) = (s("folder"), s("id"));
                st.store
                    .iter()
                    .find(|x| x.m.account == id && x.m.folder == f && x.m.id == mid)
                    .map(|x| json!(with_trust(&st, &x.m)))
                    .ok_or_else(|| "That message is gone.".to_string())
            }
            "mark" => {
                let id = s("account");
                account_of(&st, &id)?;
                let f = s("folder");
                let ids = strings(args, "ids");
                let what = s("what");
                for x in st.store.iter_mut() {
                    if x.m.account != id || x.m.folder != f || !ids.contains(&x.m.id) {
                        continue;
                    }
                    match what.as_str() {
                        "read" => x.m.unread = false,
                        "unread" => x.m.unread = true,
                        "star" => x.m.starred = true,
                        "unstar" => x.m.starred = false,
                        _ => {}
                    }
                }
                recount(&mut st);
                self.changed(&id, &f);
                Ok(json!({ "ok": true }))
            }
            "move_to" => {
                let id = s("account");
                let a = account_of(&st, &id)?;
                if a.state == "scope" {
                    return Err(
                        "Google is read-only for this account. Reconnect it in ewe Sync.".into(),
                    );
                }
                if st.offline {
                    return Err("Offline — try again when the server is back.".into());
                }
                let (f, to) = (s("folder"), s("to"));
                let target = folder_for(&st, &id, &to)
                    .or_else(|| {
                        // Gmail has no Archive: archiving drops the INBOX label
                        (to == "archive" && a.kind == "gmail")
                            .then(|| folder_for(&st, &id, "all"))
                            .flatten()
                    })
                    .ok_or_else(|| "No such folder.".to_string())?;
                let ids = strings(args, "ids");
                let mut moved = Vec::new();
                for x in st.store.iter_mut() {
                    if x.m.account == id && x.m.folder == f && ids.contains(&x.m.id) {
                        x.m.folder = target.id.clone();
                        if target.id != f {
                            moved.push(x.m.id.clone());
                        }
                    }
                }
                recount(&mut st);
                self.changed(&id, &f);
                self.changed(&id, &target.id);
                let undo =
                    (!moved.is_empty()).then(|| json!({ "folder": target.id, "ids": moved }));
                Ok(json!({ "ok": true, "undo": undo }))
            }
            "attachment_open" | "attachment_write" => {
                let m = st
                    .store
                    .iter()
                    .find(|x| {
                        x.m.account == s("account")
                            && x.m.folder == s("folder")
                            && x.m.id == s("id")
                    })
                    .map(|x| x.m.clone())
                    .ok_or_else(|| "That message is gone.".to_string())?;
                let i = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .unwrap_or(u64::MAX) as usize;
                let a = m
                    .attachments
                    .get(i)
                    .ok_or_else(|| "No such attachment.".to_string())?;
                let lower = a.name.to_lowercase();
                if cmd == "attachment_open"
                    && [".sh", ".desktop", ".exe", ".appimage", ".py", ".jar"]
                        .iter()
                        .any(|x| lower.ends_with(x))
                {
                    return Err("This kind of file can run. Save it instead.".into());
                }
                // the demo writes nothing and opens nothing
                Ok(json!({ "ok": true, "path": args.get("path").cloned().unwrap_or(Value::Null) }))
            }
            "suggest" => {
                let q = s("prefix").trim().to_lowercase();
                let people = [
                    nino(),
                    dato(),
                    giorgi(),
                    salome(),
                    mariam(),
                    luka(),
                    wool(),
                    shop(),
                ];
                let out: Vec<Person> = people
                    .into_iter()
                    .filter(|p| {
                        q.is_empty()
                            || p.name.to_lowercase().contains(&q)
                            || p.email.to_lowercase().contains(&q)
                    })
                    .take(8)
                    .collect();
                Ok(json!(out))
            }
            "trust_sender" => {
                st.trusted.insert(s("email").to_lowercase());
                Ok(json!({ "ok": true }))
            }
            "settings" => Ok(st.settings.clone()),
            "set_setting" => {
                let key = s("key");
                let value = args.get("value").cloned().unwrap_or(Value::Null);
                if key == "remote_images" || key == "mark_read" {
                    st.settings[key.as_str()] = value;
                } else if let Some(email) = key.strip_prefix("signatures.") {
                    let sig = value.as_str().unwrap_or("").to_string();
                    if let Some(map) = st.settings["signatures"].as_object_mut() {
                        if sig.is_empty() {
                            map.remove(email);
                        } else {
                            map.insert(email.to_string(), json!(sig));
                        }
                    }
                } else {
                    return Err(format!("Unknown setting {key}."));
                }
                Ok(json!({ "ok": true }))
            }
            "open_link" => {
                if mail_core::text::web_link_ok(&s("url")) {
                    Ok(json!({ "ok": true }))
                } else {
                    Err("Only web links open.".into())
                }
            }
            "open_sync" => Ok(json!({ "ok": true })),
            // writing (devmock.js' `send`, `attach_pick`, `attach_dropped`)
            "send" => {
                let d = args.get("draft").cloned().unwrap_or(Value::Null);
                let ds = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                let people = |k: &str| -> Vec<Person> {
                    serde_json::from_value(d.get(k).cloned().unwrap_or(Value::Null))
                        .unwrap_or_default()
                };
                let a = account_of(&st, &ds("account"))?;
                if !a.can_send {
                    return Err(format!("{} can’t send right now.", a.email));
                }
                if ds("text")
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w.eq_ignore_ascii_case("fail"))
                {
                    return Err("The server refused the message: too many recipients.".into());
                }
                let sent =
                    folder_for(&st, &a.id, "sent").ok_or_else(|| "No Sent folder.".to_string())?;
                let me = person(&a.name, &a.email);
                let mut thread = format!("s-{}", st.seq);
                let mut inbox = None;
                if let Some(r) = d.get("reply").filter(|r| !r.is_null()) {
                    let rs = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                    let orig = st
                        .store
                        .iter()
                        .find(|x| {
                            x.m.account == rs("account")
                                && x.m.folder == rs("folder")
                                && x.m.id == rs("id")
                        })
                        .map(|x| x.m.clone());
                    if let Some(o) = orig
                        && !d.get("forward").and_then(Value::as_bool).unwrap_or(false)
                    {
                        thread = o.thread.clone();
                        inbox = Some(o.folder.clone());
                    }
                }
                let (cc, bcc) = (people("cc"), people("bcc"));
                let m = msg(
                    &mut st,
                    &a.id,
                    &sent.id,
                    &thread,
                    me,
                    people("to"),
                    0,
                    &ds("subject"),
                    &ds("text"),
                    |m| {
                        m.cc = cc;
                        m.bcc = bcc;
                    },
                );
                st.store.push(Stored { m: m.clone() });
                // Gmail shows the reply in the conversation itself
                if let Some(f) = inbox.clone().filter(|_| a.kind == "gmail") {
                    st.seq += 1;
                    let mut copy = m;
                    copy.id = st.seq.to_string();
                    copy.folder = f;
                    st.store.push(Stored { m: copy });
                }
                recount(&mut st);
                self.changed(&a.id, &sent.id);
                if let Some(f) = inbox {
                    self.changed(&a.id, &f);
                }
                Ok(json!({ "ok": true }))
            }
            "attach_offer" | "attach_dropped" => {
                let files: Vec<Value> = strings(args, "paths")
                    .into_iter()
                    .map(|p| {
                        let name = p.rsplit('/').next().unwrap_or("").to_string();
                        let size = match name.as_str() {
                            "sketch-v3.pdf" => 1_240_000,
                            "garden.jpg" => 2_410_000,
                            _ => 512_000,
                        };
                        st.seq += 1;
                        json!({ "token": format!("tok-{}", st.seq), "name": name, "size": size })
                    })
                    .collect();
                Ok(Value::Array(files))
            }
            _ => Err(format!("demo: no such command {cmd}")),
        }
    }

    fn changed(&self, account: &str, folder: &str) {
        self.emit(Event::Folders {
            account: account.into(),
        });
        self.emit(Event::Changed {
            account: account.into(),
            folder: folder.into(),
        });
    }

    /// `--demo`: mail arrives while the window is open, as devmock.js' 12 s.
    pub fn arrive_later(&self) {
        if !self.params.live || self.params.scene == "offline" {
            return;
        }
        let me = self.clone();
        mail_core::rt::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(12)).await;
            if let Ok(mut st) = me.state.lock() {
                if st.accounts.is_empty() {
                    return;
                }
                let m = msg(
                    &mut st,
                    G,
                    "INBOX",
                    "t-late",
                    dato(),
                    vec![me_g()],
                    0,
                    "Boat is confirmed",
                    "Nine at the pier. Bring a jumper, it was cold last week.\n\nDato",
                    |m| m.unread = true,
                );
                st.store.push(Stored { m });
                recount(&mut st);
            }
            me.changed(G, "INBOX");
            me.emit(Event::New {
                account: G.into(),
                count: 1,
            });
        });
    }
}

fn strings(args: &Value, k: &str) -> Vec<String> {
    args.get(k)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn folder_for(st: &State, account: &str, id_or_role: &str) -> Option<Folder> {
    let list = st.folders.get(account)?;
    list.iter()
        .find(|f| f.id == id_or_role)
        .or_else(|| {
            list.iter()
                .find(|f| !id_or_role.is_empty() && f.role == id_or_role)
        })
        .cloned()
}

fn with_trust(st: &State, m: &Message) -> Message {
    let mut m = m.clone();
    m.trusted = st.trusted.contains(&m.from.email.to_lowercase());
    m
}

/// The folder's messages grouped by thread (devmock.js `rowsOf`).
fn rows_of(st: &State, account: &str, folder: &str) -> Vec<Row> {
    let mut order: Vec<String> = Vec::new();
    let mut by: HashMap<String, Vec<&Message>> = HashMap::new();
    for x in &st.store {
        if x.m.account != account || x.m.folder != folder {
            continue;
        }
        if !by.contains_key(&x.m.thread) {
            order.push(x.m.thread.clone());
        }
        by.entry(x.m.thread.clone()).or_default().push(&x.m);
    }
    let me = st
        .accounts
        .iter()
        .find(|a| a.id == account)
        .map(|a| a.email.clone())
        .unwrap_or_default();
    let mut out = Vec::new();
    for thread in order {
        let mut list = by.remove(&thread).unwrap_or_default();
        list.sort_by_key(|m| m.date);
        let newest = list[list.len() - 1];
        let mut people: Vec<Person> = Vec::new();
        for m in list.iter().rev() {
            if !people
                .iter()
                .any(|p| mail_core::text::same_email(&p.email, &m.from.email))
            {
                people.push(m.from.clone());
            }
        }
        if let Some(i) = people
            .iter()
            .position(|p| mail_core::text::same_email(&p.email, &me))
        {
            let mine = people.remove(i);
            people.push(mine);
        }
        out.push(Row {
            key: format!("{account}|{folder}|{thread}"),
            account: account.into(),
            folder: folder.into(),
            thread: thread.clone(),
            subject: list[0].subject.clone(),
            snippet: snippet_of(&newest.text),
            people,
            count: list.len() as i64,
            date: newest.date,
            unread: list.iter().any(|m| m.unread),
            starred: list.iter().any(|m| m.starred),
            attachments: list.iter().any(|m| m.attachments.iter().any(|a| !a.inline)),
            ids: list.iter().map(|m| m.id.clone()).collect(),
        });
    }
    out
}

fn recount(st: &mut State) {
    let ids: Vec<String> = st.accounts.iter().map(|a| a.id.clone()).collect();
    for id in ids {
        let mut inbox_unread = 0;
        let store = &st.store;
        if let Some(list) = st.folders.get_mut(&id) {
            for f in list.iter_mut() {
                let here: Vec<&Stored> = store
                    .iter()
                    .filter(|x| x.m.account == id && x.m.folder == f.id)
                    .collect();
                f.unread = here.iter().filter(|x| x.m.unread).count() as i64;
                f.total = if f.role == "all" {
                    store
                        .iter()
                        .filter(|x| {
                            x.m.account == id && !["SPAM", "TRASH"].contains(&x.m.folder.as_str())
                        })
                        .count() as i64
                } else {
                    here.len() as i64
                };
                if f.role == "inbox" {
                    inbox_unread = f.unread;
                }
            }
        }
        if let Some(a) = st.accounts.iter_mut().find(|a| a.id == id) {
            a.unread = inbox_unread;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn msg(
    st: &mut State,
    account: &str,
    folder: &str,
    thread: &str,
    from: Person,
    to: Vec<Person>,
    minutes_ago: i64,
    subject: &str,
    text: &str,
    extra: impl FnOnce(&mut Message),
) -> Message {
    st.seq += 1;
    let seq = st.seq;
    let mut m = Message {
        account: account.into(),
        folder: folder.into(),
        id: seq.to_string(),
        thread: thread.into(),
        message_id: format!("<{seq}.{thread}@mock.example>"),
        in_reply_to: String::new(),
        references: vec![],
        from,
        to,
        cc: vec![],
        bcc: vec![],
        reply_to: vec![],
        subject: subject.into(),
        date: NOW - minutes_ago * MIN,
        unread: false,
        starred: false,
        text: text.into(),
        html: None,
        remote: false,
        trusted: false,
        attachments: vec![],
        unsubscribe: String::new(),
    };
    extra(&mut m);
    m
}

fn file(index: usize, name: &str, mime: &str, size: usize) -> AttachmentInfo {
    AttachmentInfo {
        index,
        name: name.into(),
        mime: mime.into(),
        size,
        inline: false,
    }
}

fn html(m: &mut Message, raw: &str) {
    let (h, remote) = cleaned(raw);
    m.html = Some(h);
    m.remote = remote;
}

const NEWSLETTER: &str = include_str!("../demo/newsletter.html");
const RECEIPT: &str = include_str!("../demo/receipt.html");
const FLIGHT: &str = include_str!("../demo/flight.html");
const ALERT: &str = include_str!("../demo/alert.html");
/// A heavy newsletter (the HTML spike's 02-marketing sample: nested 600px
/// tables, bgcolor, a web font and an @import, a preheader, @media, eight web
/// pictures and a tracking pixel) — for measuring, not in the reference set.
const MARKETING: &str = include_str!("../demo/marketing.html");

/// The store, in devmock.js' order (the ids follow it).
fn fill(st: &mut State) {
    let mut all = Vec::new();
    macro_rules! push {
        ($($e:expr),* $(,)?) => {{ $( let m = $e; all.push(m); )* }};
    }
    // Gmail inbox
    push!(
        msg(
            st,
            G,
            "INBOX",
            "t-dinner",
            nino(),
            vec![me_g()],
            2 * DAY_MIN + 40,
            "Dinner on Friday",
            "Are we still on for Friday? I booked Café Litera for eight, the table by the window.\n\nNino",
            |_| {}
        ),
        msg(
            st,
            G,
            "INBOX",
            "t-dinner",
            me_g(),
            vec![nino()],
            2 * DAY_MIN,
            "Re: Dinner on Friday",
            "Yes! Eight is perfect. Shall I bring the wine or are we doing theirs?\n\nAna",
            |m| m.in_reply_to = "<101.t-dinner@mock.example>".into()
        ),
        msg(
            st,
            G,
            "INBOX",
            "t-dinner",
            nino(),
            vec![me_g()],
            14,
            "Re: Dinner on Friday",
            "Theirs — they have the Saperavi from Khashmi you liked. Dato is coming too, and maybe Mariam if she is back from Batumi.\n\nSee you Friday!\nNino",
            |m| {
                m.unread = true;
                m.cc = vec![dato()];
            }
        ),
        msg(
            st,
            G,
            "INBOX",
            "t-wool",
            wool(),
            vec![me_g()],
            3 * 60 + 12,
            "The Wool Weekly — issue 42",
            "THE WOOL WEEKLY\nIssue 42 — the shearing season\n\nGood morning. This week: why Tushetian wool felts so well, a visit to a mill above Omalo, and the pattern everyone asked for after issue 40.\n\nRead the issue: https://woolweekly.example/issue/42\n\nUnsubscribe: https://woolweekly.example/unsubscribe?u=ana",
            |m| {
                html(m, NEWSLETTER);
                m.unread = true;
                m.unsubscribe = "https://woolweekly.example/unsubscribe?u=ana".into();
            }
        ),
        msg(
            st,
            G,
            "INBOX",
            "t-order",
            shop(),
            vec![me_g()],
            7 * 60,
            "Your order has shipped",
            "Your order has shipped\nOrder 48213 · Tracking GE2026112700431\n\nChikhirtma kit, 2 servings 24.00 ₾\nSvan salt, 200 g 6.50 ₾\nDelivery 5.00 ₾\nTotal 35.50 ₾\n\nTrack the parcel: https://shop.example/track/GE2026112700431",
            |m| {
                html(m, RECEIPT);
                m.attachments = vec![file(0, "invoice-48213.pdf", "application/pdf", 84213)];
            }
        ),
        msg(
            st,
            G,
            "INBOX",
            "t-lake",
            dato(),
            vec![me_g(), nino()],
            DAY_MIN + 3 * 60,
            "Photos from the lake",
            "Here are the ones from Saturday. The light at seven was unreal.\n\nThe full set is on the drive, these are just my favourites.\n\nDato",
            |m| {
                m.starred = true;
                m.attachments = vec![
                    file(0, "IMG_2041.jpg", "image/jpeg", 3_412_000),
                    file(1, "IMG_2044.jpg", "image/jpeg", 2_988_000),
                    file(2, "IMG_2052.jpg", "image/jpeg", 4_120_000),
                ];
            }
        ),
        msg(
            st,
            G,
            "INBOX",
            "t-flight",
            air(),
            vec![me_g()],
            2 * DAY_MIN + 5 * 60,
            "Booking confirmed — TBS → KUT, 5 December",
            "Booking confirmed — TBS → KUT\nBooking reference A7K2QX\n\nTBS Tbilisi · Fri 5 Dec · 08:10 → KUT Kutaisi · Fri 5 Dec · 09:05\nPassenger: Ana Beridze · Seat 12A\n\nCheck-in opens 24 hours before departure. Your e-ticket is attached.",
            |m| {
                html(m, FLIGHT);
                m.attachments = vec![file(0, "e-ticket-A7K2QX.pdf", "application/pdf", 212_400)];
            }
        ),
        msg(
            st,
            G,
            "INBOX",
            "t-alert",
            google(),
            vec![me_g()],
            3 * DAY_MIN + 60,
            "Security alert",
            "A new sign-in on Linux\n\nana.beridze@gmail.com — we noticed a new sign-in to your Google Account on a Linux device. If this was you, you don’t need to do anything.\n\nCheck activity: https://myaccount.google.com/notifications",
            |m| {
                html(m, ALERT);
                m.unsubscribe = "mailto:no-reply@accounts.google.com?subject=unsubscribe".into();
            }
        ),
        msg(
            st,
            G,
            "INBOX",
            "t-gh",
            github(),
            vec![me_g()],
            4 * DAY_MIN + 2 * 60,
            "[prj786/ewe-os] Release 2026.11 published",
            "Release 2026.11 — \"Tusheti\"\n\n- Installer: a Georgian keyboard layout out of the box\n- Quick settings: Insomnia keeps the screen awake\n- 41 fixes\n\nhttps://github.com/prj786/ewe-os/releases/tag/2026.11\n\n— \nYou are receiving this because you are watching this repository.",
            |m| m.unsubscribe = "https://github.com/notifications/unsubscribe/abc".into()
        ),
        msg(
            st,
            G,
            "INBOX",
            "t-mariam",
            mariam(),
            vec![me_g()],
            5 * DAY_MIN + 7 * 60,
            "ბათუმიდან",
            "გამარჯობა ანა!\n\nბათუმში ჯერ კიდევ თბილა, ზღვა კი ცივი. პარასკევს ვბრუნდები — ვახშამზე მოვალ თუ ნინო დამპატიჟებს :)\n\nმარიამ",
            |m| m.starred = true
        ),
        msg(
            st,
            G,
            "INBOX",
            "t-long",
            luka(),
            vec![me_g()],
            6 * DAY_MIN + 9 * 60,
            "Re: The garden plan",
            "Hi Ana,\n\nA few thoughts on the plan, inline below.\n\n> We could put the herbs along the south wall.\n\nYes — thyme and rosemary will love it there. Keep the mint in a pot or it takes over.\n\n> And the fig in the corner by the gate?\n\nToo much shade in the afternoon. The corner by the shed gets sun until six; I'd put it there.\n\n> Compost behind the garage?\n\nFine, as long as it is not against the wooden fence.\n\nI can come by on Sunday with the spade if that helps.\n\nLuka",
            |_| {}
        ),
    );
    // Gmail: Sent, other labels
    push!(
        msg(
            st,
            G,
            "SENT",
            "t-dinner",
            me_g(),
            vec![nino()],
            2 * DAY_MIN,
            "Re: Dinner on Friday",
            "Yes! Eight is perfect. Shall I bring the wine or are we doing theirs?\n\nAna",
            |_| {}
        ),
        msg(
            st,
            G,
            "SENT",
            "t-sent-2",
            me_g(),
            vec![dato()],
            3 * DAY_MIN,
            "Lake photos",
            "Send me the ones from seven when you get a minute?\n\nAna",
            |_| {}
        ),
        msg(
            st,
            G,
            "Label_12",
            "t-order",
            shop(),
            vec![me_g()],
            7 * 60,
            "Your order has shipped",
            "Your order has shipped (see Inbox)",
            |m| html(m, RECEIPT)
        ),
        msg(
            st,
            G,
            "Label_14",
            "t-flight",
            air(),
            vec![me_g()],
            2 * DAY_MIN + 5 * 60,
            "Booking confirmed — TBS → KUT, 5 December",
            "Booking confirmed (see Inbox)",
            |m| html(m, FLIGHT)
        ),
    );
    // the work account
    push!(
        msg(
            st,
            W,
            "INBOX",
            "w-invoice",
            giorgi(),
            vec![me_w()],
            55,
            "Invoice 0412 — October",
            "Ana,\n\nAttached is the invoice for October. The hours for the Vake project are on page two; let me know if anything is unclear.\n\nGiorgi",
            |m| {
                m.unread = true;
                m.attachments = vec![file(
                    0,
                    "Lomidze-Studio-0412.pdf",
                    "application/pdf",
                    148_900,
                )];
            }
        ),
        msg(
            st,
            W,
            "INBOX",
            "w-drawings",
            giorgi(),
            vec![me_w(), salome()],
            3 * DAY_MIN + 6 * 60,
            "Second version of the drawings",
            "Both,\n\nSecond version attached. Ana — the stair is now 90 cm wide as you asked. Salome — the north elevation needs your eye.\n\nG",
            |m| {
                m.cc = vec![luka()];
                m.attachments = vec![file(0, "vake-v2.pdf", "application/pdf", 5_210_000)];
            }
        ),
        msg(
            st,
            W,
            "INBOX",
            "w-drawings",
            salome(),
            vec![giorgi(), me_w()],
            3 * DAY_MIN + 4 * 60,
            "Re: Second version of the drawings",
            "The north elevation works. One thing: the window on the first floor is 10 cm off the grid.\n\nS",
            |_| {}
        ),
        msg(
            st,
            W,
            "INBOX",
            "w-drawings",
            me_w(),
            vec![giorgi(), salome()],
            3 * DAY_MIN + 3 * 60,
            "Re: Second version of the drawings",
            "Agreed on the window. Otherwise go ahead with v2.\n\nAna",
            |_| {}
        ),
        msg(
            st,
            W,
            "INBOX",
            "w-drawings",
            giorgi(),
            vec![me_w(), salome()],
            2 * DAY_MIN + 8 * 60,
            "Re: Second version of the drawings",
            "Fixed the window. v2 is final — sending to the client this afternoon.\n\nG",
            |_| {}
        ),
        msg(
            st,
            W,
            "INBOX",
            "w-wifi",
            salome(),
            vec![me_w(), giorgi(), luka()],
            DAY_MIN + 30,
            "Studio Wi‑Fi password changes on Monday",
            "The router is being replaced on Monday morning. The new password will be on the whiteboard; the network name stays “Lomidze Studio”.\n\nSalome",
            |_| {}
        ),
        msg(
            st,
            W,
            "INBOX",
            "w-lunch",
            salome(),
            vec![me_w()],
            8 * 60,
            "Lunch?",
            "Khinkali at 1? The place on Kostava.",
            |_| {}
        ),
        msg(
            st,
            W,
            "Sent",
            "w-drawings",
            me_w(),
            vec![giorgi(), salome()],
            3 * DAY_MIN + 3 * 60,
            "Re: Second version of the drawings",
            "Agreed on the window. Otherwise go ahead with v2.\n\nAna",
            |_| {}
        ),
        msg(
            st,
            W,
            "Newsletters",
            "w-fm",
            person("Fastmail", "hello@fastmail.example"),
            vec![me_w()],
            9 * DAY_MIN,
            "Three keyboard shortcuts you’ll use every day",
            "Three keyboard shortcuts…\n\nj and k move, e archives, and / searches. That’s it.",
            |m| m.unsubscribe = "https://fastmail.example/u/1".into()
        ),
    );
    // filler, so the list has a second page
    let fillers: [(Person, &str, &str); 8] = [
        (
            github(),
            "[prj786/ewe] CI failed on main",
            "Run #4821 failed: tests/ewe-conf-test.sh — 1 failing.",
        ),
        (
            wool(),
            "The Wool Weekly — issue",
            "This week: the mohair question, and a pattern for a hat with ears.",
        ),
        (
            shop(),
            "Your order was delivered",
            "Order left at the door, as asked. Enjoy!",
        ),
        (
            dato(),
            "Boat on Saturday?",
            "Weather says sun. I have the boat from nine.",
        ),
        (
            nino(),
            "That book",
            "Found it. It was behind the radiator the whole time.",
        ),
        (luka(), "Spade", "Left it by your gate."),
        (
            google(),
            "Your storage is 80% full",
            "You are using 12 GB of 15 GB.",
        ),
        (mariam(), "ფოტოები", "გამოგიგზავნე ფოტოები ბათუმიდან."),
    ];
    for i in 0..52i64 {
        let (from, subject, text) = &fillers[(i as usize) % fillers.len()];
        let n = 7 + i;
        let subject = if subject.contains("issue") {
            format!("{subject} {}", 41 - i.div_euclid(8))
        } else {
            subject.to_string()
        };
        let thread = format!("t-fill-{i}");
        push!(msg(
            st,
            G,
            "INBOX",
            &thread,
            from.clone(),
            vec![me_g()],
            n * DAY_MIN + (i * 37) % (12 * 60),
            &subject,
            text,
            |_| {}
        ));
    }
    // last, so the ids above stay devmock.js' (the measuring scenes' mail)
    all.push(msg(
        st,
        W,
        "Newsletters",
        "w-heavy",
        person("Knit & Co.", "news@shop.example"),
        vec![me_w()],
        10 * DAY_MIN,
        "Winter knits are in — 30% off this week",
        "Winter knits are in. 30% off this week only.\n\nShop the sale: https://shop.example/sale",
        |m| {
            html(m, MARKETING);
            m.unsubscribe = "https://shop.example/unsubscribe?u=1".into();
        },
    ));
    st.store = all.into_iter().map(|m| Stored { m }).collect();
}

/// The heavy newsletter's pictures (the spike's fixtures).
fn shop_picture(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "hero.jpg" => include_bytes!("../demo/remote/cdn.shop.example/hero.jpg"),
        "logo.png" => include_bytes!("../demo/remote/cdn.shop.example/logo.png"),
        "p1.jpg" => include_bytes!("../demo/remote/cdn.shop.example/p1.jpg"),
        "p2.jpg" => include_bytes!("../demo/remote/cdn.shop.example/p2.jpg"),
        "p3.jpg" => include_bytes!("../demo/remote/cdn.shop.example/p3.jpg"),
        "s-fb.png" => include_bytes!("../demo/remote/cdn.shop.example/s-fb.png"),
        "s-ig.png" => include_bytes!("../demo/remote/cdn.shop.example/s-ig.png"),
        "s-x.png" => include_bytes!("../demo/remote/cdn.shop.example/s-x.png"),
        _ => return None,
    })
}

impl Backend for Demo {
    fn invoke(&self, cmd: &str, args: Value) -> Answer {
        if let Ok(mut c) = self.calls.lock() {
            c.push((cmd.to_string(), args.clone()));
        }
        if self.params.slow.as_deref() == Some(cmd) {
            // the loading scenes: this command never answers
            return Box::pin(std::future::pending());
        }
        let out = self.answer(cmd, &args);
        Box::pin(async move { out })
    }

    fn events(&self) -> Option<broadcast::Receiver<Event>> {
        Some(self.events.subscribe())
    }

    /// The newsletter's two pictures from `app/demo/remote/`; anything else
    /// (the airline's logo) "fails" as a picture from a dead server would.
    fn pictures(&self, urls: Vec<String>) -> PicturesAnswer {
        if let Ok(mut p) = self.pictures.lock() {
            p.extend(urls.iter().cloned());
        }
        const BANNER: &[u8] =
            include_bytes!("../demo/remote/img.woolweekly.example/issue-42/banner.png");
        const MILL: &[u8] =
            include_bytes!("../demo/remote/img.woolweekly.example/issue-42/mill.jpg");
        let mut got = HashMap::new();
        for u in urls {
            let bytes: Option<&[u8]> = match u.as_str() {
                "https://img.woolweekly.example/issue-42/banner.png" => Some(BANNER),
                "https://img.woolweekly.example/issue-42/mill.jpg" => Some(MILL),
                u if u.starts_with("https://cdn.shop.example/") => {
                    shop_picture(&u["https://cdn.shop.example/".len()..])
                }
                _ => None,
            };
            if let Some(b) = bytes {
                got.insert(u, Arc::new(b.to_vec()));
            }
        }
        Box::pin(async move { Pictures(got) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_core::api::Api;

    #[tokio::test]
    async fn the_mock_answers_as_devmock_js() {
        let demo = Demo::new(Params::default());
        let api = Api::new(demo.clone());
        let a = api.accounts().await.unwrap();
        assert_eq!(a.accounts.len(), 2);
        assert_eq!(
            a.accounts[0].unread, 2,
            "dinner + wool are unread in Gmail's inbox"
        );
        let p = api.conversations(None, "inbox", "", None).await.unwrap();
        assert_eq!(p.rows.len(), 50);
        assert_eq!(
            p.rows[0].thread, "t-dinner",
            "the newest: Nino's reply 14 min ago"
        );
        assert_eq!(p.rows[1].thread, "w-invoice");
        assert!(p.cursor.is_some());
        let t = api.thread(G, "INBOX", "t-dinner").await.unwrap();
        assert_eq!(t.len(), 3);
        let wool = api.thread(G, "INBOX", "t-wool").await.unwrap();
        assert!(wool[0].remote, "the cleaner still sees the web pictures");
        assert!(
            wool[0]
                .html
                .as_deref()
                .is_some_and(|h| !h.contains("<script"))
        );
        let q = api
            .conversations(None, "inbox", "dinner", None)
            .await
            .unwrap();
        assert_eq!(q.rows.len(), 1);
        assert_eq!(demo.names()[0], "accounts");
    }

    #[tokio::test]
    async fn moves_say_where_to_undo_and_gmail_archives_to_all_mail() {
        let demo = Demo::new(Params::default());
        let api = Api::new(demo.clone());
        let undo = api
            .move_to(G, "INBOX", &["103".into()], "archive")
            .await
            .unwrap();
        assert_eq!(undo.unwrap().folder, "ALL");
        let scope = Api::new(Demo::new(Params::parse("scene=scope")));
        assert!(
            scope
                .move_to(G, "INBOX", &["103".into()], "trash")
                .await
                .is_err()
        );
    }
}
