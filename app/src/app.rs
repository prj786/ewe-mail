//! ewe Mail, the App: what the Svelte page kept in `state.svelte.js` and did
//! in its functions, as one state and one `update` (docs/MAIL-LIBEWE.md).
//!
//! - Every back-end call is a [`mail_core::api::Api`] command run on the
//!   engine's runtime ([`mail_core::rt`]); the answer comes back as a
//!   message carrying the sequence number it was asked with, so only the
//!   newest answer of a repeated question lands (`accountsSeq`, `rowsSeq`,
//!   `openSeq`, as the page had).
//! - The engine's events (`accounts`, `folders`, `changed`, `new`) arrive as
//!   [`Message::Event`] from [`crate::events`].
//! - The HTML bodies are [`crate::body`]'s; compose, settings and find in a
//!   message are phase 2 ([`crate::compose`], [`crate::settings`],
//!   [`crate::find`]).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use ewe::app::{App, Args, Core, Settings, Window};
use ewe::iced::{Point, Size, Subscription, Task};
use ewe::widget::{ToastEvent, Toasts, toast};
use mail_core::api::{Accounts, Api, Google, Page, Undo};
use mail_core::launch::Launch as Ask;
use mail_core::pictures::Pictures;
use mail_core::sync::Event;
use mail_core::types::{Account, Folder, Message as Mail, Row};

use crate::body::{self, Body, Want, engine::Piece, prepare::Paper};
use crate::demo::{Demo, Params};
use crate::launch::Launch;
use crate::when::Clock;
use crate::{compose, events, find, layout, shot};

pub use crate::keys::Key;

/// How long a sent message waits for Undo; the page's `UNDO_SEND_MS` (phase 2).
pub const UNDO_SEND: Duration = Duration::from_secs(5);
/// The account list is read again on focus when older than this.
const FOCUS_REFRESH: Duration = Duration::from_secs(30);
/// The search waits for the typing to stop (the page's 250 ms).
const QUERY_PAUSE: Duration = Duration::from_millis(250); // ewe-lint: allow(raw-duration) — a debounce, not a motion
/// A `changed` event reloads the list after this (the page's `rowsSoon`).
const ROWS_SOON: Duration = Duration::from_millis(300); // ewe-lint: allow(raw-duration) — a debounce, not a motion
/// A resize repaints the bodies once it has settled.
const RESIZE_PAUSE: Duration = Duration::from_millis(150); // ewe-lint: allow(raw-duration) — a debounce, not a motion

/// The roles shown first, in order (types.rs ROLE_ORDER), and their glyphs.
pub fn role_icon(role: &str) -> &'static str {
    match role {
        "inbox" => "inbox",
        "starred" => "star",
        "sent" => "send",
        "drafts" => "file-text",
        "archive" => "archive",
        "all" => "mails",
        "spam" => "shield-ban",
        "trash" => "trash-2",
        "important" => "flag",
        _ => "folder",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Boot {
    Starting,
    Ready,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Mail,
    Settings,
}

/// What the list shows: every account's folder of a role (`account` None,
/// `folder` a role) or one account's folder (an id or a role).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sel {
    pub account: Option<String>,
    pub folder: String,
}

impl Default for Sel {
    fn default() -> Self {
        Sel {
            account: None,
            folder: "inbox".into(),
        }
    }
}

/// The open conversation.
#[derive(Clone)]
pub struct Open {
    pub key: String,
    pub account: String,
    pub folder: String,
    pub thread: String,
    pub messages: Vec<Mail>,
    pub loading: bool,
    pub error: String,
}

impl std::fmt::Debug for Open {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Open")
            .field("folder", &self.folder)
            .field("messages", &self.messages.len())
            .field("loading", &self.loading)
            .field("error", &!self.error.is_empty())
            .finish_non_exhaustive()
    }
}

/// Which menu is open (the thread's More, or one message's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuOpen {
    Thread,
    Message(String),
}

/// A row's or a message's flag change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Read,
    Unread,
    Star,
    Unstar,
}

impl Mark {
    pub fn word(self) -> &'static str {
        match self {
            Mark::Read => "read",
            Mark::Unread => "unread",
            Mark::Star => "star",
            Mark::Unstar => "unstar",
        }
    }
}

/// A text that came from the mail or the person (a link, a search, a file
/// name): carried as it is, shown in `{:?}` as its length only.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Quiet(pub String);

/// A link that says one host and goes to another (the question's words and
/// where it would open).
#[derive(Clone, PartialEq)]
pub struct LinkAsk {
    pub href: String,
    /// The host the link's text names.
    pub said: String,
    /// The host it opens.
    pub goes: String,
}

impl std::fmt::Debug for LinkAsk {
    // the mail's addresses: lengths only
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LinkAsk({})", self.href.chars().count())
    }
}

impl std::fmt::Debug for Quiet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Quiet({})", self.0.chars().count())
    }
}

impl From<&str> for Quiet {
    fn from(s: &str) -> Quiet {
        Quiet(s.to_string())
    }
}

impl From<String> for Quiet {
    fn from(s: String) -> Quiet {
        Quiet(s)
    }
}

/// What a body asks of the window.
#[derive(Debug, Clone)]
pub enum BodyMsg {
    Piece(u64, Piece),
    Pictures(Pictures),
    Moved(Point),
    Left,
    Press,
    /// A selection step on its paper (find slice).
    Select(body::text::SelectOp),
    /// The part of its document in view, CSS px (top, bottom).
    Visible(f32, f32),
    /// The painter's answer to a selection step or a find: (the paint's
    /// generation, the selection's or the find's sequence, the answer).
    Answer(u64, u64, body::worker::Answer),
}

