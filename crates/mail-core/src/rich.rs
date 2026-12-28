//! Formatted text for the message being written: which bytes of the text are
//! bold, italic or a link ([`Marks`]), and the HTML part a formatted message
//! goes out with ([`to_html`]).
//!
//! The text stays plain and complete on its own: a list item is a line that
//! starts with "• " or "1. ", a quote one that starts with ">". So the plain
//! part of the message (and a reader without HTML) says the same as the HTML,
//! and a draft without marks is what it always was. Only bold, italic and
//! links live beside the text.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::text::{linkify, parse_address, web_link_ok};

fn no(b: &bool) -> bool {
    !*b
}

/// How some text looks.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Style {
    #[serde(default, skip_serializing_if = "no")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "no")]
    pub italic: bool,
    /// Where it leads ([`link_ok`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

impl Style {
    pub fn is_plain(&self) -> bool {
        !self.bold && !self.italic && self.link.is_none()
    }
}

/// `len` bytes from `at`, in one style.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Span {
    at: usize,
    len: usize,
    #[serde(flatten)]
    style: Style,
}

impl Span {
    fn end(&self) -> usize {
        self.at.saturating_add(self.len)
    }
}

/// The styled spans of a text: in order, apart, never plain, never empty.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Marks(Vec<Span>);

impl std::fmt::Debug for Marks {
    // a link says something about the mail: only how many there are
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Marks({})", self.0.len())
    }
}

