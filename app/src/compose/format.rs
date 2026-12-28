//! Formatting while writing: the editor's half of `mail_core::rich`. The
//! marks (bold, italic, links) follow every edit; lists and quotes are lines
//! of the text itself, put there and taken away here; the editor shows the
//! marks as they are typed ([`Lit`]).

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use ewe::iced::advanced::text::Highlighter;
use ewe::iced::advanced::text::highlighter::Format as Drawn;
use ewe::iced::font::{Style as Slant, Weight};
use ewe::iced::widget::text_editor::{Action, Content, Cursor, Edit, Position};
use ewe::iced::{Font, Task};
use mail_core::rich::{self, BULLET, Block, Style, block, link_from};

use super::{BODY, Draft, LINK, focus, save_soon};
use crate::app::{MailApp, Message, Quiet};

/// What a formatting button or key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Bullets,
    Numbers,
    Quote,
    /// Plain again: no marks, no lists, no quotes.
    Clear,
}

#[derive(Debug, Clone)]
pub enum LinkMsg {
    /// Ask where it leads (Ctrl+K).
    Ask,
    Input(Quiet),
    Done,
    Remove,
    Close,
}

/// The link being made: where it leads, as typed so far.
#[derive(Clone)]
pub struct LinkAsk {
    pub url: String,
    /// The text it goes on; empty: it is written in there.
    over: Range<usize>,
    /// A link is there already.
    pub had: bool,
}

/// What the text at the caret (or the selection) is: the lit buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Now {
    pub bold: bool,
    pub italic: bool,
    pub link: bool,
    pub bullets: bool,
    pub numbers: bool,
    pub quote: bool,
}

/// How the editor draws a stretch of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Face {
    pub bold: bool,
    pub italic: bool,
    pub link: bool,
}

/// The styled stretches of each line that has any. (cosmic-text 0.15 draws an
/// ASCII word whole in the style it starts with, so "**Satur**day" shows as
/// one; what is sent is exact.)
pub type Shown = Arc<BTreeMap<usize, Vec<(Range<usize>, Face)>>>;

/// The editor's highlighter: not a guess at the words, the marks themselves.
pub struct Lit {
    shown: Shown,
    line: usize,
}

impl Highlighter for Lit {
    type Settings = Shown;
    type Highlight = Face;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Face)>;

    fn new(shown: &Shown) -> Self {
        Lit {
            shown: shown.clone(),
            line: 0,
        }
    }

    fn update(&mut self, shown: &Shown) {
        self.shown = shown.clone();
        self.line = 0;
    }

    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        let mut spans = self.shown.get(&self.line).cloned().unwrap_or_default();
        self.line += 1;
        // the marks are this very text's; a line that is not yet is left plain
        spans.retain(|(r, _)| line.get(r.clone()).is_some());
        spans.into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

/// Bold is Semibold (the face ships it upright and italic), a link the
/// accent.
pub fn drawn(face: &Face, theme: &ewe::Theme) -> Drawn<Font> {
    let weight = if face.bold {
        Weight::Semibold
    } else {
        Weight::Normal
    };
    Drawn {
        color: face
            .link
            .then(|| ewe::theme::color(theme.tokens().color.accent_text)),
        font: Some(Font {
            style: if face.italic {
                Slant::Italic
            } else {
                Slant::Normal
            },
            ..ewe::font::sans(weight)
        }),
    }
}

/// Text the way the editor keeps it: one kind of line end.
pub fn unix(text: String) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text
    }
}

fn offset(text: &str, p: Position) -> usize {
    let start: usize = text.split_inclusive('\n').take(p.line).map(str::len).sum();
    (start + p.column).min(text.len())
}

fn position(text: &str, at: usize) -> Position {
    let before = &text[..at.min(text.len())];
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    Position {
        line: before.matches('\n').count(),
        column: before.len() - start,
    }
}