#[derive(Debug, Clone)]
pub enum Message {
    /// The engine is open (the real back end).
    Started(Api),
    Accounts(u64, Result<Accounts, String>),
    Settings(Result<mail_core::api::Settings, String>),
    Folders(String, Result<Vec<Folder>, String>),
    Rows(u64, bool, Result<Page, String>),
    Event(Event),
    RowsSoon(u64),
    Retry,
    RefreshAccounts,
    Select(Option<String>, String),
    /// A launch's `--open`: that folder, then that conversation.
    OpenLaunched(String, String, String),
    Query(Quiet),
    QueryPaused(u64),
    ClearQuery,
    SearchKey,
    More,
    Open(String),
    /// The arrows moved to that row of the list.
    Point(String),
    Opened(u64, Result<Vec<Mail>, String>),
    Back,
    Expand(String),
    Details(String),
    MarkRow(String, Mark),
    MarkMessage(String, Mark),
    Marked(Result<(), String>, Option<(String, bool, bool)>),
    Move(String, String, String),
    Moved(Row, String, Result<Option<Undo>, String>),
    Undo(Row, Undo),
    Undone(Result<(), String>),
    Body(String, BodyMsg),
    Show(String),
    Trust(String),
    Trusted(Result<(), String>),
    Link(Quiet),
    /// "Open this link?" answered: open it (true) or not.
    LinkAnswer(bool),
    AttachmentOpen(String, usize),
    AttachmentSave(String, usize),
    SavePath(String, usize, Quiet, Option<std::path::PathBuf>),
    Saved(Quiet, Result<(), String>),
    OpenSync(String),
    Done(Result<(), String>, &'static str),
    Compose(compose::Msg),
    /// Find in a message, select, copy (find slice).
    Find(find::Msg),
    ToggleSettings,
    /// The Settings page's own (settings.rs).
    SettingsPage(crate::settings::Msg),
    Key(Key),
    Menu(Option<MenuOpen>),
    Toast(ToastEvent),
    Resized(Size),
    Scale(f32),
    Repaint(u64),
    Tick,
    Focused,
    Shot(shot::Step),
    Nothing,
}

pub struct MailApp {
    pub api: Option<Api>,
    /// The demo back end (shots, `--demo`, tests).
    pub demo: Option<Demo>,
    pub clock: Clock,
    pub launch: Launch,
    pub boot: Boot,
    pub accounts: Vec<Account>,
    pub google: Google,
    pub sync_app: bool,
    pub folders: HashMap<String, Vec<Folder>>,
    pub route: Route,
    pub now: i64,
    // the list
    pub sel: Sel,
    pub query: String,
    pub rows: Vec<Row>,
    pub cursor: Option<String>,
    pub offline: bool,
    pub list_ready: bool,
    pub list_busy: bool,
    pub more_busy: bool,
    pub hilite: Option<String>,
    // the reading pane
    pub open: Option<Open>,
    pub expanded: HashMap<String, bool>,
    pub shown: HashSet<String>,
    pub trusted: HashSet<String>,
    pub details: HashSet<String>,
    pub bodies: HashMap<String, Body>,
    pub menu: Option<MenuOpen>,
    pub settings: mail_core::api::Settings,
    pub settings_ready: bool,
    /// The Settings page: its signature fields and writes.
    pub settings_page: crate::settings::State,
    pub compose: compose::State,
    /// The find bar and the conversation's selection.
    pub find: find::State,
    /// A link whose text names another host, waiting for "Open this
    /// link?".
    pub link_ask: Option<LinkAsk>,
    pub toasts: Toasts<Message>,
    // the window
    pub window: Size,
    pub scale: f32,
    pub paper: Paper,
    // sequences: only the newest answer lands
    accounts_seq: u64,
    accounts_at: Option<Instant>,
    rows_seq: u64,
    open_seq: u64,
    query_seq: u64,
    soon_seq: u64,
    resize_seq: u64,
    /// Bound to this window's events ([`events::register`]).
    pub events_key: u64,
    /// The shot's step to take once the list is there.
    pub pending_shot: Option<shot::Step>,
    /// A shot of a row under the pointer (`row-hover`): its actions shown.
    pub shot_hover: Option<String>,
    /// A shot of a body's link (`link-hover`, `link-ask`): done to the first
    /// link once the body is on screen.
    pub shot_link: Option<shot::LinkShot>,
}

impl std::fmt::Debug for MailApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MailApp")
            .field("boot", &self.boot)
            .field("accounts", &self.accounts.len())
            .field("rows", &self.rows.len())
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

/// Run `f` with the api on the engine's runtime; `None` (no back end yet)
/// runs nothing.
fn ask<T, F, Fut>(
    api: &Option<Api>,
    f: F,
    map: impl FnOnce(T) -> Message + Send + 'static,
) -> Task<Message>
where
    T: Send + 'static,
    F: FnOnce(Api) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = T> + Send + 'static,
{
    let Some(api) = api.clone() else {
        return Task::none();
    };
    Task::perform(mail_core::rt::run(async move { f(api).await }), map)
}

fn after(d: Duration, m: Message) -> Task<Message> {
    Task::perform(
        mail_core::rt::run(async move { tokio::time::sleep(d).await }),
        move |_| m.clone(),
    )
}

impl MailApp {
    pub fn new(launch: Launch, demo: Option<Demo>, window: Size) -> MailApp {
        let clock = if demo.is_some() {
            Clock::demo()
        } else {
            Clock::system()
        };
        let api = demo.clone().map(Api::new);
        let now = clock.now();
        MailApp {
            api,
            demo,
            clock,
            launch,
            boot: Boot::Starting,
            accounts: Vec::new(),
            google: Google::default(),
            sync_app: true,
            folders: HashMap::new(),
            route: Route::Mail,
            now,
            sel: Sel::default(),
            query: String::new(),
            rows: Vec::new(),
            cursor: None,
            offline: false,
            list_ready: false,
            list_busy: false,
            more_busy: false,
            hilite: None,
            open: None,
            expanded: HashMap::new(),
            shown: HashSet::new(),
            trusted: HashSet::new(),
            details: HashSet::new(),
            bodies: HashMap::new(),
            menu: None,
            settings: mail_core::api::Settings::default(),
            settings_ready: false,
            settings_page: crate::settings::State::default(),
            compose: compose::State::default(),
            find: find::State::default(),
            link_ask: None,
            toasts: Toasts::new().with_limit(1),
            window,
            scale: 1.0,
            paper: Paper::from_tokens(),
            accounts_seq: 0,
            accounts_at: None,
            rows_seq: 0,
            open_seq: 0,
            query_seq: 0,
            soon_seq: 0,
            resize_seq: 0,
            events_key: 0,
            pending_shot: None,
            shot_hover: None,
            shot_link: None,
        }
    }

    // ── reading the state (the page's `view`) ──────────────────────────

    pub fn my_emails(&self) -> Vec<String> {
        self.accounts.iter().map(|a| a.email.clone()).collect()
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == id)
    }

    /// The folder record for an id or a role in that account.
    pub fn folder(&self, account: &str, id_or_role: &str) -> Option<&Folder> {
        let list = self.folders.get(account)?;
        list.iter().find(|f| f.id == id_or_role).or_else(|| {
            list.iter()
                .find(|f| !id_or_role.is_empty() && f.role == id_or_role)
        })
    }

    /// What the list is: "All inboxes", a folder's name.
    pub fn title(&self) -> String {
        match &self.sel.account {
            None => "All inboxes".into(),
            Some(a) => self
                .folder(a, &self.sel.folder)
                .map(|f| f.name.clone())
                .unwrap_or_else(|| self.sel.folder.clone()),
        }
    }

    pub fn subtitle(&self) -> String {
        match &self.sel.account {
            None if self.accounts.len() > 1 => format!("{} accounts", self.accounts.len()),
            None => String::new(),
            Some(a) => self.account(a).map(|a| a.email.clone()).unwrap_or_default(),
        }
    }

    pub fn unread_total(&self) -> i64 {
        self.accounts.iter().map(|a| a.unread.max(0)).sum()
    }

    /// Accounts a message can go out from.
    pub fn senders(&self) -> Vec<&Account> {
        self.accounts.iter().filter(|a| a.can_send).collect()
    }

    pub fn is_mine(&self, email: &str) -> bool {
        mail_core::text::is_mine(email, &self.my_emails())
    }

    /// The row that is open, from the list (None once it moved away).
    pub fn opened_row(&self) -> Option<&Row> {
        let o = self.open.as_ref()?;
        self.rows.iter().find(|r| r.key == o.key)
    }

    /// May this message load its pictures from the web? Only when the person
    /// said so: Show, Always for its sender, or "Always show pictures". Never
    /// because the body looked as if it had none — `m.remote` is a text scan
    /// (`clean::names_remote`) that CSS escapes, a space before the URL or a
    /// line continuation slip past; what a body really asks for is what the
    /// painter's gate saw wanted ([`Self::asks_for_pictures`]).
    pub fn pictures_allowed(&self, m: &Mail) -> bool {
        self.settings.remote_images == "always"
            || m.trusted
            || self
                .trusted
                .contains(&mail_core::text::email_key(&m.from.email))
            || self.shown.contains(&m.id)
    }

    /// Does this message ask for pictures from the web (the "Pictures are
    /// hidden" bar)? The engine's scan says so early; the painter's gate says
    /// so for sure once the body is laid out (every web picture and CSS
    /// background it wanted, trackers and fonts left out).
    pub fn asks_for_pictures(&self, m: &Mail) -> bool {
        self.shows_html(m)
            && (m.remote
                || self
                    .bodies
                    .get(&m.id)
                    .is_some_and(|b| b.asked || !b.wanted.is_empty()))
    }

    /// Is this message shown as its HTML (not as its text: plain mail, or a
    /// body too big to lay out or one the painter failed on)?
    pub fn shows_html(&self, m: &Mail) -> bool {
        m.html.is_some() && !self.bodies.get(&m.id).is_some_and(|b| b.failed.is_some())
    }

    /// Is this message shown in full (the newest and the unread ones are).
    pub fn is_expanded(&self, m: &Mail, i: usize, n: usize) -> bool {
        if let Some(e) = self.expanded.get(&m.id) {
            return *e;
        }
        i + 1 == n || m.unread
    }

