//! Find in a message, select and copy its text (docs/MAIL-LIBEWE.md, "Phase
//! 2: the split", the find slice). 0.1.0 had none of its own: WebKit let the
//! person select and copy in the sandboxed frame (`allow-same-origin`) and in
//! the plain text, and had no find bar. The list's search (`/`, the query of
//! `conversations`, its words lit in the rows) is phase 1's (view/list.rs).
//!
//! - **Find** (Ctrl+F with a conversation open; with none, the list's
//!   search): a bar under the conversation's header — the text, "n of m",
//!   previous / next (Shift+Enter / Enter, F3 / Shift+F3, Ctrl+G /
//!   Ctrl+Shift+G), close (Esc). It finds in every open message's body, case
//!   folded, as one phrase: an HTML body asks its live document on the
//!   painter's thread ([`crate::body::text::find`]: each match's boxes over
//!   the tiles), a plain text is searched here ([`matches`]). The current
//!   match is scrolled into view ([`Reveal`]).
//! - **Select**: press and drag, double click for a word, triple click for a
//!   paragraph, Shift+click to extend — in an HTML body by its live document
//!   (the selection drawn over the tiles), in a plain text by
//!   [`plain`]'s widget. One selection at a time in the conversation.
//! - **Copy** (Ctrl+C): the selection's text through the clipboard (mail
//!   text is not a secret: ordinary copy). From an HTML body: inline
//!   elements run on, a tab between the cells of a row, a new line between
//!   blocks.
//!
//! Every answer from the painter carries its paint's generation and a
//! sequence (the find's, the selection's): a late one never lands on a body
//! painted again or a newer question.

pub mod plain;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;

use ewe::iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use ewe::iced::font::Weight;
use ewe::iced::keyboard::{self, Key as IcedKey, key::Named};
use ewe::iced::widget::{Id, column, container, row};
use ewe::iced::{Alignment, Length, Padding, Rectangle, Subscription, Task, Vector, event};
use ewe::prelude::*;
use ewe::theme::Text as TextClass;
use ewe::widget::search_field;

use crate::app::{BodyMsg, MailApp, Message, Quiet};
use crate::body::text::{Rect, SelectOp};
use crate::body::worker::{self, Answer, Ask};
use crate::body::{self, Marks};
use crate::view::{Look, icon_btn, line};

/// The find field's id (Ctrl+F focuses it).
pub const FIELD: &str = "mail-find";

/// Where a body sits in the conversation (the find scrolls to its matches).
pub fn body_id(message: &str) -> Id {
    Id::from(format!("mail-body-{message}"))
}

/// What a person does with the find bar and the bodies' text.
#[derive(Debug, Clone)]
pub enum Msg {
    /// Ctrl+F.
    Open,
    Close,
    Query(Quiet),
    Next,
    Previous,
    /// Ctrl+C.
    Copy,
    /// A plain text's selection step (message id, byte offsets in its text).
    Plain(String, PlainOp),
    /// Select in message `id` from the start of the n-th match of one text
    /// to the end of the m-th match of another (the current match when the
    /// bar closes; scenes and tests).
    SelectText(String, (Quiet, usize), (Quiet, usize)),
}

/// A selection step in a plain text (byte offsets in the message's text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlainOp {
    /// A press: a caret (1), the word (2), the paragraph (3).
    Start(usize, u8),
    /// Shift+press.
    Extend(usize),
    Drag(usize),
}

/// Who holds the conversation's one selection.
#[derive(Clone, PartialEq, Eq)]
pub enum Sel {
    /// An HTML body (its live document holds the ends).
    Html(String),
    /// A plain text: its anchor and focus (byte offsets).
    Plain {
        id: String,
        anchor: usize,
        focus: usize,
    },
}

impl std::fmt::Debug for Sel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Sel::Html(_) => write!(f, "Html"),
            Sel::Plain { anchor, focus, .. } => write!(f, "Plain({anchor}..{focus})"),
        }
    }
}

/// A plain text's matches: (the find's sequence, the byte ranges).
type PlainFound = (u64, Vec<Range<usize>>);