fn push(out: &mut Vec<Span>, r: Range<usize>, style: Style) {
    if r.is_empty() || style.is_plain() {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.end() == r.start && last.style == style {
            last.len += r.len();
            return;
        }
    }
    out.push(Span {
        at: r.start,
        len: r.len(),
        style,
    });
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Only what fits `text` (a kept draft's file is read, not trusted).
    pub fn checked(self, text: &str) -> Marks {
        let mut out = Vec::new();
        let mut at = 0;
        for s in self.0 {
            let r = s.at..s.end().min(text.len());
            if r.start < at || r.start >= r.end || text.get(r.clone()).is_none() {
                continue;
            }
            at = r.end;
            let mut style = s.style;
            style.link = style.link.filter(|l| link_ok(l));
            push(&mut out, r, style);
        }
        Marks(out)
    }

    /// The style of the byte at `i`.
    pub fn at(&self, i: usize) -> Style {
        self.0
            .iter()
            .find(|s| s.at <= i && i < s.end())
            .map(|s| s.style.clone())
            .unwrap_or_default()
    }

    /// `r` cut into stretches of one style, plain ones too.
    pub fn pieces(&self, r: Range<usize>) -> Vec<(Range<usize>, Style)> {
        let mut out = Vec::new();
        let mut at = r.start;
        for s in &self.0 {
            let (a, b) = (s.at.max(r.start), s.end().min(r.end));
            if a >= b {
                continue;
            }
            if a > at {
                out.push((at..a, Style::default()));
            }
            out.push((a..b, s.style.clone()));
            at = b;
        }
        if at < r.end {
            out.push((at..r.end, Style::default()));
        }
        out
    }

    /// Change the style of `r`.
    pub fn set(&mut self, r: Range<usize>, f: impl Fn(&mut Style)) {
        if r.is_empty() {
            return;
        }
        let end = self.0.last().map_or(0, Span::end).max(r.end);
        let mut out = Vec::new();
        for (p, style) in self.pieces(0..r.start) {
            push(&mut out, p, style);
        }
        for (p, mut style) in self.pieces(r.clone()) {
            f(&mut style);
            push(&mut out, p, style);
        }
        for (p, style) in self.pieces(r.end..end) {
            push(&mut out, p, style);
        }
        self.0 = out;
    }

    /// Is all of `r` (its blanks aside) so? Not when it is only blanks.
    pub fn all(&self, text: &str, r: Range<usize>, is: impl Fn(&Style) -> bool) -> bool {
        let mut any = false;
        for (p, style) in self.pieces(r) {
            if text.get(p).is_some_and(|t| !t.trim().is_empty()) {
                if !is(&style) {
                    return false;
                }
                any = true;
            }
        }
        any
    }

    /// The whole of the link the caret at `i` touches, and where it leads.
    pub fn link_around(&self, i: usize) -> Option<(Range<usize>, String)> {
        let hit = self
            .0
            .iter()
            .position(|s| s.style.link.is_some() && s.at <= i && i <= s.end())?;
        let url = self.0[hit].style.link.clone()?;
        let same = |s: &Span| s.style.link.as_deref() == Some(url.as_str());
        let (mut a, mut b) = (hit, hit);
        while a > 0 && same(&self.0[a - 1]) && self.0[a - 1].end() == self.0[a].at {
            a -= 1;
        }
        while b + 1 < self.0.len() && same(&self.0[b + 1]) && self.0[b].end() == self.0[b + 1].at {
            b += 1;
        }
        Some((self.0[a].at..self.0[b].end(), url))
    }

    /// `removed` bytes at `at` gave way to `inserted` ones in `style`.
    pub fn splice(&mut self, at: usize, removed: usize, inserted: usize, style: &Style) {
        let gone = at + removed;
        let end = self.0.last().map_or(0, Span::end).max(gone);
        let mut out = Vec::new();
        for (p, s) in self.pieces(0..at) {
            push(&mut out, p, s);
        }
        push(&mut out, at..at + inserted, style.clone());
        for (p, s) in self.pieces(gone..end) {
            let to = |i: usize| i - removed + inserted;
            push(&mut out, to(p.start)..to(p.end), s);
        }
        self.0 = out;
    }

    /// The text was edited where the caret is now (`caret`, in `new`): what
    /// follows it is what followed before, and what came in is in `style`.
    pub fn follow(&mut self, old: &str, new: &str, caret: usize, style: &Style) {
        if old == new {
            return;
        }
        match new.get(caret..) {
            Some(tail) if old.ends_with(tail) => {
                let old_end = old.len() - tail.len();
                let at = common(&old[..old_end], &new[..caret]);
                self.splice(at, old_end - at, caret - at, style);
            }
            _ => self.moved(old, new),
        }
    }

    /// The text changed somewhere (another account's signature): what is the
    /// same at both ends keeps its style, what changed between is plain.
    pub fn moved(&mut self, old: &str, new: &str) {
        let at = common(old, new);
        let tail: usize = old[at..]
            .chars()
            .rev()
            .zip(new[at..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
        let (removed, inserted) = (old.len() - tail - at, new.len() - tail - at);
        self.splice(at, removed, inserted, &Style::default());
    }
}

/// How many bytes `a` and `b` start with in common (whole characters).
fn common(a: &str, b: &str) -> usize {
    a.chars()
        .zip(b.chars())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf8())
        .sum()
}

// ── links ───────────────────────────────────────────────────────────────

/// A link a message may carry: the web's, or an address to write to.
pub fn link_ok(url: &str) -> bool {
    if web_link_ok(url) {
        return true;
    }
    let to = url.strip_prefix("mailto:").unwrap_or_default();
    to.len() <= 2048
        && !to.chars().any(|c| c.is_whitespace() || c.is_control())
        && parse_address(to.split('?').next().unwrap_or_default()).is_some()
}

/// What a person typed as a link, made whole: "ewe.org/a" → "https://ewe.org/a",
/// "nino@example.org" → "mailto:…". `None` when it leads nowhere.
pub fn link_from(typed: &str) -> Option<String> {
    let t = typed.trim();
    if link_ok(t) {
        return Some(t.to_string());
    }
    if t.contains("://") || t.starts_with("mailto:") {
        return None;
    }
    if t.contains('@') && !t.contains('/') {
        return Some(format!("mailto:{t}")).filter(|u| link_ok(u));
    }
    let host = t.split(['/', '?', '#']).next().unwrap_or_default();
    let (name, port) = host.split_once(':').unwrap_or((host, "0"));
    let named = name.contains('.')
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "-.".contains(c))
        && !port.is_empty()
        && port.chars().all(|c| c.is_ascii_digit());
    Some(format!("https://{t}")).filter(|u| named && web_link_ok(u))
}

// ── lines ───────────────────────────────────────────────────────────────

/// A bullet as it is written in the text.
pub const BULLET: &str = "• ";

/// What the start of a line makes of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Bullet,
    Number(u32),
    Quote,
}

