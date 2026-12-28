//! Writing mail (docs/MAIL-LIBEWE.md, "Phase 2: the split"): Compose.svelte,
//! AddressField.svelte, drafts.js and the writing half of state.svelte.js.
//!
//! - **Ways in**: Compose, `c`, New message, a `mailto:` launch or link,
//!   `--compose` (a new message in the pane); Reply / Reply all / Forward and
//!   `r` / `a` / `f` (under the thread, scrolled to); a kept draft (Unsent
//!   drafts, a toast's Open, a failed send's Edit).
//! - **The form**: From (the accounts that can send; the signature follows
//!   it), To / Cc / Bcc as chips with suggestions (`suggest`, ≤ 8, Up/Down,
//!   Enter, Tab, a comma, a space after a whole address; Backspace takes the
//!   last chip back), Subject, the text, attachments by ewe's picker
//!   (`attach_offer`) or dropped on the window (`ewe::transfer` →
//!   `attach_dropped`), Send (Ctrl+Enter), Discard (Esc; asks when something
//!   was written).
//! - **Send** is held for [`UNDO_SEND`] with Undo in a toast; only then is the
//!   back end asked (`send`). A failed send keeps the draft and says so with
//!   Edit. Closing the window sends what is held first ([`closing`]).
//! - **Formatting** ([`format`]): bold, italic, links, lists and quotes; a
//!   message with any goes out as HTML beside its text, a plain one as plain
//!   text, as before.
//! - **Drafts** are kept as they are typed ([`store`]): what a closed window
//!   loses is nothing; 0.1.0's are imported once.
//!
//! Nothing written — people, subject, text, file names — shows in `{:?}`.

mod chips;
pub mod format;
pub mod store;
mod view;

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use ewe::iced::widget::{Id, text_editor};
use ewe::iced::{Subscription, Task};
use ewe::theme::Tone;
use mail_core::api::Api;
use mail_core::launch::Launch as Ask;
use mail_core::rich::{Marks, Style};
use mail_core::text::{
    dedupe, email_key, format_person, forward_body, forward_subject, full_name, parse_addresses,
    reply_all_recipients, reply_body, reply_recipients, reply_subject, said_something, short_name,
    swap_signature, typed_part, with_signature,
};
use mail_core::types::{Draft as Outgoing, Message as Mail, Person, ReplyRef};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::{Key, MailApp, Message, Quiet, Route, UNDO_SEND};
pub use format::{Format, LinkAsk, LinkMsg};
pub use store::{Saved, Store};
pub use view::{drafts_list, over, veil, view};

/// The suggestions wait for the typing to pause (AddressField's 120 ms).
const SUGGEST_PAUSE: Duration = Duration::from_millis(120); // ewe-lint: allow(raw-duration) — a debounce, not a motion
/// What is typed is kept once the typing pauses (saveDraft's 400 ms).
const SAVE_PAUSE: Duration = Duration::from_millis(400); // ewe-lint: allow(raw-duration) — a debounce, not a motion
/// The longest a held message may take to go when the window closes (the
/// engine gives a send 120 s).
const CLOSE_WAIT: Duration = Duration::from_secs(130);

/// The ids the keys and the focus find.
pub const BODY: &str = "compose-body";
pub const SUBJECT: &str = "compose-subject";
/// Where a link leads, while it is asked.
pub const LINK: &str = "compose-link";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    New,
    Reply,
    ReplyAll,
    Forward,
}

impl Mode {
    pub fn from_key(k: Key) -> Mode {
        match k {
            Key::ReplyAll => Mode::ReplyAll,
            Key::Forward => Mode::Forward,
            _ => Mode::Reply,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Mode::New => "New message",
            Mode::Reply => "Reply",
            Mode::ReplyAll => "Reply all",
            Mode::Forward => "Forward",
        }
    }
}

/// One of the address fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    To,
    Cc,
    Bcc,
}

impl Which {
    pub const ALL: [Which; 3] = [Which::To, Which::Cc, Which::Bcc];

    fn at(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Which::To => "To",
            Which::Cc => "Cc",
            Which::Bcc => "Bcc",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Which::To => "compose-to",
            Which::Cc => "compose-cc",
            Which::Bcc => "compose-bcc",
        }
    }
}

/// What an address field is in the middle of (AddressField's own state):
/// the words typed, the suggestions and the one the keys point at.
#[derive(Clone, Default)]
pub struct Field {
    pub text: String,
    pub options: Vec<Person>,
    pub at: usize,
    pub open: bool,
    seq: u64,
}

/// A file going with the message: the back end's token, never a path.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct Attached {
    pub token: String,
    pub name: String,
    #[serde(default)]
    pub size: u64,
}

impl std::fmt::Debug for Attached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Attached({} B)", self.size)
    }
}

/// What is being written.
#[derive(Clone)]
pub struct Draft {
    pub id: String,
    pub mode: Mode,
    /// Under the thread (a reply) rather than in the pane (a new message).
    pub inline: bool,
    pub account: String,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    pub subject: String,
    /// The text, as the editor holds it.
    pub text: String,
    pub body: text_editor::Content,
    /// What of the text is bold, italic or a link.
    pub marks: Marks,
    /// The marks as the editor draws them.
    pub shown: format::Shown,
    /// The style asked for at the caret, for what is typed next.
    pen: Option<Style>,
    /// "Where does it lead?" is asked.
    pub link: Option<LinkAsk>,
    pub attachments: Vec<Attached>,
    pub reply: Option<ReplyRef>,
    pub forward: bool,
    pub show_cc: bool,
    /// Brought back from the kept drafts (the "Draft" badge).
    pub restored: bool,
    pub fields: [Field; 3],
    /// "Discard this message?" is asked.
    pub confirm: bool,
}

impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Draft")
            .field("mode", &self.mode)
            .field("inline", &self.inline)
            .field("to", &self.to.len())
            .field("text_len", &self.text.len())
            .field("attachments", &self.attachments.len())
            .finish_non_exhaustive()
    }
}

impl Draft {
    pub fn people(&self, w: Which) -> &Vec<Person> {
        match w {
            Which::To => &self.to,
            Which::Cc => &self.cc,
            Which::Bcc => &self.bcc,
        }
    }