/// The find bar and the selection.
#[derive(Default)]
pub struct State {
    pub open: bool,
    pub query: String,
    /// The conversation it was opened on (a find never follows to another).
    pub thread: Option<String>,
    /// Bumped by every query: a body's matches count only for the newest.
    pub seq: u64,
    /// The current match, in the conversation's order.
    pub current: usize,
    /// The first matches of a new query are scrolled to once every body has
    /// answered.
    reveal_pending: bool,
    /// The selection.
    pub sel: Option<Sel>,
    /// Plain texts' matches (message id → (seq, matches)), made when first
    /// needed.
    plain: RefCell<HashMap<String, PlainFound>>,
}

impl std::fmt::Debug for State {
    // the query is the person's: its length only
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Find")
            .field("open", &self.open)
            .field("query", &self.query.chars().count())
            .field("seq", &self.seq)
            .field("current", &self.current)
            .field("sel", &self.sel)
            .finish_non_exhaustive()
    }
}

// ── matching (pure) ─────────────────────────────────────────────────────

/// `text` folded for a find (lower case), with each folded byte's place in
/// the original.
fn fold(text: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut at = Vec::with_capacity(text.len() + 1);
    for (i, c) in text.char_indices() {
        for l in c.to_lowercase() {
            let n = l.len_utf8();
            out.push(l);
            at.extend(std::iter::repeat_n(i, n));
        }
    }
    at.push(text.len());
    (out, at)
}

/// Every place `query` is in `text` as a phrase, case folded, not
/// overlapping, in order (byte ranges of `text`). An empty or blank query
/// finds nothing.
pub fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.trim().is_empty() || text.is_empty() {
        return Vec::new();
    }
    let (q, _) = fold(query);
    let (t, at) = fold(text);
    t.match_indices(&q)
        .map(|(i, m)| {
            let start = at[i];
            let end = at[i + m.len()];
            // a fold that grew a letter (İ → i̇) ends inside it: take it whole
            let end = if end <= start {
                start + text[start..].chars().next().map_or(0, char::len_utf8)
            } else {
                end
            };
            start..end
        })
        .collect()
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The word around byte `at` of `text` (a double click): letters, digits and
/// `_`, with an apostrophe inside a word (don't, l’eau); on a space the run of
/// spaces, on anything else that one character.
pub fn word_at(text: &str, at: usize) -> (usize, usize) {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    // the character under the press: the one starting at `at`, or before it
    // at the end of the text
    let here = text[at..]
        .chars()
        .next()
        .or_else(|| text[..at].chars().next_back());
    let Some(c) = here else {
        return (at, at);
    };
    if at == text.len() {
        at -= c.len_utf8();
    }
    let joins =
        |a: Option<char>, b: Option<char>| a.is_some_and(word_char) && b.is_some_and(word_char);
    let class = |x: char| -> u8 {
        if word_char(x) {
            0
        } else if x.is_whitespace() {
            1
        } else {
            2
        }
    };
    let k = class(c);
    if k == 2
        && !(matches!(c, '\'' | '’')
            && joins(
                text[..at].chars().next_back(),
                text[at + c.len_utf8()..].chars().next(),
            ))
    {
        return (at, at + c.len_utf8());
    }
    let same = |x: char, before: Option<char>, after: Option<char>| {
        let kx = class(x);
        kx == k || (k == 0 && matches!(x, '\'' | '’') && joins(before, after))
    };
    let mut start = at;
    while let Some(p) = text[..start].chars().next_back() {
        let before = text[..start - p.len_utf8()].chars().next_back();
        let after = text[start..].chars().next();
        if !same(p, before, after) {
            break;
        }
        start -= p.len_utf8();
    }
    let mut end = at;
    while let Some(n) = text[end..].chars().next() {
        let before = text[..end].chars().next_back();
        let after = text[end + n.len_utf8()..].chars().next();
        if !same(n, before, after) {
            break;
        }
        end += n.len_utf8();
    }
    (start, end)
}

/// The paragraph (line) around byte `at` (a triple click in plain text).
pub fn line_at(text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    (start, end)
}

// ── the state ───────────────────────────────────────────────────────────

impl State {
    /// The bar is up on the open conversation.
    pub fn shown(&self, app: &MailApp) -> bool {
        self.open && app.open.as_ref().map(|o| &o.key) == self.thread.as_ref()
    }