/// The block a line is, and how many bytes say so.
pub fn block(line: &str) -> Option<(Block, usize)> {
    if line.starts_with(BULLET) {
        return Some((Block::Bullet, BULLET.len()));
    }
    if let Some(rest) = line.strip_prefix('>') {
        return Some((Block::Quote, 1 + usize::from(rest.starts_with(' '))));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=3).contains(&digits) && line[digits..].starts_with(". ") {
        return Some((Block::Number(line[..digits].parse().ok()?), digits + 2));
    }
    None
}

/// How deep a line is quoted, and where its own text starts.
fn quoted(line: &str) -> (usize, usize) {
    let (mut depth, mut at) = (0, 0);
    while let Some((Block::Quote, n)) = block(&line[at..]) {
        depth += 1;
        at += n;
    }
    (depth, at)
}

/// Does this message need an HTML part? A list or a mark does; a plain one
/// goes as plain text, as ever.
pub fn is_rich(text: &str, marks: &Marks) -> bool {
    !marks.is_empty()
        || text
            .lines()
            .any(|l| matches!(block(l), Some((Block::Bullet | Block::Number(_), _))))
}

// ── HTML ────────────────────────────────────────────────────────────────

/// `s` as HTML text. `edge`: a space here would be swallowed (a line's
/// start, after another space).
fn escape(out: &mut String, s: &str, edge: &mut bool) {
    for c in s.chars() {
        let space = c == ' ' && !*edge;
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&nbsp;&nbsp;&nbsp; "),
            ' ' if *edge => out.push_str("&nbsp;"),
            c => out.push(c),
        }
        *edge = space || c == '\t';
    }
}

fn anchor(out: &mut String, url: &str, text: &str, edge: &mut bool) {
    out.push_str("<a href=\"");
    escape(out, url, &mut false);
    out.push_str("\">");
    escape(out, text, edge);
    out.push_str("</a>");
}

fn inline(out: &mut String, text: &str, r: Range<usize>, marks: &Marks) {
    let mut edge = true;
    for (p, style) in marks.pieces(r) {
        let Some(t) = text.get(p) else { continue };
        if style.bold {
            out.push_str("<b>");
        }
        if style.italic {
            out.push_str("<i>");
        }
        match style.link.as_deref().filter(|l| link_ok(l)) {
            Some(url) => anchor(out, url, t, &mut edge),
            None => {
                for piece in linkify(t) {
                    match &piece.url {
                        Some(url) => anchor(out, url, &piece.text, &mut edge),
                        None => escape(out, &piece.text, &mut edge),
                    }
                }
            }
        }
        if style.italic {
            out.push_str("</i>");
        }
        if style.bold {
            out.push_str("</b>");
        }
    }
}

const QUOTE: &str = "<blockquote type=\"cite\" style=\"margin:0 0 0 0.8ex;border-left:1px solid #ccc;padding-left:1ex\">";