    fn people_mut(&mut self, w: Which) -> &mut Vec<Person> {
        match w {
            Which::To => &mut self.to,
            Which::Cc => &mut self.cc,
            Which::Bcc => &mut self.bcc,
        }
    }

    pub fn field(&self, w: Which) -> &Field {
        &self.fields[w.at()]
    }

    fn has(&self, w: Which, email: &str) -> bool {
        self.people(w)
            .iter()
            .any(|p| email_key(&p.email) == email_key(email))
    }

    /// Add these people (the new ones) to a field; true when any was new.
    fn add(&mut self, w: Which, list: Vec<Person>) -> bool {
        let fresh: Vec<Person> = list
            .into_iter()
            .filter(|p| !p.email.is_empty() && !self.has(w, &p.email))
            .collect();
        let any = !fresh.is_empty();
        self.people_mut(w).extend(fresh);
        any
    }

    /// What is typed in a field becomes chips; true when something was made
    /// of it (half a word stays in the box).
    fn commit(&mut self, w: Which) -> bool {
        let list = parse_addresses(&self.fields[w.at()].text);
        if list.is_empty() {
            return false;
        }
        self.add(w, list);
        let f = &mut self.fields[w.at()];
        f.seq = 0;
        f.text.clear();
        f.options.clear();
        f.open = false;
        true
    }

    /// The fields the person left: their suggestions close and a whole
    /// address left in the box becomes a chip (AddressField's blur).
    fn leave_fields(&mut self, except: Option<Which>) {
        for w in Which::ALL {
            if Some(w) == except {
                continue;
            }
            // a suggestion still on its way never opens a field left behind
            self.fields[w.at()].seq = 0;
            self.fields[w.at()].open = false;
            self.commit(w);
        }
    }

    /// The text without the signature and the quote: something typed?
    pub fn typed(&self) -> bool {
        !typed_part(&self.text).is_empty()
    }

    /// Worth keeping as a draft: something typed or attached; a new message
    /// also counts its people and subject (the page's `keepable`).
    pub fn keepable(&self) -> bool {
        self.typed()
            || !self.attachments.is_empty()
            || (self.mode == Mode::New
                && (!self.subject.trim().is_empty()
                    || !self.to.is_empty()
                    || !self.cc.is_empty()
                    || !self.bcc.is_empty()))
    }

    /// Discard asks first when something was written or attached.
    pub fn asks_before_discard(&self) -> bool {
        said_something(&self.text) || !self.attachments.is_empty()
    }

    fn saved(&self, now: i64) -> Saved {
        Saved {
            id: self.id.clone(),
            mode: self.mode,
            account: self.account.clone(),
            to: self.to.clone(),
            cc: self.cc.clone(),
            bcc: self.bcc.clone(),
            subject: self.subject.clone(),
            text: self.text.clone(),
            marks: self.marks.clone(),
            reply: self.reply.clone(),
            forward: self.forward,
            attachments: self
                .attachments
                .iter()
                .map(|a| store::Kept {
                    name: a.name.clone(),
                    size: a.size,
                })
                .collect(),
            saved: now,
        }
    }

    /// What Send hands the back end.
    fn outgoing(&self) -> Outgoing {
        Outgoing {
            account: self.account.clone(),
            to: dedupe(&self.to, &[]),
            cc: dedupe(&self.cc, &[]),
            bcc: dedupe(&self.bcc, &[]),
            subject: self.subject.clone(),
            text: self.text.clone(),
            html: self.html(),
            reply: self.reply.clone(),
            forward: self.forward,
            attachments: self.attachments.iter().map(|a| a.token.clone()).collect(),
        }
    }
}

/// A message on its way: held for Undo, then handed to the back end.
#[derive(Clone)]
pub struct Held {
    pub id: String,
    pub send: Outgoing,
    pub compose: Draft,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held").field("send", &self.send).finish()
    }
}

/// (sends out, how the ended ones went), and its bell.
type Out = (Mutex<(usize, Vec<(String, bool)>)>, Condvar);

/// The sends the back end has not answered yet, and how those that ended
/// went — so the window's close can wait for them ([`closing`]).
#[derive(Clone, Default)]
pub struct Inflight(Arc<Out>);

impl Inflight {
    fn start(&self) -> InflightGuard {
        if let Ok(mut g) = self.0.0.lock() {
            g.0 += 1;
        }
        InflightGuard {
            of: self.clone(),
            id: String::new(),
            ok: false,
        }
    }

    /// Wait until a send ends or none is out (at most `limit`): the ones
    /// that ended since the last call, and how many are still out.
    fn wait_any(&self, limit: Duration) -> (Vec<(String, bool)>, usize) {
        let (lock, cv) = &*self.0;
        let Ok(g) = lock.lock() else {
            return (vec![], 0);
        };
        let Ok((mut g, _)) = cv.wait_timeout_while(g, limit, |g| g.0 > 0 && g.1.is_empty()) else {
            return (vec![], 0);
        };
        (std::mem::take(&mut g.1), g.0)
    }

    /// Sends out right now.
    pub fn count(&self) -> usize {
        self.0.0.lock().map(|g| g.0).unwrap_or(0)
    }
}

struct InflightGuard {
    of: Inflight,
    id: String,
    ok: bool,
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        let (lock, cv) = &*self.of.0;
        if let Ok(mut g) = lock.lock() {
            g.0 = g.0.saturating_sub(1);
            if !self.id.is_empty() {
                g.1.push((std::mem::take(&mut self.id), self.ok));
            }
        }
        cv.notify_all();
    }
}

/// The writing part of the window's state.
#[derive(Default)]
pub struct State {
    pub draft: Option<Draft>,
    /// Sent, waiting out Undo.
    pub outbox: Vec<Held>,
    /// Handed to the back end, not answered yet.
    pub sending: Vec<Held>,
    /// A send that failed, for its toast's Edit.
    pub failed: Vec<Draft>,
    /// Unsent drafts, newest first (the empty pane lists them).
    pub drafts: Vec<Saved>,
    /// Where drafts are kept (`None`: memory only — the demo, shots, tests).
    pub store: Option<Store>,
    /// Files are dragged over the window while a message is being written.
    pub dropping: bool,
    pub inflight: Inflight,
    seq: u64,
    save_seq: u64,
    write_gen: u64,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("draft", &self.draft)
            .field("outbox", &self.outbox.len())
            .field("drafts", &self.drafts.len())
            .finish_non_exhaustive()
    }
}