    /// A plain text's matches for the current query.
    fn plain_matches(&self, id: &str, text: &str) -> Vec<Range<usize>> {
        let mut cache = self.plain.borrow_mut();
        if let Some((seq, m)) = cache.get(id)
            && *seq == self.seq
        {
            return m.clone();
        }
        let m = matches(text, &self.query);
        cache.insert(id.to_string(), (self.seq, m.clone()));
        m
    }
}

/// One open message's matches, as the find counts them.
enum Found<'a> {
    Html(&'a [Vec<Rect>]),
    Plain(Vec<Range<usize>>),
    /// Its body has not answered this query yet.
    Waiting,
}

impl Found<'_> {
    fn len(&self) -> usize {
        match self {
            Found::Html(m) => m.len(),
            Found::Plain(m) => m.len(),
            Found::Waiting => 0,
        }
    }
}

/// Every open (expanded) message's matches, in the conversation's order.
fn all(app: &MailApp) -> Vec<(String, Found<'_>)> {
    let f = &app.find;
    let mut out = Vec::new();
    if !f.shown(app) || f.query.trim().is_empty() {
        return out;
    }
    let Some(o) = &app.open else { return out };
    let n = o.messages.len();
    for (i, m) in o.messages.iter().enumerate() {
        if !app.is_expanded(m, i, n) {
            continue;
        }
        let found = if app.shows_html(m) {
            match app.bodies.get(&m.id).and_then(|b| b.found.as_ref()) {
                Some((seq, hits)) if *seq == f.seq => Found::Html(hits),
                _ => Found::Waiting,
            }
        } else {
            Found::Plain(f.plain_matches(&m.id, plain::shown_text(m)))
        };
        out.push((m.id.clone(), found));
    }
    out
}

/// (the current match's place, how many) — the bar's "n of m".
pub fn count(app: &MailApp) -> (usize, usize) {
    let total: usize = all(app).iter().map(|(_, f)| f.len()).sum();
    (app.find.current.min(total.saturating_sub(1)), total)
}

/// The matches to draw on an HTML body.
pub fn marks<'a>(app: &'a MailApp, id: &str) -> Marks<'a> {
    let f = &app.find;
    if !f.shown(app) {
        return Marks::default();
    }
    let Some(b) = app.bodies.get(id) else {
        return Marks::default();
    };
    match &b.found {
        Some((seq, hits)) if *seq == f.seq => Marks {
            found: hits,
            current: current_in(app, id),
        },
        _ => Marks::default(),
    }
}

/// The plain text's matches and which one is current.
pub fn plain_marks(app: &MailApp, id: &str, text: &str) -> (Vec<Range<usize>>, Option<usize>) {
    let f = &app.find;
    if !f.shown(app) || f.query.trim().is_empty() {
        return (Vec::new(), None);
    }
    (f.plain_matches(id, text), current_in(app, id))
}

/// The plain text's selection (start, end).
pub fn plain_selection(app: &MailApp, id: &str) -> Option<(usize, usize)> {
    match &app.find.sel {
        Some(Sel::Plain {
            id: i,
            anchor,
            focus,
        }) if i == id && anchor != focus => Some(((*anchor).min(*focus), (*anchor).max(*focus))),
        _ => None,
    }
}

/// The current match's index within message `id`, if it is there.
fn current_in(app: &MailApp, id: &str) -> Option<usize> {
    let (cur, total) = count(app);
    if total == 0 {
        return None;
    }
    let mut seen = 0;
    for (mid, f) in all(app) {
        let n = f.len();
        if cur < seen + n {
            return (mid == id).then_some(cur - seen);
        }
        seen += n;
    }
    None
}