/// Where the line at `line` starts and ends (its line end aside).
fn line_at(text: &str, line: usize) -> Option<Range<usize>> {
    let start = if line == 0 {
        0
    } else {
        text.match_indices('\n').nth(line - 1)?.0 + 1
    };
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    Some(start..end)
}

/// How much of a line's start is its quote.
fn quote_len(line: &str) -> usize {
    let mut at = 0;
    while let Some((Block::Quote, n)) = block(&line[at..]) {
        at += n;
    }
    at
}

/// The list item a line is (inside its quote), and where that is said.
fn item(line: &str) -> Option<(Block, Range<usize>)> {
    let q = quote_len(line);
    block(&line[q..]).map(|(b, n)| (b, q..q + n))
}

/// Where `p` is once `r` gave way to `with` bytes.
fn after(p: usize, r: &Range<usize>, with: usize) -> usize {
    if p >= r.end {
        p - r.len() + with
    } else {
        p.min(r.start + with)
    }
}

impl Draft {
    fn caret(&self) -> usize {
        offset(&self.text, self.body.cursor().position)
    }

    /// The selected bytes. A double click's selection is only known by the
    /// text it covers, so that is found around where it was made.
    fn selected(&self) -> Option<Range<usize>> {
        let s = self.body.selection().filter(|s| !s.is_empty())?;
        let c = self.body.cursor();
        let (a, b) = (
            offset(&self.text, c.position),
            offset(&self.text, c.selection?),
        );
        let (lo, hi) = (a.min(b), a.max(b));
        if self.text.get(lo..hi) == Some(s.as_str()) {
            return Some(lo..hi);
        }
        (lo.saturating_sub(s.len())..=lo)
            .rev()
            .filter(|i| self.text.is_char_boundary(*i) && i + s.len() >= hi)
            .find(|i| self.text[*i..].starts_with(s.as_str()))
            .map(|i| i..i + s.len())
    }

    /// The style the next letter takes: the one before it (a link only from
    /// inside it).
    fn typing(&self) -> Style {
        if let Some(pen) = &self.pen {
            return pen.clone();
        }
        let at = match self.selected() {
            Some(r) => return self.marks.at(r.start),
            None => self.caret(),
        };
        let Some(c) = self.text[..at].chars().next_back() else {
            return Style::default();
        };
        let mut style = self.marks.at(at - c.len_utf8());
        if style.link != self.marks.at(at).link {
            style.link = None;
        }
        style
    }

    pub fn now(&self) -> Now {
        let over = self.selected();
        let style = self.typing();
        let (bold, italic) = match &over {
            Some(r) => (
                self.marks.all(&self.text, r.clone(), |s| s.bold),
                self.marks.all(&self.text, r.clone(), |s| s.italic),
            ),
            None => (style.bold, style.italic),
        };
        let at = over.map_or_else(|| self.caret(), |r| r.start);
        let line = line_at(&self.text, position(&self.text, at).line)
            .map(|r| &self.text[r])
            .unwrap_or_default();
        let kind = item(line).map(|(b, _)| b);
        Now {
            bold,
            italic,
            link: self.marks.link_around(at).is_some(),
            bullets: kind == Some(Block::Bullet),
            numbers: matches!(kind, Some(Block::Number(_))),
            quote: line.starts_with('>'),
        }
    }

    /// The marks as the editor draws them, after any change.
    pub(super) fn show(&mut self) {
        let mut shown = BTreeMap::new();
        if !self.marks.is_empty() {
            let mut start = 0;
            for (i, line) in self.text.split('\n').enumerate() {
                let spans: Vec<_> = self
                    .marks
                    .pieces(start..start + line.len())
                    .into_iter()
                    .filter(|(_, s)| !s.is_plain())
                    .map(|(r, s)| {
                        let face = Face {
                            bold: s.bold,
                            italic: s.italic,
                            link: s.link.is_some(),
                        };
                        (r.start - start..r.end - start, face)
                    })
                    .collect();
                if !spans.is_empty() {
                    shown.insert(i, spans);
                }
                start += line.len() + 1;
            }
        }
        if *self.shown != shown {
            self.shown = Arc::new(shown);
        }
    }