/// The message as HTML: a `<div>` a line, lists, quotes, the marks, and the
/// web links in the text. Everything written is escaped.
pub fn to_html(text: &str, marks: &Marks) -> String {
    let mut out = String::with_capacity(2 * text.len() + 128);
    out.push_str("<!doctype html><html><head><meta charset=\"utf-8\"></head><body>");
    let (mut depth, mut list): (usize, Option<&str>) = (0, None);
    let mut at = 0;
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let (deep, q) = quoted(line);
        let (tag, start, skip) = match block(&line[q..]) {
            Some((Block::Bullet, n)) => (Some("ul"), 1, n),
            Some((Block::Number(i), n)) => (Some("ol"), i, n),
            _ => (None, 1, 0),
        };
        if let Some(open) = list.filter(|_| list != tag || deep != depth) {
            out.push_str(&format!("</{open}>"));
            list = None;
        }
        while depth > deep {
            out.push_str("</blockquote>");
            depth -= 1;
        }
        while depth < deep {
            out.push_str(QUOTE);
            depth += 1;
        }
        let own = at + q + skip..at + line.len();
        match tag {
            Some(tag) => {
                if list.is_none() {
                    out.push_str(&if start == 1 {
                        format!("<{tag} dir=\"auto\">")
                    } else {
                        format!("<{tag} dir=\"auto\" start=\"{start}\">")
                    });
                    list = Some(tag);
                }
                out.push_str("<li>");
                inline(&mut out, text, own, marks);
                out.push_str("</li>");
            }
            None if own.is_empty() => out.push_str("<div><br></div>"),
            None => {
                out.push_str("<div dir=\"auto\">");
                inline(&mut out, text, own, marks);
                out.push_str("</div>");
            }
        }
        at += raw.len() + 1;
    }
    if let Some(open) = list {
        out.push_str(&format!("</{open}>"));
    }
    for _ in 0..depth {
        out.push_str("</blockquote>");
    }
    out.push_str("</body></html>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold() -> Style {
        Style {
            bold: true,
            ..Style::default()
        }
    }

    fn body(text: &str, marks: &Marks) -> String {
        let h = to_html(text, marks);
        let a = h.find("<body>").unwrap() + 6;
        h[a..h.find("</body>").unwrap()].to_string()
    }

    fn spans(m: &Marks) -> Vec<(usize, usize)> {
        m.0.iter().map(|s| (s.at, s.end())).collect()
    }

    #[test]
    fn marks_follow_the_typing() {
        let mut m = Marks::default();
        m.set(0..5, |s| s.bold = true); // "Hello world"
        m.follow("Hello world", "Oh Hello world", 3, &Style::default());
        assert_eq!(spans(&m), [(3, 8)], "typed before it");
        m.follow("Oh Hello world", "Oh Hell world", 7, &Style::default());
        assert_eq!(spans(&m), [(3, 7)], "a letter deleted at its end");
        m.follow("Oh Hell world", "Oh Hello world", 8, &bold());
        assert_eq!(spans(&m), [(3, 8)], "typed on in bold is one span");
        m.follow("Oh Hello world", "Oh world", 3, &Style::default());
        assert!(m.is_empty(), "the word deleted");
        // the same letter over and over: the caret says which one is new
        m.set(0..1, |s| s.bold = true); // "aaa"
        m.follow("aaa", "aaaa", 1, &Style::default());
        assert_eq!(spans(&m), [(1, 2)]);
    }

    #[test]
    fn marks_keep_to_whole_letters() {
        let (old, new) = ("გამარჯობა", "გამარჯობათ");
        let mut m = Marks::default();
        m.set(0..old.len(), |s| s.italic = true);
        m.follow(old, new, new.len(), &Style::default());
        assert_eq!(spans(&m), [(0, old.len())]);
        let odd: Marks = serde_json::from_str(
            r#"[{"at":1,"len":3,"bold":true},{"at":3,"len":3,"bold":true},{"at":90,"len":2,"bold":true}]"#,
        )
        .unwrap();
        assert_eq!(
            spans(&odd.checked(old)),
            [(3, 6)],
            "half a letter, past the end"
        );
    }

    #[test]
    fn a_new_signature_leaves_the_rest_as_it_was() {
        let mut m = Marks::default();
        let (old, new) = ("Hi\n\n-- \nAna\n\nend", "Hi\n\n-- \nAna K.\n\nend");
        m.set(0..2, |s| s.bold = true);
        m.set(old.len() - 3..old.len(), |s| s.bold = true);
        m.moved(old, new);
        assert_eq!(spans(&m), [(0, 2), (new.len() - 3, new.len())]);
    }

    #[test]
    fn a_plain_message_needs_no_html() {
        let none = Marks::default();
        assert!(!is_rich("Hi,\n\n> 1. quoted\n2026. was fine", &none));
        assert!(is_rich("• one", &none) && is_rich("1. one", &none));
        let mut m = Marks::default();
        m.set(0..2, |s| s.bold = true);
        assert!(is_rich("Hi", &m));
    }

    #[test]
    fn the_html_says_what_the_text_says() {
        let text =
            "Hi Nino,\n\n• milk\n• bread\n3. three\nsee https://ewe.org/a.\n> old\n>> older\nbye";
        let mut m = Marks::default();
        m.set(3..7, |s| s.bold = true);
        m.set(5..7, |s| s.italic = true);
        assert_eq!(
            body(text, &m),
            format!(
                "<div dir=\"auto\">Hi <b>Ni</b><b><i>no</i></b>,</div><div><br></div>\
                 <ul dir=\"auto\"><li>milk</li><li>bread</li></ul>\
                 <ol dir=\"auto\" start=\"3\"><li>three</li></ol>\
                 <div dir=\"auto\">see <a href=\"https://ewe.org/a\">https://ewe.org/a</a>.</div>\
                 {QUOTE}<div dir=\"auto\">old</div>{QUOTE}<div dir=\"auto\">older</div></blockquote></blockquote>\
                 <div dir=\"auto\">bye</div>"
            )
        );
    }

    #[test]
    fn nothing_written_becomes_markup() {
        let text = "<img src=x onerror=1> & \"q\"  two";
        let mut m = Marks::default();
        m.set(0..4, |s| s.link = Some("https://a.org/?q=\"><b>".into()));
        let h = body(text, &m);
        assert!(!h.contains("<img") && !h.contains("\"><b>"), "{h}");
        assert!(h.contains("&amp; &quot;q&quot; &nbsp;two"), "{h}");
        m.set(0..4, |s| s.link = Some("javascript:alert(1)".into()));
        assert!(
            !body(text, &m).contains("href"),
            "no link but the web's and mail's"
        );
    }

    #[test]
    fn a_link_is_made_whole() {
        let f = |s: &str| link_from(s).unwrap_or_default();
        assert_eq!(f(" ewe.org/a?b=1 "), "https://ewe.org/a?b=1");
        assert_eq!(f("http://ewe.org"), "http://ewe.org");
        assert_eq!(f("ewe.org:8080/x"), "https://ewe.org:8080/x");
        assert_eq!(f("nino@example.org"), "mailto:nino@example.org");
        for bad in [
            "",
            "hello",
            "two words.org",
            "javascript:alert(1)",
            "javascript:a.b",
            "file:///etc/passwd",
            "ftp://a.org",
        ] {
            assert_eq!(f(bad), "", "{bad}");
        }
    }

    #[test]
    fn a_link_is_found_whole_from_any_place_in_it() {
        let mut m = Marks::default();
        m.set(4..12, |s| s.link = Some("https://a.org".into()));
        m.set(6..8, |s| s.bold = true);
        assert_eq!(m.link_around(7).unwrap().0, 4..12);
        assert_eq!(m.link_around(12).unwrap().0, 4..12);
        assert!(m.link_around(3).is_none() && m.link_around(13).is_none());
        assert_eq!(format!("{m:?}"), "Marks(3)", "never where it leads");
    }
}