/// Where the current match is: (message id, what to scroll to).
fn current_target(app: &MailApp) -> Option<Target> {
    let (cur, total) = count(app);
    if total == 0 {
        return None;
    }
    let mut seen = 0;
    for (id, f) in all(app) {
        let n = f.len();
        if cur < seen + n {
            let k = cur - seen;
            return match f {
                Found::Html(hits) => {
                    let r = hits.get(k)?;
                    let top = r.iter().map(|x| x.y).fold(f32::MAX, f32::min);
                    let bottom = r.iter().map(Rect::bottom).fold(0.0, f32::max);
                    Some(Target::Box {
                        body: body_id(&id),
                        top,
                        bottom,
                    })
                }
                Found::Plain(m) => Some(Target::Text {
                    body: body_id(&id),
                    range: m.get(k)?.clone(),
                }),
                Found::Waiting => None,
            };
        }
        seen += n;
    }
    None
}

/// The current match: (message id, the query, its index in that message).
fn current_match(app: &MailApp) -> Option<(String, String, usize)> {
    let (cur, total) = count(app);
    if total == 0 {
        return None;
    }
    let mut seen = 0;
    for (id, f) in all(app) {
        let n = f.len();
        if cur < seen + n {
            return Some((id, app.find.query.clone(), cur - seen));
        }
        seen += n;
    }
    None
}

// ── update ──────────────────────────────────────────────────────────────

/// Ask every live HTML body of the conversation for the query's matches.
fn ask_all(app: &mut MailApp) -> Task<Message> {
    let q = app.find.query.clone();
    let seq = app.find.seq;
    let mut tasks = Vec::new();
    let ids: Vec<String> = app.bodies.keys().cloned().collect();
    for id in ids {
        tasks.push(ask_one(app, &id, &q, seq));
    }
    Task::batch(tasks)
}

fn ask_one(app: &mut MailApp, id: &str, q: &str, seq: u64) -> Task<Message> {
    let Some(b) = app.bodies.get_mut(id) else {
        return Task::none();
    };
    if b.generation == 0 || b.tiles.is_empty() {
        return Task::none();
    }
    if q.trim().is_empty() {
        b.found = Some((seq, Vec::new()));
        return Task::none();
    }
    let generation = b.generation;
    let key = id.to_string();
    let q = q.to_string();
    Task::perform(worker::ask(generation, Ask::Find(q)), move |a| match a {
        Some(a) => Message::Body(key.clone(), BodyMsg::Answer(generation, seq, a)),
        None => Message::Nothing,
    })
}

/// A body's new layout is on screen: its matches are asked again (the old
/// boxes went with the old layout).
pub fn body_shown(app: &mut MailApp, id: &str) -> Task<Message> {
    if !app.find.shown(app) || app.find.query.trim().is_empty() {
        return Task::none();
    }
    if app.find.sel == Some(Sel::Html(id.to_string())) {
        app.find.sel = None;
    }
    let (q, seq) = (app.find.query.clone(), app.find.seq);
    ask_one(app, id, &q, seq)
}

/// A body is shown as its text from now on: its HTML selection goes, and
/// the find counts it as text.
pub fn body_failed(app: &mut MailApp, id: &str) -> Task<Message> {
    if app.find.sel == Some(Sel::Html(id.to_string())) {
        app.find.sel = None;
    }
    reveal_if_ready(app)
}

/// Scroll to the current match when every body has answered.
fn reveal_if_ready(app: &mut MailApp) -> Task<Message> {
    if !app.find.reveal_pending {
        return Task::none();
    }
    if all(app).iter().any(|(_, f)| matches!(f, Found::Waiting)) {
        return Task::none();
    }
    app.find.reveal_pending = false;
    reveal(app)
}

fn reveal(app: &MailApp) -> Task<Message> {
    match current_target(app) {
        Some(t) => ewe::iced::advanced::widget::operate(Reveal::new(t)).then(|y| match y {
            Some(y) => ewe::iced::widget::operation::scroll_to(
                crate::view::reader::CONV,
                ewe::iced::widget::scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(y),
                },
            ),
            None => Task::none(),
        }),
        None => Task::none(),
    }
}

/// Clear every selection but `keep`'s (a new one starts there).
fn clear_selections(app: &mut MailApp, keep: Option<&str>) -> Task<Message> {
    let mut tasks = Vec::new();
    for (id, b) in app.bodies.iter_mut() {
        if Some(id.as_str()) == keep || b.selection.is_empty() {
            continue;
        }
        b.selection.clear();
        b.sel_seq += 1;
        if b.generation > 0 {
            let g = b.generation;
            tasks.push(Task::perform(
                worker::ask(g, Ask::Select(SelectOp::Clear)),
                |_| Message::Nothing,
            ));
        }
    }
    if matches!(&app.find.sel, Some(Sel::Plain { id, .. }) if Some(id.as_str()) != keep) {
        app.find.sel = None;
    }
    Task::batch(tasks)
}