impl State {
    pub fn is_open(&self) -> bool {
        self.draft.is_some()
    }
    /// A new message in the pane (the list's rows don't open over it).
    pub fn in_pane(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| !d.inline)
    }
    pub fn inline(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.inline)
    }
    fn next(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
}

/// An edit in the text (`text_editor::Action`): what was typed stays out of
/// `{:?}`.
#[derive(Clone)]
pub struct Typed(pub text_editor::Action);

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_edit() {
            "Typed(edit)"
        } else {
            "Typed(move)"
        })
    }
}

/// Paths (picked or dropped): their count in `{:?}`.
#[derive(Clone)]
pub struct Paths(pub Vec<PathBuf>);

impl std::fmt::Debug for Paths {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Paths({})", self.0.len())
    }
}

/// A drag over the window (`ewe::transfer`): what it carries stays out of
/// `{:?}`.
#[derive(Clone)]
pub struct Dropped(pub ewe::transfer::DropEvent);

impl std::fmt::Debug for Dropped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use ewe::transfer::DropEvent::*;
        f.write_str(match &self.0 {
            Enter { .. } => "Dropped(enter)",
            Motion { .. } => "Dropped(motion)",
            Leave { .. } => "Dropped(leave)",
            Drop { .. } => "Dropped(drop)",
        })
    }
}

/// A key an address field takes for itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKey {
    Down,
    Up,
    Enter,
    Tab,
    Escape,
    Backspace,
    Space,
}

#[derive(Debug, Clone)]
pub enum FieldMsg {
    Input(Quiet),
    Key(FieldKey),
    Remove(usize),
    Pick(usize),
    Hover(usize),
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// Compose, `c`, New message.
    New,
    /// A `mailto:` (a launch, `--compose`, a link in a mail).
    Launch(Ask),
    /// Reply, Reply all or Forward the message `id` of the open thread.
    Reply(String, Mode),
    /// A kept draft back in the pane.
    Continue(String),
    /// A kept draft discarded (the list's trash).
    DropDraft(String),
    From(String),
    Field(Which, FieldMsg),
    ShowCc,
    Subject(Quiet),
    Body(Typed),
    /// A formatting button, or its key.
    Format(Format),
    Link(LinkMsg),
    Attach,
    Picked(String, Option<Paths>),
    Offered(String, Result<Vec<Attached>, Quiet>),
    RemoveFile(usize),
    Drop(Dropped),
    Send,
    /// Ctrl+Enter outside a field (a button, the From select).
    CtrlEnter,
    Undo(String),
    Flush(String),
    Sent(String, Result<(), Quiet>),
    /// A failed send's Edit.
    Reopen(String),
    /// The ×, Discard, Esc in the form: asks when something was written.
    Discard,
    ConfirmDiscard,
    KeepWriting,
    /// The window's Esc (outside the form): an empty one goes, a reply is kept.
    Escape,
    /// A folder or a thread changes under an inline reply: it is kept.
    Park,
    /// Asked from outside (a launch's `--open`): whatever is written is kept.
    ParkAny,
    /// The window started: the kept drafts.
    Load,
    Loaded(store::Loaded),
    SaveSoon(u64),
    Written,
    SuggestPaused(Which, u64),
    Suggested(Which, u64, Result<Vec<Person>, Quiet>),
}

// ── the back end and time ───────────────────────────────────────────────

fn ask<T, F, Fut>(
    app: &MailApp,
    f: F,
    map: impl FnOnce(T) -> Message + Send + 'static,
) -> Task<Message>
where
    T: Send + 'static,
    F: FnOnce(Api) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = T> + Send + 'static,
{
    let Some(api) = app.api.clone() else {
        return Task::none();
    };
    Task::perform(mail_core::rt::run(async move { f(api).await }), map)
}

fn after(d: Duration, m: Msg) -> Task<Message> {
    Task::perform(
        mail_core::rt::run(async move { tokio::time::sleep(d).await }),
        move |_| Message::Compose(m.clone()),
    )
}

fn say(
    app: &mut MailApp,
    text: impl Into<String>,
    tone: Tone,
    action: Option<(&str, Msg)>,
    timeout: Option<Duration>,
) {
    let mut t = ewe::widget::toast(text.into()).tone(tone);
    let long = action.is_some() || matches!(tone, Tone::Danger | Tone::Warning);
    if let Some((label, m)) = action {
        t = t.action(label, Message::Compose(m));
    }
    // the page's timings: 4 s, 8 s for an action or something wrong
    t = t.timeout(timeout.unwrap_or(Duration::from_secs(if long { 8 } else { 4 })));
    t = t.icon(match tone {
        Tone::Success => "circle-check",
        Tone::Warning => "alert-triangle",
        Tone::Danger => "alert-circle",
        _ => "info",
    });
    app.toasts.push(t);
}

/// "Couldn’t send: the server refused it." — the back end's sentence, or
/// the fallback.
fn fail(app: &mut MailApp, e: &str, fallback: &str) {
    let s = e.trim();
    say(
        app,
        if s.is_empty() { fallback } else { s },
        Tone::Danger,
        None,
        None,
    );
}

fn read_files(v: Value) -> Result<Vec<Attached>, String> {
    serde_json::from_value(v)
        .map_err(|_| "The mail engine answered in a shape this window can’t read.".into())
}

// ── who writes ──────────────────────────────────────────────────────────

fn senders(app: &MailApp) -> Vec<String> {
    app.senders().into_iter().map(|a| a.id.clone()).collect()
}

/// The signature of the account `account` sends from: the Settings page's
/// lookup (its exact address, else lower-cased), so the two never disagree.
fn signature_for(app: &MailApp, account: &str) -> String {
    app.account(account)
        .map(|a| crate::settings::signature(&app.settings, &a.email))
        .unwrap_or_default()
}