    /// Another text in the editor, its marks already right.
    pub(super) fn retext(&mut self, text: String) {
        self.text = text;
        self.body = Content::with_text(&self.text);
        self.pen = None;
        self.link = None;
        self.show();
    }

    /// `with` in place of `r`, in the editor, the text and the marks.
    fn replace(&mut self, r: Range<usize>, with: &str, style: &Style) {
        if r.is_empty() && with.is_empty() {
            return;
        }
        self.body.move_to(Cursor {
            position: position(&self.text, r.end),
            selection: Some(position(&self.text, r.start)),
        });
        self.body.perform(Action::Edit(if with.is_empty() {
            Edit::Delete
        } else {
            Edit::Paste(Arc::new(with.to_string()))
        }));
        self.text.replace_range(r.clone(), with);
        self.marks.splice(r.start, r.len(), with.len(), style);
    }

    /// The caret at `at`, what is from `from` to it selected.
    fn put(&mut self, from: Option<usize>, at: usize) {
        let p = |i| position(&self.text, i);
        let cursor = Cursor {
            position: p(at),
            selection: from.filter(|f| *f != at).map(p),
        };
        self.body.move_to(cursor);
    }

    /// An action of the editor's own; true when the text changed.
    pub(super) fn act(&mut self, action: Action) -> bool {
        let action = match action {
            Action::Edit(Edit::Paste(s)) if s.contains('\r') => {
                Action::Edit(Edit::Paste(Arc::new(unix(s.to_string()))))
            }
            a => a,
        };
        if !action.is_edit() {
            if !matches!(action, Action::Scroll { .. }) {
                self.pen = None;
            }
            self.body.perform(action);
            return false;
        }
        let was = self.text.clone();
        let style = self.typing();
        let done = self.selected().is_none()
            && match &action {
                Action::Edit(Edit::Enter) => self.next_item(&style),
                Action::Edit(Edit::Backspace) => self.leave_list(),
                _ => false,
            };
        if !done {
            self.body.perform(action);
            let new = self.body.text();
            let caret = offset(&new, self.body.cursor().position);
            self.marks.follow(&self.text, &new, caret, &style);
            self.text = new;
            self.pen = None;
        }
        self.link = None;
        self.show();
        self.text != was
    }

    /// Enter in a list: the next item, or, on an empty one, out of the list.
    fn next_item(&mut self, style: &Style) -> bool {
        let at = self.caret();
        let here = position(&self.text, at);
        let Some(r) = line_at(&self.text, here.line) else {
            return false;
        };
        let line = &self.text[r.clone()];
        let Some((kind, said)) = item(line) else {
            return false;
        };
        if here.column < said.end {
            return false;
        }
        if line[said.end..].trim().is_empty() {
            self.replace(r.start + said.start..r.end, "", &Style::default());
            return true;
        }
        let quote = &line[..said.start];
        let next = match kind {
            Block::Number(n) => format!("\n{quote}{}. ", n + 1),
            _ => format!("\n{quote}{BULLET}"),
        };
        self.replace(at..at, &next, &Style::default());
        let caret = at + next.len();
        self.renumber(here.line + 1);
        self.put(None, caret);
        // the next item goes on as this one was written
        self.pen = Some(Style {
            link: None,
            ..style.clone()
        });
        true
    }

    /// Backspace right after a bullet or a number takes all of it.
    fn leave_list(&mut self) -> bool {
        let here = self.body.cursor().position;
        let Some(r) = line_at(&self.text, here.line) else {
            return false;
        };
        match item(&self.text[r.clone()]) {
            Some((_, said)) if here.column == said.end => {
                self.replace(
                    r.start + said.start..r.start + said.end,
                    "",
                    &Style::default(),
                );
                true
            }
            _ => false,
        }
    }