/// A selection step in an HTML body (from its paper).
pub fn select(app: &mut MailApp, id: &str, op: SelectOp) -> Task<Message> {
    let press = matches!(
        op,
        SelectOp::Start(..) | SelectOp::Extend(..) | SelectOp::All
    );
    let clear = if press {
        clear_selections(app, Some(id))
    } else {
        Task::none()
    };
    let Some(b) = app.bodies.get_mut(id) else {
        return clear;
    };
    if b.generation == 0 {
        return clear;
    }
    if press {
        app.find.sel = Some(Sel::Html(id.to_string()));
    }
    b.sel_seq += 1;
    let (generation, seq) = (b.generation, b.sel_seq);
    let key = id.to_string();
    let ask = Task::perform(worker::ask(generation, Ask::Select(op)), move |a| match a {
        Some(a) => Message::Body(key.clone(), BodyMsg::Answer(generation, seq, a)),
        None => Message::Nothing,
    });
    Task::batch([clear, ask])
}

/// The painter's answer for an HTML body (`seq`: the selection's or the
/// find's, by the answer's kind).
pub fn answer(
    app: &mut MailApp,
    id: &str,
    generation: u64,
    seq: u64,
    answer: Answer,
) -> Task<Message> {
    let find_seq = app.find.seq;
    let Some(b) = app.bodies.get_mut(id) else {
        return Task::none();
    };
    if b.generation != generation {
        return Task::none();
    }
    match answer {
        Answer::Selection(rects) => {
            if seq == b.sel_seq {
                b.selection = rects;
            }
            Task::none()
        }
        Answer::Found(hits) => {
            if seq == find_seq {
                b.found = Some((seq, hits));
                return reveal_if_ready(app);
            }
            Task::none()
        }
        Answer::Gone => {
            // the painter let it go: lay it out again
            b.stage = body::Stage::Idle;
            app.paint_bodies()
        }
        Answer::Failed => {
            // the painter failed on it: its text from now on
            b.fail(body::Why::Broke);
            body_failed(app, id)
        }
        Answer::Text(_) => Task::none(),
    }
}

fn plain_text<'a>(app: &'a MailApp, id: &str) -> Option<&'a str> {
    app.open
        .as_ref()?
        .messages
        .iter()
        .find(|m| m.id == id && !app.shows_html(m))
        .map(plain::shown_text)
}