    /// The row (or a stand-in from the open conversation) the actions act on.
    pub fn row_like(&self) -> Option<Row> {
        if let Some(r) = self.opened_row() {
            return Some(r.clone());
        }
        let o = self.open.as_ref()?;
        Some(Row {
            key: o.key.clone(),
            account: o.account.clone(),
            folder: o.folder.clone(),
            thread: o.thread.clone(),
            subject: o
                .messages
                .first()
                .map(|m| m.subject.clone())
                .unwrap_or_default(),
            snippet: String::new(),
            people: vec![],
            count: o.messages.len() as i64,
            date: o.messages.last().map_or(0, |m| m.date),
            unread: o.messages.iter().any(|m| m.unread),
            starred: o.messages.iter().any(|m| m.starred),
            attachments: false,
            ids: o.messages.iter().map(|m| m.id.clone()).collect(),
        })
    }

    /// The folders a row can be moved to.
    pub fn move_targets(&self, row: &Row) -> Vec<Folder> {
        self.folders
            .get(&row.account)
            .map(|l| {
                l.iter()
                    .filter(|f| {
                        f.id != row.folder
                            && !["sent", "drafts", "all", "starred", "important"]
                                .contains(&f.role.as_str())
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn say(
        &mut self,
        text: impl Into<String>,
        tone: ewe::theme::Tone,
        action: Option<(&str, Message)>,
    ) {
        let text = text.into();
        let mut t = toast(text).tone(tone);
        let long = action.is_some()
            || matches!(tone, ewe::theme::Tone::Danger | ewe::theme::Tone::Warning);
        if let Some((label, m)) = action {
            t = t.action(label, m);
        }
        // the page's timings: 4 s, 8 s for an action or something wrong
        t = t.timeout(Duration::from_secs(if long { 8 } else { 4 }));
        if let Some(icon) = match tone {
            ewe::theme::Tone::Success => Some("circle-check"),
            ewe::theme::Tone::Warning => Some("alert-triangle"),
            ewe::theme::Tone::Danger => Some("alert-circle"),
            _ => Some("info"),
        } {
            t = t.icon(icon);
        }
        self.toasts.push(t);
    }

    /// An error from the back end, as a sentence (the page's `fail`).
    fn fail(&mut self, e: &str, fallback: &str) {
        let s = e.trim();
        self.say(
            if s.is_empty() { fallback } else { s },
            ewe::theme::Tone::Danger,
            None,
        );
    }

    // ── start ───────────────────────────────────────────────────────────

    fn read_accounts(&mut self, refresh: bool) -> Task<Message> {
        self.accounts_seq += 1;
        let seq = self.accounts_seq;
        ask(
            &self.api,
            move |api| async move {
                if refresh {
                    api.refresh_accounts().await
                } else {
                    api.accounts().await
                }
            },
            move |r| Message::Accounts(seq, r),
        )
    }

    pub fn boot(&mut self) -> Task<Message> {
        self.boot = Boot::Starting;
        let accounts = self.read_accounts(false);
        let settings = ask(
            &self.api,
            |api| async move { api.settings().await },
            Message::Settings,
        );
        let drafts = self.update_compose(compose::Msg::Load);
        Task::batch([accounts, settings, drafts])
    }

    fn accounts_in(&mut self, seq: u64, r: Result<Accounts, String>) -> Task<Message> {
        if seq != self.accounts_seq {
            return Task::none();
        }
        let a = match r {
            Ok(a) => a,
            Err(e) => {
                if self.boot == Boot::Starting {
                    self.boot = Boot::Failed(e);
                } else {
                    self.fail(&e, "Couldn’t read the accounts.");
                }
                return Task::none();
            }
        };
        self.accounts_at = Some(Instant::now());
        let before: Vec<String> = self.accounts.iter().map(|x| x.id.clone()).collect();
        self.accounts = a.accounts;
        self.google = a.google;
        self.sync_app = a.sync_app;
        let ids: Vec<String> = self.accounts.iter().map(|x| x.id.clone()).collect();
        let mut tasks = Vec::new();
        // an account that left takes its selection with it
        if let Some(sel) = &self.sel.account
            && !ids.contains(sel)
        {
            self.sel = Sel::default();
            self.close_thread();
        }
        for id in &ids {
            if !self.folders.contains_key(id) {
                tasks.push(self.load_folders(id.clone()));
            }
        }
        self.folders.retain(|k, _| ids.contains(k));
        let was_starting = self.boot == Boot::Starting;
        if was_starting {
            if self.settings_ready || self.settings_failed_or_done() {
                self.boot = Boot::Ready;
                tasks.push(self.load_rows(false));
                tasks.push(self.take_launch());
            }
        } else if self.boot == Boot::Ready && ids != before {
            tasks.push(self.load_rows(false));
        }
        Task::batch(tasks)
    }

    fn settings_failed_or_done(&self) -> bool {
        self.settings_ready
    }

    fn settings_in(&mut self, r: Result<mail_core::api::Settings, String>) -> Task<Message> {
        if let Ok(s) = r {
            self.settings = s;
        }
        self.settings_ready = true;
        // both reads in: the start is done (the page's Promise.all)
        if self.boot == Boot::Starting && self.accounts_at.is_some() {
            self.boot = Boot::Ready;
            return Task::batch([self.load_rows(false), self.take_launch()]);
        }
        Task::none()
    }

    fn load_folders(&self, account: String) -> Task<Message> {
        let a = account.clone();
        ask(
            &self.api,
            move |api| async move { api.folders(&a).await },
            move |r| Message::Folders(account.clone(), r),
        )
    }

    // ── the list ────────────────────────────────────────────────────────

    pub fn load_rows(&mut self, more: bool) -> Task<Message> {
        if !matches!(self.boot, Boot::Ready | Boot::Starting) {
            return Task::none();
        }
        if self.accounts.is_empty() {
            self.rows.clear();
            self.cursor = None;
            self.list_ready = true;
            return Task::none();
        }
        self.rows_seq += 1;
        let seq = self.rows_seq;
        let account = self.sel.account.clone();
        let folder = self.sel.folder.clone();
        let query = self.query.trim().to_string();
        let cursor = if more { self.cursor.clone() } else { None };
        if more {
            self.more_busy = true;
        } else {
            self.list_busy = true;
        }
        ask(
            &self.api,
            move |api| async move {
                api.conversations(account.as_deref(), &folder, &query, cursor.as_deref())
                    .await
            },
            move |r| Message::Rows(seq, more, r),
        )
    }

    fn rows_in(&mut self, seq: u64, more: bool, r: Result<Page, String>) -> Task<Message> {
        if seq != self.rows_seq {
            return Task::none();
        }
        self.list_busy = false;
        self.more_busy = false;
        self.list_ready = true;
        match r {
            Ok(p) => {
                if more {
                    let have: HashSet<String> = self.rows.iter().map(|x| x.key.clone()).collect();
                    self.rows
                        .extend(p.rows.into_iter().filter(|x| !have.contains(&x.key)));
                } else {
                    self.rows = p.rows;
                }
                self.cursor = p.cursor;
                self.offline = p.offline;
                if !more {
                    crate::trace::mark("list");
                }
                if let Some(h) = &self.hilite
                    && !self.rows.iter().any(|x| &x.key == h)
                {
                    self.hilite = self.open.as_ref().map(|o| o.key.clone());
                }
                if let Some(step) = self.pending_shot.take() {
                    return Task::done(Message::Shot(step));
                }
            }
            Err(e) => self.fail(&e, "Couldn’t read the mail list."),
        }
        Task::none()
    }

    pub fn select(&mut self, account: Option<String>, folder: String) -> Task<Message> {
        if self.sel.account == account && self.sel.folder == folder && self.route == Route::Mail {
            return self.load_rows(false);
        }
        let kept = self.update_compose(compose::Msg::Park);
        self.sel = Sel { account, folder };
        self.route = Route::Mail;
        self.rows.clear();
        self.cursor = None;
        self.list_ready = false;
        self.hilite = None;
        self.close_thread();
        Task::batch([kept, self.load_rows(false)])
    }

    // ── the reading pane ────────────────────────────────────────────────

    pub fn open_row(&mut self, key: &str) -> Task<Message> {
        let row = self
            .rows
            .iter()
            .find(|r| r.key == key)
            .cloned()
            .or_else(|| {
                // a launch's message: no row in the list (yet)
                let mut parts = key.splitn(3, '|');
                let (a, f, t) = (parts.next()?, parts.next()?, parts.next()?);
                Some(Row {
                    key: key.to_string(),
                    account: a.into(),
                    folder: f.into(),
                    thread: t.into(),
                    subject: String::new(),
                    snippet: String::new(),
                    people: vec![],
                    count: 0,
                    date: 0,
                    unread: false,
                    starred: false,
                    attachments: false,
                    ids: vec![],
                })
            });
        let Some(row) = row else { return Task::none() };
        let kept = self.update_compose(compose::Msg::Park);
        self.stop_bodies();
        self.open_seq += 1;
        let seq = self.open_seq;
        self.hilite = Some(row.key.clone());
        self.open = Some(Open {
            key: row.key.clone(),
            account: row.account.clone(),
            folder: row.folder.clone(),
            thread: row.thread.clone(),
            messages: vec![],
            loading: true,
            error: String::new(),
        });
        self.expanded.clear();
        self.details.clear();
        self.menu = None;
        let (a, f, t) = (row.account, row.folder, row.thread);
        let read = ask(
            &self.api,
            move |api| async move { api.thread(&a, &f, &t).await },
            move |r| Message::Opened(seq, r),
        );
        Task::batch([kept, read])
    }

    fn opened(&mut self, seq: u64, r: Result<Vec<Mail>, String>) -> Task<Message> {
        if seq != self.open_seq {
            return Task::none();
        }
        let Some(o) = self.open.as_mut() else {
            return Task::none();
        };
        o.loading = false;
        match r {
            Ok(m) => {
                o.messages = m;
                let mut tasks = vec![self.paint_bodies()];
                if self.settings.mark_read == "open" {
                    tasks.push(self.mark_open_read());
                }
                if let Some(step) = self.pending_shot.take() {
                    tasks.push(Task::done(Message::Shot(step)));
                }
                Task::batch(tasks)
            }
            Err(e) => {
                o.error = if e.trim().is_empty() {
                    "Couldn’t open this conversation.".into()
                } else {
                    e
                };
                Task::none()
            }
        }
    }

    pub fn close_thread(&mut self) {
        self.open_seq += 1;
        self.stop_bodies();
        self.open = None;
        self.expanded.clear();
        self.details.clear();
        self.menu = None;
    }

    fn stop_bodies(&mut self) {
        for b in self.bodies.values_mut() {
            b.stop();
        }
        self.bodies.clear();
    }

    /// The open conversation's unread messages become read.
    fn mark_open_read(&mut self) -> Task<Message> {
        let Some(o) = self.open.as_mut() else {
            return Task::none();
        };
        let ids: Vec<String> = o
            .messages
            .iter()
            .filter(|m| m.unread)
            .map(|m| m.id.clone())
            .collect();
        if ids.is_empty() {
            return Task::none();
        }
        for m in o.messages.iter_mut() {
            m.unread = false;
        }
        let (account, folder, key) = (o.account.clone(), o.folder.clone(), o.key.clone());
        if let Some(r) = self.rows.iter_mut().find(|r| r.key == key) {
            r.unread = false;
        }
        self.bump_unread(&account, &folder, -(ids.len() as i64));
        ask(
            &self.api,
            move |api| async move { api.mark(&account, &folder, &ids, "read").await },
            |r| {
                Message::Marked(
                    r.map_err(|e| {
                        if e.is_empty() {
                            "Couldn’t mark it read.".into()
                        } else {
                            e
                        }
                    }),
                    None,
                )
            },
        )
    }

    fn bump_unread(&mut self, account: &str, folder: &str, by: i64) {
        let mut inbox = false;
        if let Some(f) = self
            .folders
            .get_mut(account)
            .and_then(|l| l.iter_mut().find(|x| x.id == folder))
        {
            f.unread = (f.unread + by).max(0);
            inbox = f.role == "inbox";
        }
        if inbox && let Some(a) = self.accounts.iter_mut().find(|x| x.id == account) {
            a.unread = (a.unread + by).max(0);
        }
    }

    fn mark_row(&mut self, key: &str, what: Mark) -> Task<Message> {
        let Some(i) = self.rows.iter().position(|r| r.key == key) else {
            // the open conversation without a row (a launch's)
            return self.mark_unlisted(what);
        };
        let was = (self.rows[i].unread, self.rows[i].starred);
        let (account, folder) = (self.rows[i].account.clone(), self.rows[i].folder.clone());
        match what {
            Mark::Read | Mark::Unread => {
                self.rows[i].unread = what == Mark::Unread;
                if was.0 != self.rows[i].unread {
                    let by = if self.rows[i].unread { 1 } else { -1 };
                    self.bump_unread(&account, &folder, by);
                }
            }
            Mark::Star | Mark::Unstar => self.rows[i].starred = what == Mark::Star,
        }
        let open_key = self.open.as_ref().map(|o| o.key.clone());
        if open_key.as_deref() == Some(key)
            && let Some(o) = self.open.as_mut()
        {
            let n = o.messages.len();
            for (j, m) in o.messages.iter_mut().enumerate() {
                match what {
                    Mark::Read => m.unread = false,
                    Mark::Unread if j + 1 == n => m.unread = true,
                    Mark::Star | Mark::Unstar => m.starred = what == Mark::Star,
                    _ => {}
                }
            }
        }
        let ids = if what == Mark::Unread {
            self.rows[i].ids.last().cloned().into_iter().collect()
        } else {
            self.rows[i].ids.clone()
        };
        let revert = Some((key.to_string(), was.0, was.1));
        ask(
            &self.api,
            move |api| async move { api.mark(&account, &folder, &ids, what.word()).await },
            move |r| {
                Message::Marked(
                    r.map_err(|e| {
                        if e.is_empty() {
                            "Couldn’t change that.".into()
                        } else {
                            e
                        }
                    }),
                    revert.clone(),
                )
            },
        )
    }

    fn mark_unlisted(&mut self, what: Mark) -> Task<Message> {
        let Some(o) = self.open.as_mut() else {
            return Task::none();
        };
        let n = o.messages.len();
        for (j, m) in o.messages.iter_mut().enumerate() {
            match what {
                Mark::Read => m.unread = false,
                Mark::Unread if j + 1 == n => m.unread = true,
                Mark::Star | Mark::Unstar => m.starred = what == Mark::Star,
                _ => {}
            }
        }
        let ids: Vec<String> = if what == Mark::Unread {
            o.messages
                .last()
                .map(|m| m.id.clone())
                .into_iter()
                .collect()
        } else {
            o.messages.iter().map(|m| m.id.clone()).collect()
        };
        let (account, folder) = (o.account.clone(), o.folder.clone());
        ask(
            &self.api,
            move |api| async move { api.mark(&account, &folder, &ids, what.word()).await },
            |r| Message::Marked(r, None),
        )
    }

    fn mark_message(&mut self, id: &str, what: Mark) -> Task<Message> {
        let Some(o) = self.open.as_mut() else {
            return Task::none();
        };
        let Some(m) = o.messages.iter_mut().find(|m| m.id == id) else {
            return Task::none();
        };
        match what {
            Mark::Star | Mark::Unstar => m.starred = what == Mark::Star,
            Mark::Read | Mark::Unread => m.unread = what == Mark::Unread,
        }
        let starred = o.messages.iter().any(|x| x.starred);
        let unread = o.messages.iter().any(|x| x.unread);
        let (account, folder, key) = (o.account.clone(), o.folder.clone(), o.key.clone());
        if let Some(r) = self.rows.iter_mut().find(|r| r.key == key) {
            r.starred = starred;
            r.unread = unread;
        }
        let ids = vec![id.to_string()];
        ask(
            &self.api,
            move |api| async move { api.mark(&account, &folder, &ids, what.word()).await },
            |r| {
                Message::Marked(
                    r.map_err(|e| {
                        if e.is_empty() {
                            "Couldn’t change that.".into()
                        } else {
                            e
                        }
                    }),
                    None,
                )
            },
        )
    }

    /// archive, delete, spam, inbox or a folder id — with Undo in the toast.
    fn move_row(&mut self, key: &str, to: String, to_name: String) -> Task<Message> {
        let Some(row) = self
            .rows
            .iter()
            .find(|r| r.key == key)
            .cloned()
            .or_else(|| self.row_like().filter(|r| r.key == key))
        else {
            return Task::none();
        };
        let i = self.rows.iter().position(|r| r.key == key);
        self.rows.retain(|r| r.key != key);
        if self.open.as_ref().is_some_and(|o| o.key == key) {
            self.close_thread();
            let n = i.unwrap_or(0).min(self.rows.len().saturating_sub(1));
            self.hilite = self.rows.get(n).map(|r| r.key.clone());
        }
        if row.unread {
            self.bump_unread(&row.account, &row.folder, -1);
        }
        let (a, f, ids, t) = (
            row.account.clone(),
            row.folder.clone(),
            row.ids.clone(),
            to.clone(),
        );
        let name = if to_name.is_empty() { to } else { to_name };
        ask(
            &self.api,
            move |api| async move { api.move_to(&a, &f, &ids, &t).await },
            move |r| Message::Moved(row.clone(), name.clone(), r),
        )
    }

    fn moved(&mut self, row: Row, to: String, r: Result<Option<Undo>, String>) -> Task<Message> {
        match r {
            Ok(undo) => {
                let what = match to.as_str() {
                    "archive" => "Archived".to_string(),
                    "trash" => "Moved to Trash".to_string(),
                    "spam" => "Marked as spam".to_string(),
                    "inbox" => "Moved to Inbox".to_string(),
                    other => format!("Moved to {other}"),
                };
                let subject = if row.subject.is_empty() {
                    "(no subject)".to_string()
                } else {
                    row.subject.clone()
                };
                let action = undo.map(|u| ("Undo", Message::Undo(row.clone(), u)));
                self.say(
                    format!("{what} · **{subject}**"),
                    ewe::theme::Tone::Info,
                    action,
                );
                Task::none()
            }
            Err(e) => {
                self.fail(&e, "Couldn’t move it.");
                self.load_rows(false)
            }
        }
    }

    fn undo(&mut self, row: Row, u: Undo) -> Task<Message> {
        if row.unread {
            self.bump_unread(&row.account, &row.folder, 1);
        }
        ask(
            &self.api,
            move |api| async move {
                api.move_to(&row.account, &u.folder, &u.ids, &row.folder)
                    .await
                    .map(|_| ())
            },
            Message::Undone,
        )
    }

    // ── bodies ──────────────────────────────────────────────────────────

    /// The width a body is painted at (the paper's inside).
    pub fn body_width(&self) -> f32 {
        layout::body_width(self.window.width)
    }

    /// Paint every expanded HTML body that needs it (opened, unfolded,
    /// pictures allowed, the width or scale changed).
    pub fn paint_bodies(&mut self) -> Task<Message> {
        let Some(o) = &self.open else {
            return Task::none();
        };
        let width = self.body_width();
        let n = o.messages.len();
        let mut wants = Vec::new();
        for (i, m) in o.messages.iter().enumerate() {
            let Some(html) = &m.html else { continue };
            if !self.is_expanded(m, i, n) {
                continue;
            }
            let want = Want {
                width,
                scale: self.scale,
                show: self.pictures_allowed(m),
            };
            wants.push((m.id.clone(), html.clone(), want));
        }
        let mut tasks = Vec::new();
        for (id, html, want) in wants {
            let body = self.bodies.entry(id.clone()).or_default();
            let mut t = Vec::new();
            if body.needs(&want) {
                let (job, cancel, generation) = body.start(&html, &want, &self.paper);
                let key = id.clone();
                t.push(Task::run(
                    body::worker::paint(job, generation, cancel),
                    move |p| Message::Body(key.clone(), BodyMsg::Piece(generation, p)),
                ));
            }
            tasks.extend(t);
        }
        Task::batch(tasks)
    }

    /// Ask the painter for a body's tiles near the view that are not
    /// painted yet (long mails are painted as they scroll into view).
    fn more_tiles(&mut self, id: &str) -> Task<Message> {
        let Some(b) = self.bodies.get_mut(id) else {
            return Task::none();
        };
        let want = b.wanted_tiles();
        if want.is_empty() {
            return Task::none();
        }
        let generation = b.generation;
        let key = id.to_string();
        Task::perform(body::worker::tiles(generation, want), move |p| match p {
            Some(p) => Message::Body(key.clone(), BodyMsg::Piece(generation, p)),
            None => Message::Nothing,
        })
    }

    fn body_msg(&mut self, id: String, m: BodyMsg) -> Task<Message> {
        match m {
            BodyMsg::Piece(generation, piece) => {
                let Some(b) = self.bodies.get_mut(&id) else {
                    return Task::none();
                };
                let took = b.take(generation, piece);
                match took {
                    body::Took::Stale | body::Took::Laid => return Task::none(),
                    body::Took::Gone => return self.paint_bodies(),
                    // shown as its text now: the find counts it as such
                    body::Took::Failed => return find::body_failed(self, &id),
                    body::Took::Shown => crate::trace::mark("body-first"),
                    body::Took::Tiles => {}
                    body::Took::Done => crate::trace::mark("body-done"),
                }
                let mut tasks = vec![self.more_tiles(&id)];
                if took == body::Took::Shown {
                    tasks.push(find::body_shown(self, &id));
                    if let Some(k) = self.shot_link.take() {
                        shot::link(self, &id, k);
                    }
                }
                body::evict(&mut self.bodies, body::TILE_BUDGET);
                if took != body::Took::Done {
                    return Task::batch(tasks);
                }
                // done: pictures allowed and not fetched yet → fetch them
                let allowed = self
                    .open
                    .as_ref()
                    .and_then(|o| o.messages.iter().find(|m| m.id == id))
                    .is_some_and(|m| self.pictures_allowed(m));
                let Some(b) = self.bodies.get_mut(&id) else {
                    return Task::batch(tasks);
                };
                if allowed && b.pictures.is_none() && !b.fetching && b.wanted.is_empty() {
                    // no web picture in it: nothing to fetch, nothing to paint again
                    b.pictures = Some(Pictures::default());
                } else if allowed && b.pictures.is_none() && !b.fetching {
                    let urls = b.wanted.clone();
                    b.fetching = true;
                    let key = id.clone();
                    tasks.push(ask(
                        &self.api,
                        move |api| async move { api.pictures(urls).await },
                        move |p| Message::Body(key.clone(), BodyMsg::Pictures(p)),
                    ));
                }
                Task::batch(tasks)
            }
            BodyMsg::Visible(top, bottom) => {
                let Some(b) = self.bodies.get_mut(&id) else {
                    return Task::none();
                };
                b.visible = Some((top, bottom));
                let t = self.more_tiles(&id);
                body::evict(&mut self.bodies, body::TILE_BUDGET);
                t
            }
            BodyMsg::Select(op) => find::select(self, &id, op),
            BodyMsg::Answer(generation, seq, a) => find::answer(self, &id, generation, seq, a),
            BodyMsg::Pictures(p) => {
                let Some(b) = self.bodies.get_mut(&id) else {
                    return Task::none();
                };
                b.fetching = false;
                b.pictures = Some(p);
                // paint again with them
                b.stage = body::Stage::Idle;
                self.paint_bodies()
            }
            BodyMsg::Moved(p) => {
                if let Some(b) = self.bodies.get_mut(&id) {
                    b.moved(p);
                }
                Task::none()
            }
            BodyMsg::Left => {
                if let Some(b) = self.bodies.get_mut(&id) {
                    b.hover = None;
                    b.hover_text = None;
                }
                Task::none()
            }
            BodyMsg::Press => {
                let Some(b) = self.bodies.get(&id) else {
                    return Task::none();
                };
                let Some(href) = b.hover.clone() else {
                    return Task::none();
                };
                // a link whose text is another address: ask first
                let said = b.hover_text.as_deref().unwrap_or("");
                if let Some((said, goes)) = body::deceptive(said, &href) {
                    self.link_ask = Some(LinkAsk { href, said, goes });
                    return Task::none();
                }
                Task::done(Message::Link(href.into()))
            }
        }
    }

    /// A link in a body or a text: web links open in the browser, `mailto:`
    /// becomes a new message (phase 2's compose), anything else does nothing.
    fn link(&mut self, href: String) -> Task<Message> {
        let h = href.trim().to_string();
        if h.to_ascii_lowercase().starts_with("mailto:") {
            let ask = mail_core::launch::mailto(&h);
            return self.update_compose(compose::Msg::Launch(ask));
        }
        if !mail_core::text::web_link_ok(&h) {
            return Task::none();
        }
        if self.demo.is_some() {
            // the demo opens nothing
            return Task::none();
        }
        ewe::desktop::open(h)
            .map(|r| Message::Done(r.map_err(|e| e.to_string()), "Couldn’t open that link."))
    }

    fn update_compose(&mut self, m: compose::Msg) -> Task<Message> {
        compose::update(self, m)
    }

    // ── a launch ────────────────────────────────────────────────────────

    fn take_launch(&mut self) -> Task<Message> {
        match self.launch.ask.take() {
            Some(a @ Ask::Compose { .. }) => self.update_compose(compose::Msg::Launch(a)),
            Some(Ask::Open {
                account,
                folder,
                id,
            }) => {
                let (a, f, i) = (account.clone(), folder.clone(), id.clone());
                ask(
                    &self.api,
                    move |api| async move { api.message(&a, &f, &i).await },
                    move |r| match r {
                        Ok(m) => {
                            Message::OpenLaunched(account.clone(), folder.clone(), m.thread.clone())
                        }
                        Err(e) => Message::Done(Err(e), "Couldn’t open that message."),
                    },
                )
            }
            None => Task::none(),
        }
    }

    // ── keys ────────────────────────────────────────────────────────────

    fn pointed(&self) -> Option<Row> {
        self.hilite
            .as_ref()
            .and_then(|h| self.rows.iter().find(|r| &r.key == h).cloned())
            .or_else(|| self.opened_row().cloned())
    }

    fn move_hilite(&mut self, d: i64) -> Task<Message> {
        if self.rows.is_empty() {
            return Task::none();
        }
        let len = self.rows.len() as i64;
        let i = self
            .hilite
            .as_ref()
            .and_then(|h| self.rows.iter().position(|r| &r.key == h));
        let n = match i {
            None if d > 0 => 0,
            None => len - 1,
            Some(i) => (i as i64 + d).clamp(0, len - 1),
        } as usize;
        self.point_at(n)
    }

    /// The highlight on row `n`, in view.
    fn point_at(&mut self, n: usize) -> Task<Message> {
        let key = self.rows[n].key.clone();
        self.hilite = Some(key.clone());
        let mut tasks = vec![ewe::widget::virtual_list::scroll_to(
            crate::view::list::LIST,
            n,
        )];
        // reading with the keys: the open conversation follows
        if self.open.is_some() && !self.compose.in_pane() {
            tasks.push(self.open_row(&key));
        }
        Task::batch(tasks)
    }

    fn key(&mut self, k: Key) -> Task<Message> {
        if self.route != Route::Mail && k != Key::Back {
            return Task::none();
        }
        let row = self.pointed();
        let newest = self
            .open
            .as_ref()
            .and_then(|o| o.messages.last())
            .map(|m| m.id.clone());
        match k {
            Key::Compose => self.update_compose(compose::Msg::New),
            Key::Search => {
                if layout::one_pane(self.window.width) && self.open.is_some() {
                    self.close_thread();
                }
                crate::view::list::focus_search()
            }
            Key::Next => self.move_hilite(1),
            Key::Previous => self.move_hilite(-1),
            Key::Open => row
                .map(|r| self.open_row(&r.key))
                .unwrap_or_else(Task::none),
            Key::Archive => row
                .map(|r| self.move_row(&r.key, "archive".into(), String::new()))
                .unwrap_or_else(Task::none),
            Key::Delete => row
                .map(|r| self.move_row(&r.key, "trash".into(), String::new()))
                .unwrap_or_else(Task::none),
            Key::Star => row
                .map(|r| self.mark_row(&r.key, if r.starred { Mark::Unstar } else { Mark::Star }))
                .unwrap_or_else(Task::none),
            Key::Unread => row
                .map(|r| self.mark_row(&r.key, if r.unread { Mark::Read } else { Mark::Unread }))
                .unwrap_or_else(Task::none),
            Key::Reply | Key::ReplyAll | Key::Forward => match newest {
                Some(id) => {
                    self.update_compose(compose::Msg::Reply(id, compose::Mode::from_key(k)))
                }
                None => Task::none(),
            },
            Key::Back => {
                if self.link_ask.is_some() {
                    self.link_ask = None;
                } else if self.menu.is_some() {
                    self.menu = None;
                } else if self.find.shown(self) {
                    return find::update(self, find::Msg::Close);
                } else if self.compose.is_open() {
                    return self.update_compose(compose::Msg::Escape);
                } else if self.open.is_some() {
                    self.close_thread();
                } else if self.route == Route::Settings {
                    self.route = Route::Mail;
                } else {
                    let first = self.toasts.ids().next();
                    if let Some(id) = first {
                        self.toasts.dismiss(id);
                    }
                }
                Task::none()
            }
        }
    }

    // ── events ──────────────────────────────────────────────────────────

    fn event(&mut self, e: Event) -> Task<Message> {
        match e {
            Event::Accounts => self.read_accounts(false),
            Event::Folders { account } => self.load_folders(account),
            Event::Changed { account, folder } => {
                let f = self.folder(&account, &folder).cloned();
                let listed = (self.sel.account.is_none()
                    && f.as_ref().is_some_and(|f| f.role == "inbox"))
                    || (self.sel.account.as_deref() == Some(account.as_str())
                        && (self.sel.folder == folder
                            || f.as_ref().is_some_and(|f| f.role == self.sel.folder)));
                let mut tasks = Vec::new();
                if listed {
                    self.soon_seq += 1;
                    tasks.push(after(ROWS_SOON, Message::RowsSoon(self.soon_seq)));
                }
                if let Some(o) = &self.open
                    && o.account == account
                    && o.folder == folder
                    && !o.loading
                {
                    let (a, f, t) = (o.account.clone(), o.folder.clone(), o.thread.clone());
                    let seq = self.open_seq;
                    tasks.push(ask(
                        &self.api,
                        move |api| async move { api.thread(&a, &f, &t).await },
                        move |r| match r {
                            Ok(m) => Message::Opened(seq, Ok(m)),
                            // the list said something changed; the thread is read again next time
                            Err(_) => Message::Nothing,
                        },
                    ));
                }
                Task::batch(tasks)
            }
            Event::New { account, count } => {
                if count > 0 {
                    let more = if self.accounts.len() > 1 {
                        self.account(&account)
                            .map(|a| format!(" · {}", a.email))
                            .unwrap_or_default()
                    } else {
                        String::new()
                    };
                    let what = if count == 1 {
                        "New mail".to_string()
                    } else {
                        format!("{count} new messages")
                    };
                    self.say(format!("{what}{more}"), ewe::theme::Tone::Info, None);
                }
                Task::none()
            }
        }
    }
}

impl MailApp {
    /// After a message or a launch: when the Settings page went by any way
    /// (the rail, Esc, a folder, a launch handed over, a draft continued), a
    /// signature still being typed is written now, not when the page comes
    /// back.
    fn after_route(&mut self, was_settings: bool, t: Task<Message>) -> Task<Message> {
        if was_settings && self.route != Route::Settings {
            return Task::batch([t, crate::settings::page_left(self)]);
        }
        t
    }

    /// One message (the App impl's `update` runs this, then
    /// [`Self::after_route`]).
    fn step(&mut self, core: &Core, message: Message) -> Task<Message> {
        match message {
            Message::Started(api) => {
                self.api = Some(api);
                self.events_key = events::register(self.api.clone());
                self.boot()
            }
            Message::Accounts(seq, r) => self.accounts_in(seq, r),
            Message::Settings(r) => self.settings_in(r),
            Message::Folders(account, r) => {
                match r {
                    Ok(list) if self.accounts.iter().any(|a| a.id == account) => {
                        self.folders.insert(account, list);
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("ewe-mail: folders of an account: {e}"),
                }
                Task::none()
            }
            Message::Rows(seq, more, r) => self.rows_in(seq, more, r),
            Message::Event(e) => self.event(e),
            Message::RowsSoon(seq) if seq == self.soon_seq => self.load_rows(false),
            Message::RowsSoon(_) => Task::none(),
            Message::Retry => self.boot(),
            Message::RefreshAccounts => {
                let t = self.read_accounts(true);
                Task::batch([t, self.load_rows(false)])
            }
            Message::Select(account, folder) => self.select(account, folder),
            Message::OpenLaunched(account, folder, thread) => {
                // asked from outside (a notification, the plugin's row): the
                // message wins over a new one being written, which stays as
                // a draft
                let kept = self.update_compose(compose::Msg::ParkAny);
                let sel = if self.sel.account.as_deref() != Some(account.as_str())
                    || self.sel.folder != folder
                {
                    self.select(Some(account.clone()), folder.clone())
                } else {
                    Task::none()
                };
                let key = format!("{account}|{folder}|{thread}");
                Task::batch([kept, sel, self.open_row(&key)])
            }
            Message::Query(q) => {
                self.query = q.0;
                self.query_seq += 1;
                after(QUERY_PAUSE, Message::QueryPaused(self.query_seq))
            }
            Message::QueryPaused(seq) if seq == self.query_seq => self.load_rows(false),
            Message::QueryPaused(_) => Task::none(),
            Message::ClearQuery => {
                self.query.clear();
                self.query_seq += 1;
                self.load_rows(false)
            }
            Message::SearchKey => {
                // Enter or Down in the field: the first row is pointed at
                if self.hilite.is_none() {
                    self.hilite = self.rows.first().map(|r| r.key.clone());
                }
                crate::view::list::unfocus_search()
            }
            Message::More => {
                if self.cursor.is_some() && !self.more_busy {
                    self.load_rows(true)
                } else {
                    Task::none()
                }
            }
            Message::Open(key) => {
                // the one that is open already stays as it is (a double click)
                if self
                    .open
                    .as_ref()
                    .is_some_and(|o| o.key == key && o.error.is_empty())
                {
                    return Task::none();
                }
                // a new message being written in the pane is kept as a draft
                let kept = if self.compose.in_pane() {
                    self.update_compose(compose::Msg::ParkAny)
                } else {
                    Task::none()
                };
                Task::batch([kept, self.open_row(&key)])
            }
            Message::Point(key) => match self.rows.iter().position(|r| r.key == key) {
                Some(n) => self.point_at(n),
                None => Task::none(),
            },
            Message::Opened(seq, r) => {
                // a refresh of the open thread keeps what is folded and drawn
                if seq == self.open_seq && self.open.as_ref().is_some_and(|o| !o.loading) {
                    if let (Some(o), Ok(m)) = (self.open.as_mut(), r) {
                        let had: HashSet<String> =
                            o.messages.iter().map(|m| m.id.clone()).collect();
                        let fresh = m.iter().any(|x| !had.contains(&x.id));
                        o.messages = m;
                        let mut t = vec![self.paint_bodies()];
                        if fresh && self.settings.mark_read == "open" {
                            t.push(self.mark_open_read());
                        }
                        return Task::batch(t);
                    }
                    return Task::none();
                }
                self.opened(seq, r)
            }
            Message::Back => {
                self.close_thread();
                Task::none()
            }
            Message::Expand(id) => {
                if let Some(o) = &self.open {
                    let n = o.messages.len();
                    if let Some((i, m)) = o.messages.iter().enumerate().find(|(_, m)| m.id == id) {
                        let now = self.is_expanded(m, i, n);
                        self.expanded.insert(id.clone(), !now);
                        if now && let Some(b) = self.bodies.get_mut(&id) {
                            b.stop();
                        }
                    }
                }
                self.paint_bodies()
            }
            Message::Details(id) => {
                if !self.details.remove(&id) {
                    self.details.insert(id);
                }
                Task::none()
            }
            Message::MarkRow(key, what) => {
                self.menu = None;
                self.mark_row(&key, what)
            }
            Message::MarkMessage(id, what) => {
                self.menu = None;
                self.mark_message(&id, what)
            }
            Message::Marked(Ok(()), _) => Task::none(),
            Message::Marked(Err(e), revert) => {
                if let Some((key, unread, starred)) = revert
                    && let Some(r) = self.rows.iter_mut().find(|r| r.key == key)
                {
                    r.unread = unread;
                    r.starred = starred;
                }
                self.fail(&e, "Couldn’t change that.");
                Task::none()
            }
            Message::Move(key, to, name) => {
                self.menu = None;
                self.move_row(&key, to, name)
            }
            Message::Moved(row, to, r) => self.moved(row, to, r),
            Message::Undo(row, u) => self.undo(row, u),
            Message::Undone(Ok(())) => self.load_rows(false),
            Message::Undone(Err(e)) => {
                self.fail(&e, "Couldn’t undo that.");
                Task::none()
            }
            Message::Body(id, m) => self.body_msg(id, m),
            Message::Show(id) => {
                self.shown.insert(id);
                self.paint_bodies()
            }
            Message::Trust(id) => {
                let email = self
                    .open
                    .as_ref()
                    .and_then(|o| o.messages.iter().find(|m| m.id == id))
                    .map(|m| m.from.email.clone())
                    .unwrap_or_default();
                if email.is_empty() {
                    return Task::none();
                }
                self.trusted.insert(mail_core::text::email_key(&email));
                let paint = self.paint_bodies();
                let remember = ask(
                    &self.api,
                    move |api| async move { api.trust_sender(&email).await },
                    Message::Trusted,
                );
                Task::batch([paint, remember])
            }
            Message::Trusted(Ok(())) => Task::none(),
            Message::Trusted(Err(e)) => {
                self.fail(&e, "Couldn’t remember that sender.");
                Task::none()
            }
            Message::Link(href) => self.link(href.0),
            Message::LinkAnswer(open) => match self.link_ask.take() {
                Some(a) if open => Task::done(Message::Link(a.href.into())),
                _ => Task::none(),
            },
            Message::AttachmentOpen(id, index) => {
                let Some(o) = &self.open else {
                    return Task::none();
                };
                let (a, f) = (o.account.clone(), o.folder.clone());
                ask(
                    &self.api,
                    move |api| async move { api.attachment_open(&a, &f, &id, index).await },
                    |r| Message::Done(r, "Couldn’t open that file."),
                )
            }
            Message::AttachmentSave(id, index) => {
                let Some(o) = &self.open else {
                    return Task::none();
                };
                let name = o
                    .messages
                    .iter()
                    .find(|m| m.id == id)
                    .and_then(|m| m.attachments.iter().find(|x| x.index == index))
                    .map(|x| x.name.clone())
                    .unwrap_or_default();
                if self.demo.is_some() {
                    // the demo has no file picker: "saved" to Downloads
                    let path = std::path::PathBuf::from("/home/you/Downloads").join(&name);
                    return Task::done(Message::SavePath(id, index, name.into(), Some(path)));
                }
                let req = ewe::dialog::SaveRequest::new("Save attachment").name(name.clone());
                ewe::dialog::save_file(req)
                    .map(move |p| Message::SavePath(id.clone(), index, name.clone().into(), p))
            }
            Message::SavePath(_, _, _, None) => Task::none(),
            Message::SavePath(id, index, name, Some(path)) => {
                let Some(o) = &self.open else {
                    return Task::none();
                };
                let (a, f) = (o.account.clone(), o.folder.clone());
                ask(
                    &self.api,
                    move |api| async move { api.attachment_write(&a, &f, &id, index, &path).await },
                    move |r| Message::Saved(name.clone(), r),
                )
            }
            Message::Saved(name, Ok(())) => {
                self.say(
                    format!("Saved **{}**", name.0),
                    ewe::theme::Tone::Success,
                    None,
                );
                Task::none()
            }
            Message::Saved(_, Err(e)) => {
                self.fail(&e, "Couldn’t save that file.");
                Task::none()
            }
            Message::OpenSync(pane) => ask(
                &self.api,
                move |api| async move { api.open_sync(&pane).await },
                |r| Message::Done(r, "Couldn’t open ewe Sync."),
            ),
            Message::Done(Ok(()), _) => Task::none(),
            Message::Done(Err(e), fallback) => {
                self.fail(&e, fallback);
                Task::none()
            }
            Message::Compose(m) => self.update_compose(m),
            Message::Find(m) => find::update(self, m),
            Message::ToggleSettings => crate::settings::toggle(self),
            Message::SettingsPage(m) => crate::settings::update(self, m),
            Message::Key(k) => self.key(k),
            Message::Menu(m) => {
                self.menu = m;
                Task::none()
            }
            Message::Toast(e) => match self.toasts.update(e) {
                Some(m) => Task::done(m),
                None => Task::none(),
            },
            Message::Resized(size) => {
                let size = self.launch.shot_size.map_or(size, |s| {
                    Size::new(s.width.min(size.width), s.height.min(size.height))
                });
                if size == self.window {
                    return Task::none();
                }
                self.window = size;
                self.resize_seq += 1;
                after(RESIZE_PAUSE, Message::Repaint(self.resize_seq))
            }
            Message::Repaint(seq) if seq == self.resize_seq => self.paint_bodies(),
            Message::Repaint(_) => Task::none(),
            Message::Scale(s) => {
                if (s - self.scale).abs() > f32::EPSILON && s > 0.0 {
                    self.scale = s;
                    return self.paint_bodies();
                }
                Task::none()
            }
            Message::Tick => {
                self.now = self.clock.now();
                Task::none()
            }
            Message::Focused => {
                if self.boot != Boot::Ready
                    || self
                        .accounts_at
                        .is_some_and(|t| t.elapsed() < FOCUS_REFRESH)
                {
                    return Task::none();
                }
                Task::batch([self.read_accounts(false), self.load_rows(false)])
            }
            Message::Shot(step) => shot::run(self, core, step),
            Message::Nothing => Task::none(),
        }
    }
}

impl App for MailApp {
    type Message = Message;
    const ID: &'static str = "ewe-mail-app";
    const NAME: &'static str = "ewe Mail";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    fn settings() -> Settings {
        Settings {
            // the Tauri window: 1180 × 760, centred by Hyprland; no minimum (a
            // tiled window gets its tile, whatever it asks)
            size: Size::new(1180.0, 760.0),
            min_size: None,
            ..Settings::default()
        }
    }

    fn init(core: &Core) -> (Self, Task<Message>) {
        crate::trace::mark("init");
        let launch = Launch::parse(&core.args);
        let demo_params = match (&launch.shot, &launch.demo) {
            (Some(scene), _) => Some(shot::params(scene)),
            (None, Some(q)) => {
                let mut p = Params::parse(q);
                p.live = true;
                Some(p)
            }
            _ => None,
        };
        let demo = demo_params.map(Demo::new);
        let size = launch.shot_size.map_or(core.window_size, |s| {
            Size::new(
                s.width.min(core.window_size.width),
                s.height.min(core.window_size.height),
            )
        });
        let mut app = MailApp::new(launch, demo, size);
        if let Some(scene) = app.launch.shot.clone() {
            app.pending_shot = shot::step(&scene);
        }
        let mut tasks = Vec::new();
        if let Some(d) = &app.demo {
            d.arrive_later();
            app.events_key = events::register(app.api.clone());
            tasks.push(app.boot());
        } else {
            // the engine opens its cache off the UI thread, then the window reads
            tasks.push(Task::perform(
                mail_core::rt::run(async {
                    let mail = match mail_core::sync::Mail::open() {
                        Ok(m) => m,
                        Err(e) => {
                            // a cache that cannot be opened is no reason not to read mail
                            eprintln!("ewe-mail: {e}; working without a cache file");
                            match mail_core::cache::Cache::in_memory() {
                                Ok(c) => mail_core::sync::Mail::new(c),
                                Err(_) => return None,
                            }
                        }
                    };
                    Some(Api::new(mail))
                }),
                |api| match api {
                    Some(api) => Message::Started(api),
                    None => Message::Accounts(0, Err("The mail cache could not be opened.".into())),
                },
            ));
        }
        (app, Task::batch(tasks))
    }

    fn update(&mut self, core: &Core, message: Message) -> Task<Message> {
        let on_settings = self.route == Route::Settings;
        let t = self.step(core, message);
        self.after_route(on_settings, t)
    }

    fn view<'a>(&'a self, core: &'a Core) -> ewe::Element<'a, Message> {
        crate::view::window(self, core)
    }

    fn title(&self) -> String {
        Self::NAME.to_string()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            events::subscription(self.events_key),
            self.toasts.subscription().map(Message::Toast),
            ewe::iced::time::every(Duration::from_secs(30)).map(|_| Message::Tick),
            ewe::iced::event::listen_with(|e, _, _| match e {
                ewe::iced::Event::Window(ewe::iced::window::Event::Focused) => {
                    Some(Message::Focused)
                }
                ewe::iced::Event::Window(ewe::iced::window::Event::Resized(s)) => {
                    Some(Message::Resized(s))
                }
                ewe::iced::Event::Window(ewe::iced::window::Event::Rescaled(f)) => {
                    Some(Message::Scale(f))
                }
                _ => None,
            }),
        ];
        subs.push(crate::keys::subscription());
        subs.push(compose::subscription(self));
        subs.push(find::subscription());
        Subscription::batch(subs)
    }

    fn activate(&mut self, _core: &Core, args: Args) -> Task<Message> {
        // a second launch (the launcher, the plugin, a mailto: link): what it
        // asked for, once the window is ready
        self.launch.ask = Launch::parse(&args).ask;
        if self.boot == Boot::Ready {
            let on_settings = self.route == Route::Settings;
            let t = self.take_launch();
            self.after_route(on_settings, t)
        } else {
            Task::none()
        }
    }

    fn window_closed(&mut self, _core: &Core, _window: Window) -> Task<Message> {
        // a message held for Undo goes before the process does
        compose::closing(self);
        Task::none()
    }

    fn window_opened(&mut self, _core: &Core, window: &Window) -> Task<Message> {
        crate::trace::mark("window");
        // the painter's fonts, warmed off the UI thread
        body::worker::warm();
        let id = window.id;
        ewe::iced::window::scale_factor(id).map(Message::Scale)
    }

    fn theme_changed(&mut self, _core: &Core) -> Task<Message> {
        let paper = Paper::from_tokens();
        if paper != self.paper {
            self.paper = paper;
            for b in self.bodies.values_mut() {
                b.stage = body::Stage::Idle;
            }
            return self.paint_bodies();
        }
        Task::none()
    }
}