    /// The numbers under `line` go on from its own.
    fn renumber(&mut self, line: usize) {
        let number = |t: &str, i: usize| {
            let r = line_at(t, i)?;
            match item(&t[r.clone()])? {
                (Block::Number(n), said) => Some((n, r.start + said.start..r.start + said.end)),
                _ => None,
            }
        };
        let Some((mut n, _)) = number(&self.text, line) else {
            return;
        };
        for i in line + 1.. {
            let Some((is, said)) = number(&self.text, i) else {
                return;
            };
            n += 1;
            if is != n {
                self.replace(said, &format!("{n}. "), &Style::default());
            }
        }
    }

    /// The lines the selection (or the caret) touches.
    fn lines(&self) -> Range<usize> {
        let r = self.selected().unwrap_or(self.caret()..self.caret());
        let (first, end) = (position(&self.text, r.start), position(&self.text, r.end));
        // a selection up to a line's start leaves that line alone
        let last = if end.line > first.line && end.column == 0 {
            end.line - 1
        } else {
            end.line
        };
        first.line..last + 1
    }

    pub(super) fn format(&mut self, f: Format) {
        match f {
            Format::Bold | Format::Italic => self.mark(f),
            Format::Bullets | Format::Numbers | Format::Quote => self.lines_as(Some(f)),
            Format::Clear => {
                let over = self.selected();
                if let Some(r) = over {
                    self.marks.set(r, |s| *s = Style::default());
                }
                self.pen = Some(Style::default());
                self.lines_as(None);
            }
        }
        self.link = None;
        self.show();
    }

    fn mark(&mut self, f: Format) {
        fn of(s: &mut Style, f: Format) -> &mut bool {
            if f == Format::Bold {
                &mut s.bold
            } else {
                &mut s.italic
            }
        }
        match self.selected() {
            Some(r) => {
                let on = !self
                    .marks
                    .all(&self.text, r.clone(), |s| *of(&mut s.clone(), f));
                self.marks.set(r, |s| *of(s, f) = on);
                self.pen = None;
            }
            // nothing selected: what is typed next
            None => {
                let mut pen = self.typing();
                *of(&mut pen, f) = !*of(&mut pen, f);
                self.pen = Some(pen);
            }
        }
    }

    /// The touched lines as list items or quotes, or (already all so) not;
    /// `None`: plain lines.
    fn lines_as(&mut self, f: Option<Format>) {
        let lines = self.lines();
        let one = lines.len() == 1;
        let text = |d: &Draft, i: usize| {
            line_at(&d.text, i)
                .map(|r| d.text[r].to_string())
                .unwrap_or_default()
        };
        let is = |l: &str| match f {
            Some(Format::Bullets) => matches!(item(l), Some((Block::Bullet, _))),
            Some(Format::Numbers) => matches!(item(l), Some((Block::Number(_), _))),
            Some(Format::Quote) => l.starts_with('>'),
            _ => true,
        };
        // blank lines between others stay blank
        let touched: Vec<usize> = lines
            .clone()
            .filter(|i| one || !text(self, *i).trim().is_empty())
            .collect();
        let off = touched.iter().all(|i| is(&text(self, *i)));
        let mut n = match lines.start.checked_sub(1).map(|i| item(&text(self, i))) {
            Some(Some((Block::Number(n), _))) => n,
            _ => 0,
        };
        let sel = self.selected();
        let (mut from, mut at) = (sel.map(|r| (r.start, r.end)), self.caret());
        if let Some((a, b)) = from {
            // which end the caret is at stays so
            from = Some(if at == a { (b, a) } else { (a, b) });
            at = from.map_or(at, |x| x.1);
        }
        let mut from = from.map(|x| x.0);
        for i in &touched {
            let Some(r) = line_at(&self.text, *i) else {
                continue;
            };
            let l = &self.text[r.clone()];
            let q = quote_len(l);
            let said = item(l).map_or(q..q, |(_, said)| said);
            let (cut, with) = match f {
                Some(Format::Quote) if off => (0..block(l).map_or(0, |(_, n)| n), String::new()),
                // as quote_lines: ">" again in front of a quoted one
                Some(Format::Quote) if l.starts_with('>') => (0..0, ">".into()),
                Some(Format::Quote) => (0..0, "> ".into()),
                Some(Format::Bullets) if !off => (said, BULLET.into()),
                Some(Format::Numbers) if !off => {
                    n += 1;
                    (said, format!("{n}. "))
                }
                Some(_) => (said, String::new()),
                None => (0..said.end, String::new()),
            };
            let cut = r.start + cut.start..r.start + cut.end;
            self.replace(cut.clone(), &with, &Style::default());
            at = after(at, &cut, with.len());
            from = from.map(|p| after(p, &cut, with.len()));
        }
        if let Some(last) = touched.last() {
            self.renumber(*last);
        }
        self.put(from, at);
    }