pub fn update(app: &mut MailApp, msg: Msg) -> Task<Message> {
    match msg {
        Msg::Open => {
            let Some(o) = &app.open else {
                // nothing open: Ctrl+F finds in the list
                return Task::done(Message::Key(crate::app::Key::Search));
            };
            if app.compose.in_pane() {
                return Task::none();
            }
            let again = app.find.thread.as_ref() != Some(&o.key) || !app.find.open;
            app.find.thread = Some(o.key.clone());
            app.find.open = true;
            let focus = Task::batch([
                ewe::iced::widget::operation::focus(Id::new(FIELD)),
                ewe::iced::widget::operation::select_all(Id::new(FIELD)),
            ]);
            if again && !app.find.query.trim().is_empty() {
                app.find.seq += 1;
                app.find.current = 0;
                app.find.reveal_pending = true;
                return Task::batch([focus, ask_all(app)]);
            }
            focus
        }
        Msg::Close => {
            // the current match becomes the selection (Ctrl+C copies it), as
            // in a browser
            let keep = current_match(app);
            app.find.open = false;
            app.find.reveal_pending = false;
            for b in app.bodies.values_mut() {
                b.found = None;
            }
            match keep {
                Some((id, q, k)) => update(
                    app,
                    Msg::SelectText(id, (q.clone().into(), k), (q.into(), k)),
                ),
                None => Task::none(),
            }
        }
        Msg::SelectText(id, (from, i), (to, j)) => {
            let Some(m) = app
                .open
                .as_ref()
                .and_then(|o| o.messages.iter().find(|m| m.id == id))
            else {
                return Task::none();
            };
            if !app.shows_html(m) {
                let text = plain::shown_text(m);
                let a = matches(text, &from.0).get(i).map(|r| r.start);
                let b = matches(text, &to.0).get(j).map(|r| r.end);
                let (Some(anchor), Some(focus)) = (a, b) else {
                    return Task::none();
                };
                let clear = clear_selections(app, None);
                app.find.sel = Some(Sel::Plain { id, anchor, focus });
                return clear;
            }
            let clear = clear_selections(app, Some(&id));
            let Some(b) = app.bodies.get_mut(&id).filter(|b| b.generation > 0) else {
                return clear;
            };
            b.sel_seq += 1;
            let (generation, seq) = (b.generation, b.sel_seq);
            app.find.sel = Some(Sel::Html(id.clone()));
            let ask = Task::perform(
                worker::ask(generation, Ask::SelectText((from.0, i), (to.0, j))),
                move |a| match a {
                    Some(a) => Message::Body(id.clone(), BodyMsg::Answer(generation, seq, a)),
                    None => Message::Nothing,
                },
            );
            Task::batch([clear, ask])
        }
        Msg::Query(q) => {
            app.find.query = q.0;
            app.find.seq += 1;
            app.find.current = 0;
            app.find.reveal_pending = true;
            let t = ask_all(app);
            Task::batch([t, reveal_if_ready(app)])
        }
        Msg::Next | Msg::Previous => {
            let (cur, total) = count(app);
            if total == 0 {
                return Task::none();
            }
            app.find.current = if matches!(msg, Msg::Next) {
                (cur + 1) % total
            } else {
                (cur + total - 1) % total
            };
            app.find.reveal_pending = false;
            reveal(app)
        }
        Msg::Copy => match app.find.sel.clone() {
            Some(Sel::Plain { id, anchor, focus }) => {
                let text = plain_text(app, &id)
                    .and_then(|t| t.get(anchor.min(focus)..anchor.max(focus)))
                    .filter(|t| !t.is_empty())
                    .map(str::to_string);
                match text {
                    Some(t) => ewe::iced::clipboard::write(t),
                    None => Task::none(),
                }
            }
            Some(Sel::Html(id)) => {
                let Some(g) = app.bodies.get(&id).map(|b| b.generation).filter(|g| *g > 0) else {
                    return Task::none();
                };
                Task::future(worker::ask(g, Ask::Copy)).then(|a| match a {
                    Some(Answer::Text(Some(t))) => ewe::iced::clipboard::write(t),
                    _ => Task::none(),
                })
            }
            None => Task::none(),
        },
        Msg::Plain(id, op) => {
            let Some(text) = plain_text(app, &id) else {
                return Task::none();
            };
            let len = text.len();
            let (anchor, focus) = match (op, &app.find.sel) {
                (PlainOp::Start(at, clicks), _) => match clicks {
                    0 | 1 => (at.min(len), at.min(len)),
                    2 => word_at(text, at),
                    _ => line_at(text, at),
                },
                (
                    PlainOp::Extend(at) | PlainOp::Drag(at),
                    Some(Sel::Plain {
                        id: i, anchor: a, ..
                    }),
                ) if *i == id => (*a, at.min(len)),
                (PlainOp::Drag(_), _) => return Task::none(),
                (PlainOp::Extend(at), _) => (at.min(len), at.min(len)),
            };
            let clear = if matches!(op, PlainOp::Drag(_)) {
                Task::none()
            } else {
                clear_selections(app, None)
            };
            app.find.sel = Some(Sel::Plain { id, anchor, focus });
            clear
        }
    }
}

// ── keys ────────────────────────────────────────────────────────────────