/// The account a message goes out from: the one asked for when it can send,
/// else the list's, else the first that can.
fn default_sender(app: &MailApp, preferred: Option<&str>) -> String {
    let list = senders(app);
    let Some(first) = list.first() else {
        return app
            .accounts
            .first()
            .map(|a| a.id.clone())
            .unwrap_or_default();
    };
    if let Some(p) = preferred.filter(|p| list.iter().any(|x| x == p)) {
        return p.to_string();
    }
    if let Some(s) = app.sel.account.as_ref().filter(|s| list.contains(s)) {
        return s.clone();
    }
    first.clone()
}

/// What stops this message from going, as a sentence.
pub fn send_problem(app: &MailApp, d: &Draft) -> Option<&'static str> {
    if d.account.is_empty() || !senders(app).contains(&d.account) {
        return Some("Choose an account that can send.");
    }
    if d.to.is_empty() && d.cc.is_empty() && d.bcc.is_empty() {
        return Some("Add someone to send it to.");
    }
    None
}

fn base36(mut n: u64) -> String {
    const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    loop {
        out.push(D[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// The person's zone's distance from UTC at `ms` (the demo's is Tbilisi's).
fn offset_at(app: &MailApp, ms: i64) -> i32 {
    match app.clock.offset_hours {
        Some(h) => i32::from(h) * 3600,
        None => jiff::Timestamp::from_millisecond(ms)
            .map(|t| jiff::tz::TimeZone::system().to_offset(t).seconds())
            .unwrap_or(0),
    }
}

/// A launch's addresses are strings ("a@b", "Nino <a@b>").
fn as_people(list: &[String]) -> Vec<Person> {
    let all: Vec<Person> = list.iter().flat_map(|s| parse_addresses(s)).collect();
    dedupe(&all, &[])
}

/// What a new draft starts with.
#[derive(Default)]
struct Start {
    id: Option<String>,
    mode: Option<Mode>,
    account: Option<String>,
    to: Vec<Person>,
    cc: Vec<Person>,
    bcc: Vec<Person>,
    subject: String,
    text: String,
    marks: Marks,
    reply: Option<ReplyRef>,
    forward: bool,
    restored: bool,
}

/// The page's `newCompose`: the signature added once (not to a kept one).
fn make(app: &mut MailApp, s: Start) -> Draft {
    let mode = s.mode.unwrap_or(Mode::New);
    let account = s.account.unwrap_or_else(|| default_sender(app, None));
    let text = format::unix(if s.restored {
        s.text
    } else {
        with_signature(&s.text, &signature_for(app, &account))
    });
    let id = s.id.unwrap_or_else(|| {
        let n = app.compose.next();
        format!("d{}{}", base36(app.clock.now().max(0) as u64), base36(n))
    });
    let mut d = Draft {
        id,
        mode,
        inline: mode != Mode::New,
        account,
        show_cc: !s.cc.is_empty() || !s.bcc.is_empty(),
        to: s.to,
        cc: s.cc,
        bcc: s.bcc,
        subject: s.subject,
        body: text_editor::Content::with_text(&text),
        marks: s.marks.checked(&text),
        shown: Default::default(),
        pen: None,
        link: None,
        text,
        attachments: vec![],
        reply: s.reply,
        forward: s.forward,
        restored: s.restored,
        fields: Default::default(),
        confirm: false,
    };
    d.show();
    d
}

// ── focus ───────────────────────────────────────────────────────────────

fn focus(id: &'static str) -> Task<Message> {
    ewe::iced::widget::operation::focus(Id::new(id))
}

/// A reply (or a kept draft) starts in the text; a new message at To when
/// it has nobody yet (a `mailto:` with people: nothing is focused, as the
/// page's `autofocus` was only for an empty To).
fn focus_first(d: &Draft) -> Task<Message> {
    if d.mode != Mode::New || d.restored {
        focus(BODY)
    } else if d.to.is_empty() {
        focus(Which::To.id())
    } else {
        Task::none()
    }
}

// ── keeping drafts ──────────────────────────────────────────────────────

/// Write the drafts as they are now (off the UI thread).
fn persist(app: &mut MailApp) -> Task<Message> {
    let Some(store) = app.compose.store.clone() else {
        return Task::none();
    };
    app.compose.write_gen += 1;
    let generation = app.compose.write_gen;
    let list = app.compose.drafts.clone();
    Task::perform(
        mail_core::rt::run(async move {
            let _ = tokio::task::spawn_blocking(move || store.write(generation, &list)).await;
        }),
        |_| Message::Compose(Msg::Written),
    )
}

/// Keep what is typed once the typing pauses.
fn save_soon(app: &mut MailApp) -> Task<Message> {
    app.compose.save_seq += 1;
    after(SAVE_PAUSE, Msg::SaveSoon(app.compose.save_seq))
}

fn now(app: &MailApp) -> i64 {
    app.clock.now()
}

/// The draft as it is, into the list (or out of it when it says nothing).
fn keep_now(app: &mut MailApp) -> Task<Message> {
    let Some(d) = &app.compose.draft else {
        return Task::none();
    };
    if d.keepable() {
        let s = d.saved(now(app));
        store::keep(&mut app.compose.drafts, s);
    } else {
        let id = d.id.clone();
        store::forget(&mut app.compose.drafts, &id);
    }
    persist(app)
}

/// Drop a draft that says nothing; true when it went (or there was none).
fn discard_if_empty(app: &mut MailApp) -> (bool, Task<Message>) {
    match &app.compose.draft {
        None => (true, Task::none()),
        Some(d) if d.keepable() => (false, Task::none()),
        Some(_) => (true, discard(app, true)),
    }
}

/// A thread or folder changes under an inline reply (or, `any`, a new
/// message is asked away from outside): what is written is kept, and said.
fn park(app: &mut MailApp, any: bool) -> Task<Message> {
    let Some(d) = &app.compose.draft else {
        return Task::none();
    };
    if !d.inline && !any {
        return Task::none();
    }
    app.compose.save_seq += 1;
    let Some(d) = app.compose.draft.take() else {
        return Task::none();
    };
    if !d.keepable() {
        store::forget(&mut app.compose.drafts, &d.id);
        return persist(app);
    }
    let at = now(app);
    store::keep(&mut app.compose.drafts, d.saved(at));
    let said = if d.inline {
        "Your reply was kept as a draft."
    } else {
        "Your message was kept as a draft."
    };
    say(
        app,
        said,
        Tone::Info,
        Some(("Open", Msg::Continue(d.id.clone()))),
        None,
    );
    persist(app)
}

fn discard(app: &mut MailApp, quiet: bool) -> Task<Message> {
    let Some(d) = app.compose.draft.take() else {
        return Task::none();
    };
    app.compose.save_seq += 1;
    app.compose.dropping = false;
    store::forget(&mut app.compose.drafts, &d.id);
    if !quiet && d.keepable() {
        say(app, "Discarded", Tone::Info, None, None);
    }
    persist(app)
}

/// Something being written is in the way of another: an empty one goes, a
/// reply is kept; true when the way is clear.
fn make_room(app: &mut MailApp) -> (bool, Task<Message>) {
    let (gone, t) = discard_if_empty(app);
    if gone {
        return (true, t);
    }
    if app.compose.inline() {
        return (true, Task::batch([t, park(app, false)]));
    }
    say(
        app,
        "Finish or discard the message you’re writing first.",
        Tone::Warning,
        None,
        None,
    );
    (false, t)
}

/// Put `d` back where it is written (Undo, a failed send's Edit): what is
/// in the way is kept.
fn restore(app: &mut MailApp, d: Draft) -> Task<Message> {
    let (_, t) = discard_if_empty(app);
    let kept = park(app, true);
    let inline = d.inline;
    let first = focus_first(&d);
    app.compose.draft = Some(d);
    if !inline {
        app.route = Route::Mail;
        app.close_thread();
    }
    Task::batch([t, kept, first])
}

// ── update ──────────────────────────────────────────────────────────────

pub fn update(app: &mut MailApp, m: Msg) -> Task<Message> {
    match m {
        Msg::New => start(app, Start::default()),
        Msg::Launch(Ask::Compose {
            to,
            cc,
            bcc,
            subject,
            body,
        }) => start(
            app,
            Start {
                to: as_people(&to),
                cc: as_people(&cc),
                bcc: as_people(&bcc),
                subject,
                text: body,
                ..Start::default()
            },
        ),
        Msg::Launch(Ask::Open { .. }) => Task::none(),
        Msg::Reply(id, mode) => reply(app, &id, mode),
        Msg::Continue(id) => resume(app, &id),
        Msg::DropDraft(id) => {
            store::forget(&mut app.compose.drafts, &id);
            persist(app)
        }
        Msg::From(account) => {
            let (old, new) = match &app.compose.draft {
                Some(d) if d.account != account => {
                    (signature_for(app, &d.account), signature_for(app, &account))
                }
                _ => return Task::none(),
            };
            let Some(d) = app.compose.draft.as_mut() else {
                return Task::none();
            };
            d.leave_fields(None);
            let text = format::unix(swap_signature(&d.text, &old, &new));
            d.marks.moved(&d.text, &text);
            d.retext(text);
            d.account = account;
            save_soon(app)
        }
        Msg::Field(w, fm) => field(app, w, fm),
        Msg::ShowCc => {
            if let Some(d) = app.compose.draft.as_mut() {
                d.leave_fields(None);
                d.show_cc = true;
            }
            Task::none()
        }
        Msg::Subject(q) => {
            let Some(d) = app.compose.draft.as_mut() else {
                return Task::none();
            };
            d.leave_fields(None);
            d.subject = q.0;
            save_soon(app)
        }
        Msg::Body(Typed(action)) => {
            let Some(d) = app.compose.draft.as_mut() else {
                return Task::none();
            };
            d.leave_fields(None);
            if d.act(action) {
                save_soon(app)
            } else {
                Task::none()
            }
        }
        Msg::Format(f) => format::formatted(app, f),
        Msg::Link(m) => format::link(app, m),
        Msg::Attach => {
            let Some(d) = app.compose.draft.as_mut() else {
                return Task::none();
            };
            d.leave_fields(None);
            let id = d.id.clone();
            if app.demo.is_some() {
                // the demo has no file picker: devmock.js' two files
                let picked = vec![
                    PathBuf::from("/home/you/sketch-v3.pdf"),
                    PathBuf::from("/home/you/garden.jpg"),
                ];
                return Task::done(Message::Compose(Msg::Picked(id, Some(Paths(picked)))));
            }
            let req = ewe::dialog::OpenRequest::new("Attach files").multiple(true);
            ewe::dialog::open_file(req)
                .map(move |p| Message::Compose(Msg::Picked(id.clone(), p.map(Paths))))
        }
        Msg::Picked(_, None) => Task::none(),
        Msg::Picked(id, Some(Paths(paths))) => offer(app, id, "attach_offer", paths),
        Msg::Offered(id, r) => match r {
            Ok(files) => {
                let Some(d) = app.compose.draft.as_mut().filter(|d| d.id == id) else {
                    return Task::none();
                };
                d.attachments.extend(files);
                save_soon(app)
            }
            Err(e) => {
                fail(app, &e.0, "Couldn’t attach that.");
                Task::none()
            }
        },
        Msg::RemoveFile(i) => {
            let Some(d) = app.compose.draft.as_mut() else {
                return Task::none();
            };
            if i < d.attachments.len() {
                d.attachments.remove(i);
            }
            save_soon(app)
        }
        Msg::Drop(Dropped(e)) => dropped(app, e),
        Msg::Send | Msg::CtrlEnter => send(app),
        Msg::Undo(id) => {
            let Some(i) = app.compose.outbox.iter().position(|h| h.id == id) else {
                return Task::none();
            };
            let held = app.compose.outbox.remove(i);
            restore(app, held.compose)
        }
        Msg::Flush(id) => flush(app, &id),
        Msg::Sent(id, r) => sent(app, &id, r),
        Msg::Reopen(id) => {
            let Some(i) = app.compose.failed.iter().position(|d| d.id == id) else {
                return resume(app, &id);
            };
            let d = app.compose.failed.remove(i);
            restore(app, d)
        }
        Msg::Discard => {
            let Some(d) = app.compose.draft.as_mut() else {
                return Task::none();
            };
            if d.asks_before_discard() {
                d.confirm = true;
                Task::none()
            } else {
                discard(app, true)
            }
        }
        Msg::ConfirmDiscard => discard(app, false),
        Msg::KeepWriting => {
            if let Some(d) = app.compose.draft.as_mut() {
                d.confirm = false;
            }
            Task::none()
        }
        Msg::Escape => match &app.compose.draft {
            Some(d) if !d.keepable() => discard(app, true),
            Some(d) if d.inline => park(app, false),
            _ => Task::none(),
        },
        Msg::Park => park(app, false),
        Msg::ParkAny => {
            let (gone, t) = discard_if_empty(app);
            if gone {
                return t;
            }
            Task::batch([t, park(app, true)])
        }
        Msg::Load => load(app),
        Msg::Loaded(l) => {
            // what was kept before the file was read stays first
            let mine = std::mem::take(&mut app.compose.drafts);
            let mut list = l.drafts;
            let fresh = !mine.is_empty();
            for d in mine.into_iter().rev() {
                store::keep(&mut list, d);
            }
            app.compose.drafts = list;
            if fresh { persist(app) } else { Task::none() }
        }
        Msg::SaveSoon(seq) if seq == app.compose.save_seq => keep_now(app),
        Msg::SaveSoon(_) | Msg::Written => Task::none(),
        Msg::SuggestPaused(w, seq) => {
            let Some(d) = &app.compose.draft else {
                return Task::none();
            };
            let f = d.field(w);
            if f.seq != seq {
                return Task::none();
            }
            let q = f.text.trim().to_string();
            if q.is_empty() {
                return Task::none();
            }
            ask(
                app,
                move |api| async move { api.suggest(&q).await },
                move |r| Message::Compose(Msg::Suggested(w, seq, r.map_err(Quiet))),
            )
        }
        Msg::Suggested(w, seq, r) => {
            let Some(d) = app.compose.draft.as_mut() else {
                return Task::none();
            };
            if d.field(w).seq != seq {
                return Task::none();
            }
            let list: Vec<Person> = r
                .unwrap_or_default()
                .into_iter()
                .filter(|p| !d.has(w, &p.email))
                .take(8)
                .collect();
            let f = &mut d.fields[w.at()];
            f.open = !list.is_empty();
            f.options = list;
            f.at = 0;
            Task::none()
        }
    }
}

/// A new message in the pane (the page's `startCompose`).
fn start(app: &mut MailApp, s: Start) -> Task<Message> {
    if senders(app).is_empty() && !app.accounts.is_empty() {
        say(
            app,
            "No account can send right now.",
            Tone::Warning,
            None,
            None,
        );
        return Task::none();
    }
    let (clear, t) = make_room(app);
    if !clear {
        return t;
    }
    app.route = Route::Mail;
    let d = make(app, s);
    let first = focus_first(&d);
    app.compose.draft = Some(d);
    app.close_thread();
    Task::batch([t, first, save_soon(app)])
}

/// Reply, reply all or forward, under the thread (the page's `replyTo`).
fn reply(app: &mut MailApp, id: &str, mode: Mode) -> Task<Message> {
    let Some(m) = app
        .open
        .as_ref()
        .and_then(|o| o.messages.iter().find(|m| m.id == id))
        .cloned()
    else {
        return Task::none();
    };
    if senders(app).is_empty() {
        say(
            app,
            "No account can send right now.",
            Tone::Warning,
            None,
            None,
        );
        return Task::none();
    }
    let (_, t) = discard_if_empty(app);
    let kept = park(app, true);
    let s = reply_start(app, &m, mode);
    let d = make(app, s);
    app.compose.draft = Some(d);
    let scroll = ewe::iced::widget::operation::snap_to_end(Id::new(crate::view::reader::CONV));
    Task::batch([t, kept, focus(BODY), scroll, save_soon(app)])
}

fn reply_start(app: &MailApp, m: &Mail, mode: Mode) -> Start {
    let mine = app.my_emails();
    let (to, cc) = match mode {
        Mode::ReplyAll => reply_all_recipients(m, &mine),
        Mode::Forward => (vec![], vec![]),
        _ => reply_recipients(m, &mine),
    };
    let offset = offset_at(app, m.date);
    let forward = mode == Mode::Forward;
    Start {
        mode: Some(mode),
        account: Some(default_sender(app, Some(&m.account))),
        to,
        cc,
        subject: if forward {
            forward_subject(&m.subject)
        } else {
            reply_subject(&m.subject)
        },
        text: if forward {
            forward_body(m, offset)
        } else {
            reply_body(m, offset)
        },
        reply: Some(ReplyRef {
            account: m.account.clone(),
            folder: m.folder.clone(),
            id: m.id.clone(),
        }),
        forward,
        ..Start::default()
    }
}

/// A kept draft back in the pane (the page's `continueDraft`).
fn resume(app: &mut MailApp, id: &str) -> Task<Message> {
    let Some(s) = app.compose.drafts.iter().find(|d| d.id == id).cloned() else {
        return Task::none();
    };
    if app.compose.draft.as_ref().is_some_and(|d| d.id == id) {
        return Task::none();
    }
    let (gone, t) = discard_if_empty(app);
    if !gone {
        say(
            app,
            "Finish or discard the message you’re writing first.",
            Tone::Warning,
            None,
            None,
        );
        return t;
    }
    app.route = Route::Mail;
    let account = default_sender(app, Some(&s.account));
    let lost = s.attachments.len();
    let mut d = make(
        app,
        Start {
            id: Some(s.id),
            mode: Some(s.mode),
            account: Some(account),
            to: s.to,
            cc: s.cc,
            bcc: s.bcc,
            subject: s.subject,
            text: s.text,
            marks: s.marks,
            reply: s.reply,
            forward: s.forward,
            restored: true,
        },
    );
    // its thread may be gone: it stands on its own in the pane
    d.inline = false;
    if lost > 0 {
        let said = if lost == 1 {
            "An attachment didn’t survive the restart. Add it again.".to_string()
        } else {
            format!("{lost} attachments didn’t survive the restart. Add them again.")
        };
        say(app, said, Tone::Warning, None, None);
    }
    app.close_thread();
    let first = focus_first(&d);
    app.compose.draft = Some(d);
    Task::batch([t, first])
}

fn field(app: &mut MailApp, w: Which, fm: FieldMsg) -> Task<Message> {
    let seq = app.compose.next();
    let Some(d) = app.compose.draft.as_mut() else {
        return Task::none();
    };
    d.leave_fields(Some(w));
    match fm {
        FieldMsg::Input(Quiet(text)) => {
            // only the newest typing's suggestions land
            d.fields[w.at()].seq = seq;
            d.fields[w.at()].text = text.clone();
            // a comma or a semicolon ends an address
            if (text.ends_with(',') || text.ends_with(';')) && !parse_addresses(&text).is_empty() {
                d.commit(w);
                return save_soon(app);
            }
            let f = &mut d.fields[w.at()];
            if text.trim().is_empty() {
                f.options.clear();
                f.open = false;
                return Task::none();
            }
            f.seq = seq;
            after(SUGGEST_PAUSE, Msg::SuggestPaused(w, seq))
        }
        FieldMsg::Key(k) => {
            let f = &mut d.fields[w.at()];
            let n = f.options.len();
            match k {
                FieldKey::Down if f.open && n > 0 => {
                    f.at = (f.at + 1) % n;
                    Task::none()
                }
                FieldKey::Up if f.open && n > 0 => {
                    f.at = (f.at + n - 1) % n;
                    Task::none()
                }
                FieldKey::Down | FieldKey::Up => Task::none(),
                FieldKey::Enter => {
                    if f.open && f.at < n {
                        let at = f.at;
                        return pick(app, w, at);
                    }
                    if !f.text.trim().is_empty() && d.commit(w) {
                        return save_soon(app);
                    }
                    Task::none()
                }
                FieldKey::Tab => {
                    if !f.text.trim().is_empty() && d.commit(w) {
                        return save_soon(app);
                    }
                    d.fields[w.at()].open = false;
                    ewe::iced::widget::operation::focus_next()
                }
                FieldKey::Escape => {
                    if f.open || !f.text.is_empty() {
                        f.open = false;
                        f.text.clear();
                        f.options.clear();
                        Task::none()
                    } else {
                        update(app, Msg::Discard)
                    }
                }
                FieldKey::Backspace => {
                    if !f.text.is_empty() {
                        return Task::none();
                    }
                    let Some(last) = d.people_mut(w).pop() else {
                        return Task::none();
                    };
                    d.fields[w.at()].text = format_person(&last);
                    save_soon(app)
                }
                FieldKey::Space => {
                    if d.commit(w) {
                        return save_soon(app);
                    }
                    Task::none()
                }
            }
        }
        FieldMsg::Remove(i) => {
            let list = d.people_mut(w);
            if i < list.len() {
                list.remove(i);
            }
            save_soon(app)
        }
        FieldMsg::Pick(i) => pick(app, w, i),
        FieldMsg::Hover(i) => {
            d.fields[w.at()].at = i;
            Task::none()
        }
    }
}

/// A suggestion chosen: its chip, the box empty, the caret back in it.
fn pick(app: &mut MailApp, w: Which, i: usize) -> Task<Message> {
    let Some(d) = app.compose.draft.as_mut() else {
        return Task::none();
    };
    let Some(p) = d.fields[w.at()].options.get(i).cloned() else {
        return Task::none();
    };
    d.add(w, vec![p]);
    let f = &mut d.fields[w.at()];
    f.seq = 0;
    f.text.clear();
    f.options.clear();
    f.open = false;
    Task::batch([focus(w.id()), save_soon(app)])
}

/// Files for the draft `id`: picked (`attach_offer`) or dropped
/// (`attach_dropped`) → tokens.
fn offer(app: &mut MailApp, id: String, cmd: &'static str, paths: Vec<PathBuf>) -> Task<Message> {
    if paths.is_empty() {
        return Task::none();
    }
    let list: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    ask(
        app,
        move |api| async move { api.invoke(cmd, json!({ "paths": list })).await },
        move |r| {
            let r = r.and_then(read_files).map_err(Quiet);
            Message::Compose(Msg::Offered(id.clone(), r))
        },
    )
}

/// A drag over the window: taken (as a copy) while a message is written,
/// refused otherwise; dropped, its files are attached.
fn dropped(app: &mut MailApp, e: ewe::transfer::DropEvent) -> Task<Message> {
    use ewe::transfer::{Action, DropEvent, Response};
    match e {
        DropEvent::Enter { .. } | DropEvent::Motion { .. } => {
            let on = app.compose.draft.is_some();
            if on != app.compose.dropping || matches!(e, DropEvent::Enter { .. }) {
                ewe::transfer::respond(if on {
                    Response::accept(Action::Copy)
                } else {
                    Response::reject()
                });
            }
            app.compose.dropping = on;
            Task::none()
        }
        DropEvent::Leave { .. } => {
            app.compose.dropping = false;
            Task::none()
        }
        DropEvent::Drop { payload, .. } => {
            let was = std::mem::take(&mut app.compose.dropping);
            let Some(id) = app.compose.draft.as_ref().map(|d| d.id.clone()) else {
                return Task::none();
            };
            if !was || payload.paths.is_empty() {
                return Task::none();
            }
            offer(app, id, "attach_dropped", payload.paths)
        }
    }
}

/// Send: held for [`UNDO_SEND`] with Undo, then handed to the back end.
fn send(app: &mut MailApp) -> Task<Message> {
    let Some(d) = app.compose.draft.as_mut() else {
        return Task::none();
    };
    if d.confirm {
        return Task::none();
    }
    d.leave_fields(None);
    if let Some(p) = send_problem(app, app.compose.draft.as_ref().expect("a draft")) {
        say(app, p, Tone::Warning, None, None);
        return Task::none();
    }
    let Some(d) = app.compose.draft.take() else {
        return Task::none();
    };
    app.compose.save_seq += 1;
    app.compose.dropping = false;
    // kept until it went: a failed send or a close mid-way loses nothing
    let at = now(app);
    store::keep(&mut app.compose.drafts, d.saved(at));
    let who = match d.to.first() {
        Some(p) if d.to.len() > 1 => format!("{} and {} more", short_name(p), d.to.len() - 1),
        Some(p) => full_name(p),
        None => "them".into(),
    };
    let id = d.id.clone();
    app.compose.outbox.push(Held {
        id: id.clone(),
        send: d.outgoing(),
        compose: d,
    });
    say(
        app,
        format!("Sending to **{who}**"),
        Tone::Info,
        Some(("Undo", Msg::Undo(id.clone()))),
        Some(UNDO_SEND),
    );
    Task::batch([persist(app), after(UNDO_SEND, Msg::Flush(id))])
}

/// Undo's time is up: the back end sends it. The send starts on the
/// engine's runtime at once (not when the window's executor first polls the
/// task), so a close right after it still finds it out and waits for it.
fn flush(app: &mut MailApp, id: &str) -> Task<Message> {
    let Some(i) = app.compose.outbox.iter().position(|h| h.id == id) else {
        return Task::none();
    };
    let Some(api) = app.api.clone() else {
        return Task::none();
    };
    let held = app.compose.outbox.remove(i);
    let mut guard = app.compose.inflight.start();
    guard.id = held.id.clone();
    let draft = held.send.clone();
    let id = held.id.clone();
    app.compose.sending.push(held);
    let out = mail_core::rt::spawn(async move {
        let r = api
            .invoke("send", json!({ "draft": draft }))
            .await
            .map(|_| ());
        guard.ok = r.is_ok();
        drop(guard);
        r
    });
    Task::perform(
        async move {
            out.await
                .unwrap_or_else(|_| Err("The mail engine stopped.".to_string()))
        },
        move |r| Message::Compose(Msg::Sent(id.clone(), r.map_err(Quiet))),
    )
}

fn sent(app: &mut MailApp, id: &str, r: Result<(), Quiet>) -> Task<Message> {
    let held = app
        .compose
        .sending
        .iter()
        .position(|h| h.id == id)
        .map(|i| app.compose.sending.remove(i));
    match r {
        Ok(()) => {
            store::forget(&mut app.compose.drafts, id);
            persist(app)
        }
        Err(e) => {
            let Some(held) = held else {
                return Task::none();
            };
            let at = now(app);
            store::keep(&mut app.compose.drafts, held.compose.saved(at));
            app.compose.failed.retain(|d| d.id != id);
            app.compose.failed.push(held.compose);
            let why = e.0.trim().trim_end_matches('.').to_string();
            say(
                app,
                format!("Couldn’t send: {why}."),
                Tone::Danger,
                Some(("Edit", Msg::Reopen(id.to_string()))),
                None,
            );
            persist(app)
        }
    }
}

/// The window started: the kept drafts (and 0.1.0's, the first time). The
/// real window keeps them in its state file; the demo in memory.
fn load(app: &mut MailApp) -> Task<Message> {
    if app.compose.store.is_none() && app.demo.is_none() {
        app.compose.store = Some(Store::real(<MailApp as ewe::app::App>::ID));
    }
    let Some(store) = app.compose.store.clone() else {
        return Task::none();
    };
    Task::perform(
        mail_core::rt::run(async move {
            tokio::task::spawn_blocking(move || store.load())
                .await
                .unwrap_or_default()
        }),
        |l| Message::Compose(Msg::Loaded(l)),
    )
}

// ── the window's keys, drops and close ──────────────────────────────────

/// Drags over the window, and Ctrl+Enter outside the form's fields while a
/// message is written.
pub fn subscription(app: &MailApp) -> Subscription<Message> {
    let drops = ewe::transfer::drops().map(|e| Message::Compose(Msg::Drop(Dropped(e))));
    if app.compose.draft.is_none() {
        return drops;
    }
    use ewe::iced::keyboard::{self, Key as K, key::Named};
    let keys = ewe::iced::event::listen_with(|e, status, _| match e {
        ewe::iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: K::Named(Named::Enter),
            modifiers,
            ..
        }) if modifiers.control()
            && !modifiers.shift()
            && !modifiers.alt()
            && status == ewe::iced::event::Status::Ignored =>
        {
            Some(Message::Compose(Msg::CtrlEnter))
        }
        _ => None,
    });
    Subscription::batch([drops, keys])
}

/// The window closed: what is held for Undo goes now, and the sends already
/// out are waited for (the page held the close the same way: `flushAll`).
/// A message that could not go stays a draft for the next start. Blocking:
/// the window is gone, the process stays until this returns.
pub fn closing(app: &mut MailApp) {
    let held: Vec<Held> = std::mem::take(&mut app.compose.outbox);
    let inflight = app.compose.inflight.clone();
    if held.is_empty() && inflight.count() == 0 {
        return;
    }
    let api = app.api.clone();
    let store = app.compose.store.clone();
    let mut drafts = app.compose.drafts.clone();
    let now = now(app);
    // a thread of its own: no runtime may be entered on this one
    let worker = std::thread::spawn(move || {
        for h in held {
            let ok = match &api {
                Some(api) => {
                    let api = api.clone();
                    let draft = h.send.clone();
                    mail_core::rt::block_on(async move {
                        tokio::time::timeout(
                            CLOSE_WAIT,
                            api.invoke("send", json!({ "draft": draft })),
                        )
                        .await
                        .is_ok_and(|r| r.is_ok())
                    })
                }
                None => false,
            };
            if ok {
                store::forget(&mut drafts, &h.id);
                // written at once: a kill before the next send ends must not
                // leave this one as unsent (sent twice at the next start)
                if let Some(store) = &store {
                    store.write(u64::MAX, &drafts);
                }
            } else {
                store::keep(&mut drafts, h.compose.saved(now));
            }
        }
        let until = std::time::Instant::now() + CLOSE_WAIT;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            let (ended, out) = inflight.wait_any(left);
            let mut sent = false;
            for (id, ok) in ended {
                if ok {
                    store::forget(&mut drafts, &id);
                    sent = true;
                }
            }
            if sent && let Some(store) = &store {
                store.write(u64::MAX, &drafts);
            }
            if out == 0 || left.is_zero() {
                break;
            }
        }
        if let Some(store) = store {
            store.write(u64::MAX, &drafts);
        }
        drafts
    });
    if let Ok(list) = worker.join() {
        app.compose.drafts = list;
    }
}