    fn ask_link(&mut self) {
        let at = self.caret();
        let sel = self.selected();
        let there = self.marks.link_around(sel.as_ref().map_or(at, |r| r.start));
        let over = sel.unwrap_or_else(|| there.as_ref().map_or(at..at, |(r, _)| r.clone()));
        self.link = Some(LinkAsk {
            url: there
                .as_ref()
                .map(|(_, u)| u.strip_prefix("mailto:").unwrap_or(u).to_string())
                .unwrap_or_default(),
            over,
            had: there.is_some(),
        });
    }

    fn make_link(&mut self) -> bool {
        let Some(ask) = &self.link else { return false };
        let Some(url) = link_from(&ask.url) else {
            return false;
        };
        let (over, shown) = (ask.over.clone(), ask.url.trim().to_string());
        if over.is_empty() {
            let style = Style {
                link: Some(url),
                ..self.typing()
            };
            self.replace(over.clone(), &shown, &style);
            self.put(None, over.start + shown.len());
        } else {
            self.marks.set(over, |s| s.link = Some(url.clone()));
        }
        self.link = None;
        self.show();
        true
    }

    fn drop_link(&mut self) {
        if let Some(ask) = self.link.take() {
            self.marks.set(ask.over, |s| s.link = None);
            self.show();
        }
    }

    /// The HTML part, when there is something to show with it.
    pub(super) fn html(&self) -> String {
        if rich::is_rich(&self.text, &self.marks) {
            rich::to_html(&self.text, &self.marks)
        } else {
            String::new()
        }
    }
}

pub fn formatted(app: &mut MailApp, f: Format) -> Task<Message> {
    let Some(d) = app.compose.draft.as_mut() else {
        return Task::none();
    };
    d.leave_fields(None);
    d.format(f);
    Task::batch([focus(BODY), save_soon(app)])
}

pub fn link(app: &mut MailApp, m: LinkMsg) -> Task<Message> {
    let Some(d) = app.compose.draft.as_mut() else {
        return Task::none();
    };
    match m {
        LinkMsg::Ask => {
            d.leave_fields(None);
            d.ask_link();
            focus(LINK)
        }
        LinkMsg::Input(Quiet(url)) => {
            if let Some(ask) = &mut d.link {
                ask.url = url;
            }
            Task::none()
        }
        LinkMsg::Done => {
            if !d.make_link() {
                return Task::none();
            }
            Task::batch([focus(BODY), save_soon(app)])
        }
        LinkMsg::Remove => {
            d.drop_link();
            Task::batch([focus(BODY), save_soon(app)])
        }
        LinkMsg::Close => {
            d.link = None;
            focus(BODY)
        }
    }
}