/// The find's keys: Ctrl+F, Ctrl+C (not while a field took it), F3 /
/// Shift+F3 and Ctrl+G / Ctrl+Shift+G.
pub fn key_for(key: &IcedKey, m: keyboard::Modifiers, captured: bool) -> Option<Msg> {
    if m.alt() || m.logo() {
        return None;
    }
    match key {
        IcedKey::Named(Named::F3) => Some(if m.shift() { Msg::Previous } else { Msg::Next }),
        IcedKey::Character(c) if m.control() => match c.as_str() {
            "f" | "F" => Some(Msg::Open),
            "g" | "G" => Some(if m.shift() { Msg::Previous } else { Msg::Next }),
            "c" | "C" if !captured && !m.shift() => Some(Msg::Copy),
            _ => None,
        },
        _ => None,
    }
}

pub fn subscription() -> Subscription<Message> {
    event::listen_with(|e, status, _| match e {
        ewe::iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            key_for(&key, modifiers, status == event::Status::Captured).map(Message::Find)
        }
        _ => None,
    })
}

// ── the bar ─────────────────────────────────────────────────────────────

/// The find bar under the conversation's header (none while it is closed).
pub fn bar(app: &MailApp) -> Option<Element<'_, Message>> {
    if !app.find.shown(app) {
        return None;
    }
    let t = ewe::theme::tokens();
    let s = &t.size;
    let (cur, total) = count(app);
    let waiting = all(app).iter().any(|(_, f)| matches!(f, Found::Waiting));
    let said = if app.find.query.trim().is_empty() || (waiting && total == 0) {
        String::new()
    } else if total == 0 {
        "No matches".to_string()
    } else if total >= body::text::MAX_MATCHES {
        format!("{} of {}+", cur + 1, total)
    } else {
        format!("{} of {}", cur + 1, total)
    };
    let some = total > 0;
    let field = search_field("Find in this conversation", app.find.query.clone())
        .size(ControlSize::Sm)
        .on_input(|q| Message::Find(Msg::Query(q.into())))
        .on_submit(Message::Find(Msg::Next))
        .on_key(|k, m| match k {
            IcedKey::Named(Named::Escape) => Some(Message::Find(Msg::Close)),
            IcedKey::Named(Named::Enter) if m.shift() => Some(Message::Find(Msg::Previous)),
            _ => None,
        })
        .id(FIELD)
        .width(Length::Fill);
    let row = row![
        field,
        line(said, s.font_xs, s.line_xs, Weight::Normal, TextClass::Muted),
        row![
            icon_btn(
                "chevron-up",
                "Previous (Shift+Enter)",
                ControlSize::Sm,
                Look::Plain,
                some.then_some(Message::Find(Msg::Previous)),
            ),
            icon_btn(
                "chevron-down",
                "Next (Enter)",
                ControlSize::Sm,
                Look::Plain,
                some.then_some(Message::Find(Msg::Next)),
            ),
            icon_btn(
                "x",
                "Close (Esc)",
                ControlSize::Sm,
                Look::Plain,
                Some(Message::Find(Msg::Close)),
            ),
        ]
        .spacing(s.space_xxs)
        .align_y(Alignment::Center),
    ]
    .spacing(s.space_s)
    .align_y(Alignment::Center);
    Some(
        column![
            container(row)
                .padding(Padding::from([s.space_xs, s.space_md]))
                .width(Length::Fill),
            crate::view::rule(),
        ]
        .into(),
    )
}

// ── scrolling to a match ────────────────────────────────────────────────

/// What a [`Reveal`] scrolls to.
#[derive(Clone)]
pub enum Target {
    /// Boxes in an HTML body (CSS px from its top).
    Box { body: Id, top: f32, bottom: f32 },
    /// Bytes of a plain text (its widget knows where they are).
    Text { body: Id, range: Range<usize> },
}

/// Finds where a match is in the conversation's scroll and answers the
/// offset that shows it a third of the way down — or nothing when it is in
/// view already.
pub struct Reveal {
    target: Target,
    scroll: Option<(Rectangle, Rectangle, Vector)>,
    found: Option<f32>,
}

impl Reveal {
    pub fn new(target: Target) -> Reveal {
        Reveal {
            target,
            scroll: None,
            found: None,
        }
    }

    fn place(&mut self, body: Rectangle, top: f32, bottom: f32) {
        let Some((bounds, content, tr)) = self.scroll else {
            return;
        };
        let pad = ewe::theme::tokens().size.space_xl;
        let y0 = body.y - content.y + top;
        let y1 = body.y - content.y + bottom;
        let (v0, v1) = (tr.y, tr.y + bounds.height);
        if y0 >= v0 + pad && y1 <= v1 - pad {
            return;
        }
        let max = (content.height - bounds.height).max(0.0);
        self.found = Some((y0 - bounds.height / 3.0).clamp(0.0, max));
    }
}

impl Operation<Option<f32>> for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<f32>>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&Id::new(crate::view::reader::CONV)) {
            self.scroll = Some((bounds, content, translation));
        }
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if let Target::Box { body, top, bottom } = self.target.clone()
            && id == Some(&body)
        {
            self.place(bounds, top, bottom);
        }
    }

    fn custom(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn std::any::Any) {
        if let Target::Text { body, range } = self.target.clone()
            && id == Some(&body)
            && let Some(s) = state.downcast_ref::<plain::State>()
            && let Some((top, bottom)) = s.span_y(range)
        {
            self.place(bounds, top, bottom);
        }
    }

    fn finish(&self) -> Outcome<Option<f32>> {
        Outcome::Some(self.found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phrase_is_found_case_folded_and_in_order() {
        let t = "Omalo. The mill above OMALO — omalo!";
        let m = matches(t, "omalo");
        assert_eq!(m.len(), 3);
        assert_eq!(&t[m[0].clone()], "Omalo");
        assert_eq!(&t[m[1].clone()], "OMALO");
        assert_eq!(matches(t, "mill above"), vec![11..21]);
        assert!(matches(t, "   ").is_empty());
        assert!(matches(t, "").is_empty());
        // non-overlapping, like a browser's
        assert_eq!(matches("aaaa", "aa"), vec![0..2, 2..4]);
        // other scripts and folds that change length
        let g = "ბათუმიდან ბათუმში";
        assert_eq!(matches(g, "ბათუმ").len(), 2);
        let d = "İstanbul istanbul";
        let m = matches(d, "i");
        assert!(
            !m.is_empty()
                && m.iter()
                    .all(|r| d.is_char_boundary(r.start) && d.is_char_boundary(r.end))
        );
    }

    #[test]
    fn a_double_click_takes_the_word_and_a_triple_the_line() {
        let t = "Don't move, l’eau  is here_now.\nNext line";
        assert_eq!(&t[word_at(t, 2).0..word_at(t, 2).1], "Don't");
        assert_eq!(&t[word_at(t, 7).0..word_at(t, 7).1], "move");
        assert_eq!(&t[word_at(t, 10).0..word_at(t, 10).1], ",");
        let i = t.find("eau").unwrap();
        assert_eq!(&t[word_at(t, i).0..word_at(t, i).1], "l’eau");
        let sp = t.find("  ").unwrap();
        assert_eq!(&t[word_at(t, sp).0..word_at(t, sp).1], "  ");
        let h = t.find("here").unwrap();
        assert_eq!(&t[word_at(t, h).0..word_at(t, h).1], "here_now");
        assert_eq!(word_at(t, t.len()), (t.len() - 4, t.len()));
        assert_eq!(
            &t[line_at(t, 3).0..line_at(t, 3).1],
            "Don't move, l’eau  is here_now."
        );
        assert_eq!(
            &t[line_at(t, t.len()).0..line_at(t, t.len()).1],
            "Next line"
        );
    }

    #[test]
    fn the_keys() {
        use keyboard::Modifiers;
        let ch = |c: &str| IcedKey::Character(c.into());
        assert!(matches!(
            key_for(&ch("f"), Modifiers::CTRL, true),
            Some(Msg::Open)
        ));
        assert!(matches!(
            key_for(&ch("c"), Modifiers::CTRL, false),
            Some(Msg::Copy)
        ));
        assert!(
            key_for(&ch("c"), Modifiers::CTRL, true).is_none(),
            "a field's own copy"
        );
        assert!(
            key_for(&ch("f"), Modifiers::empty(), false).is_none(),
            "f is Forward"
        );
        assert!(matches!(
            key_for(&IcedKey::Named(Named::F3), Modifiers::SHIFT, false),
            Some(Msg::Previous)
        ));
    }
}
