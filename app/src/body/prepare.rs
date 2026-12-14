//! What the painter is given: the cleaned HTML (`mail_core::clean`, the
//! engine already ran it) on Mail's paper — `HtmlBody.svelte`'s frame
//! document, the same stylesheet (`paper.css`), its paper and ink from the
//! neutral scale (the same in both schemes) — with its pictures from the web
//! put in their place:
//!
//! - while pictures are off, a web picture becomes a blank of its declared
//!   size (`width`/`height`), so the layout keeps its boxes; without a size it
//!   is hidden (a 1×1 blank stretched to the width would be a square) — as
//!   the page's `blanked()` did;
//! - a tracking pixel (a declared box of 2×2 px or less, or a hidden picture)
//!   is always a blank: it is never fetched, pictures on or off;
//! - with pictures on, every other web picture keeps its URL, and the URLs
//!   are listed for the fetcher ([`Prepared::pictures`]).
//!
//! `@font-face` sources are listed too ([`Prepared::fonts`]): the gate
//! refuses them (0.1.0's frame allowed `font-src data:` only). A font is
//! never fetched anyway: what is fetched is built from the laid-out
//! document's own `<img>`s and CSS backgrounds (`engine::Live::done`).
//!
//! **Tracking pixels** (never fetched, pictures on or off): a picture whose
//! declared box — its `width`/`height` attributes, or `width`/`height` in its
//! own `style` — is 3 px or less (one side 3 px or less and the other not
//! said counts too), or one its style hides (`display:none`,
//! `visibility:hidden`, `opacity:0`). After layout, a picture whose box came
//! out 3 × 3 px or less (a stylesheet's rule), and a CSS background on an
//! element 3 × 3 px or less, are trackers too (`engine::Live::done`).
//!
//! **Bombs** ([`tame`]): an element nested deeper than [`MAX_DEPTH`] loses
//! its tag (its content stays, one level up), so no layout recursion can run
//! the painter's stack out; the elements are counted so a body of more than
//! [`MAX_ELEMENTS`] is shown as its text instead of laid out; its `<style>`s
//! keep at most [`MAX_STYLE_BYTES`] and [`MAX_RULES`] together (whole rules,
//! the rest dropped: Stylo's matching grows with rules × elements — 200 000
//! rules over 5 000 `<div>`s took 37.8 s).

use std::collections::HashSet;

/// The paper's colours and padding, from the tokens.
#[derive(Debug, Clone, PartialEq)]
pub struct Paper {
    /// `neutral-0` as `#rrggbb`.
    pub paper: String,
    /// `neutral-900` as `#rrggbb`.
    pub ink: String,
    /// `space-md` in CSS px.
    pub pad: f32,
}

impl Paper {
    /// From the current tokens.
    pub fn from_tokens() -> Paper {
        let t = ewe::theme::tokens();
        Paper {
            paper: css_colour(t.color.neutral_0),
            ink: css_colour(t.color.neutral_900),
            pad: t.size.space_md,
        }
    }
}

/// A token colour as CSS (`#rrggbb` from the token itself).
pub fn css_colour(c: ewe::theme::Rgba) -> String {
    c.to_hex()
}

/// The deepest an element of a painted body may nest; deeper tags are
/// dropped (their content stays). Real mail nests a few dozen levels; a
/// thousand nested `<div>`s (6 KB) ran a 2 MiB stack out in Blitz's layout.
pub const MAX_DEPTH: usize = 200;

/// The most elements a body may have to be laid out as designed; beyond it
/// the window shows the message's text. A long newsletter has a few
/// thousand; 600 × 600 table cells took 9.7 s and 2.1 GB, 70 000 styled
/// runs in one paragraph overflowed Parley's style table.
pub const MAX_ELEMENTS: usize = 25_000;

/// The most text a body may have to be laid out as designed (bytes between
/// its tags, entities as written); beyond it the window shows the
/// message's text. A laid-out text costs ~100 bytes a byte (~150 while a
/// tile is painted): 8 M words (24 MB) peaked at 3.6 GB. Past ~1 MB the
/// painted body is already cut at `engine::MAX_TILES` at a reading width.
pub const MAX_TEXT_BYTES: usize = 2 << 20;

/// The most bytes of CSS a body's `<style>` elements keep together; past
/// it their rules are dropped (whole rules, the body stays). A newsletter's
/// stylesheet is a few to a few dozen KB.
pub const MAX_STYLE_BYTES: usize = 512 << 10;

/// The most CSS rules (every `{…}` block, an at-rule's own included) a
/// body's `<style>` elements keep together. A heavy newsletter has a few
/// hundred; 4 000 class rules over 20 000 elements lay out in ~0.6 s.
pub const MAX_RULES: usize = 4_000;

/// The document and what it asks of the web.
#[derive(Clone, Default, PartialEq)]
pub struct Prepared {
    pub html: String,
    /// Elements in the body (before [`MAX_DEPTH`] dropped any).
    pub elements: usize,
    /// Tags dropped for nesting deeper than [`MAX_DEPTH`].
    pub flattened: usize,
    /// Bytes of `<style>` dropped past [`MAX_STYLE_BYTES`] / [`MAX_RULES`].
    pub css_dropped: usize,
    /// Bytes of text between the tags (raw-text elements' aside).
    pub text: usize,
    /// The web pictures to fetch once the person allows them (trackers left
    /// out), in document order, each once.
    pub pictures: Vec<String>,
    /// `@font-face` sources on the web: never fetched.
    pub fonts: HashSet<String>,
    /// Tracking pixels found (never fetched, even when a stylesheet names
    /// them again).
    pub trackers: Vec<String>,
}

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prepared")
            .field("html", &self.html.len())
            .field("elements", &self.elements)
            .field("flattened", &self.flattened)
            .field("css_dropped", &self.css_dropped)
            .field("text", &self.text)
            .field("pictures", &self.pictures.len())
            .field("fonts", &self.fonts.len())
            .field("trackers", &self.trackers.len())
            .finish()
    }
}

const STYLE: &str = include_str!("paper.css");

/// The paper document for a cleaned body. `show`: the web pictures keep their
/// URLs (pictures allowed and fetched); else they are blanks.
pub fn prepare(cleaned: &str, paper: &Paper, show: bool) -> Prepared {
    let tamed = tame(cleaned);
    let mut out = Prepared {
        fonts: font_urls(&tamed.html),
        elements: tamed.elements,
        flattened: tamed.flattened,
        css_dropped: tamed.css_dropped,
        text: tamed.text,
        ..Prepared::default()
    };
    let body = pictures(&tamed.html, show, &mut out);
    let style = STYLE
        .replace("{paper}", &paper.paper)
        .replace("{ink}", &paper.ink)
        .replace("{pad}", &trim_float(paper.pad));
    out.html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>{}</style></head><body>{body}</body></html>",
        style.replace('\n', "")
    );
    out
}

fn trim_float(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// An attribute's value in one tag (`ammonia` writes them double-quoted).
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    attr_at(tag, name).map(|r| &tag[r])
}

/// Where an attribute's value is in one tag (bytes; empty for an attribute
/// without one). The tag is read attribute by attribute — names with ASCII
/// case ignored, values quoted or not, as HTML reads them — so a name or a
/// URL inside another attribute's value (`alt="… src=…"`) is never taken
/// for the attribute; the first of two with one name wins, as in HTML.
fn attr_at(tag: &str, name: &str) -> Option<std::ops::Range<usize>> {
    let b = tag.as_bytes();
    let space = |c: u8| c.is_ascii_whitespace();
    // past `<` and the tag's name
    let mut i = 1;
    while i < b.len() && !(space(b[i]) || b[i] == b'>' || b[i] == b'/') {
        i += 1;
    }
    loop {
        while i < b.len() && (space(b[i]) || b[i] == b'/') {
            i += 1;
        }
        if i >= b.len() || b[i] == b'>' {
            return None;
        }
        let name_at = i;
        while i < b.len() && !(space(b[i]) || matches!(b[i], b'=' | b'>' | b'/')) {
            i += 1;
        }
        let name_end = i;
        if name_end == name_at {
            // a stray `=`
            i += 1;
            continue;
        }
        while i < b.len() && space(b[i]) {
            i += 1;
        }
        let value = if b.get(i) == Some(&b'=') {
            i += 1;
            while i < b.len() && space(b[i]) {
                i += 1;
            }
            match b.get(i) {
                Some(&q @ (b'"' | b'\'')) => {
                    let from = i + 1;
                    let to = b[from..]
                        .iter()
                        .position(|&c| c == q)
                        .map_or(b.len(), |n| from + n);
                    i = (to + 1).min(b.len());
                    from..to
                }
                _ => {
                    let from = i;
                    while i < b.len() && !(space(b[i]) || b[i] == b'>') {
                        i += 1;
                    }
                    from..i
                }
            }
        } else {
            i..i
        };
        if tag[name_at..name_end].eq_ignore_ascii_case(name) {
            return Some(value);
        }
    }
}

fn number(v: Option<&str>) -> Option<u32> {
    let v = v?.trim();
    let digits: String = v.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// A web URL as the painter and the fetcher take it: parsed as the painter
/// parses it (`//host/x` is https, `HTTP:\\host\x` is `http://host/x`, a
/// space before it gone), so the fetched set and the painter's requests
/// name a picture the same way.
fn web(src: &str) -> Option<String> {
    let s = src.trim().replace("&amp;", "&");
    let s = if s.starts_with("//") {
        format!("https:{s}")
    } else {
        s
    };
    let u = url::Url::parse(&s).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.to_string())
}

/// A box of `w`×`h` with nothing in it.
fn blank(w: u32, h: u32) -> String {
    format!(
        "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20width%3D%22{w}%22%20height%3D%22{h}%22%2F%3E"
    )
}

/// The pixels a CSS length in an inline style gives `prop` (`width`,
/// `height`; not `max-width`), when it is in px or unitless.
fn style_px(style: &str, prop: &str) -> Option<f32> {
    let mut from = 0;
    while let Some(i) = style[from..].find(prop) {
        let at = from + i;
        from = at + prop.len();
        let before = style[..at].chars().last();
        if !before.is_none_or(|c| c == ';') || !style[from..].starts_with(':') {
            continue;
        }
        let v = &style[from + 1..];
        let n: String = v
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let unit = &v[n.len()..];
        let px = unit.is_empty() || unit.starts_with(';') || unit.starts_with("px");
        let n: f32 = n.parse().ok()?;
        return (px || n == 0.0).then_some(n);
    }
    None
}

/// Is this picture a tracking pixel: a declared box of 3 px or less (its
/// attributes or its own style), or one its style hides?
fn tracker(tag: &str, w: Option<u32>, h: Option<u32>) -> bool {
    let style = attr(tag, "style")
        .unwrap_or("")
        .to_ascii_lowercase()
        .replace([' ', '\t', '\n'], "");
    if style.contains("display:none")
        || style.contains("visibility:hidden")
        || style.contains("opacity:0;")
        || style.ends_with("opacity:0")
    {
        return true;
    }
    let w = style_px(&style, "width").or(w.map(|w| w as f32));
    let h = style_px(&style, "height").or(h.map(|h| h as f32));
    tiny(w, h)
}

/// A box of 3 px or less: both sides, or one side with the other unsaid.
pub fn tiny(w: Option<f32>, h: Option<f32>) -> bool {
    let small = |v: Option<f32>| v.is_some_and(|v| v <= 3.0);
    (small(w) && (h.is_none() || small(h))) || (small(h) && w.is_none())
}

/// Every `<img>` with a web `src` put in its place.
fn pictures(html: &str, show: bool, out: &mut Prepared) -> String {
    let lower = html.to_ascii_lowercase();
    let mut seen = HashSet::new();
    let mut res = String::with_capacity(html.len());
    let mut last = 0;
    let mut from = 0;
    while let Some(i) = lower[from..].find("<img") {
        let start = from + i;
        let Some(len) = lower[start..].find('>') else {
            break;
        };
        let end = start + len + 1;
        from = end;
        let tag = &html[start..end];
        let Some(src_at) = attr_at(tag, "src") else {
            continue;
        };
        let Some(url) = web(&tag[src_at.clone()]) else {
            continue;
        };
        // the tag with its src (only: an `alt` or a `title` can hold the
        // same URL) given another value
        let with_src = |v: &str| format!("{}{v}{}", &tag[..src_at.start], &tag[src_at.end..]);
        let (w, h) = (number(attr(tag, "width")), number(attr(tag, "height")));
        let is_tracker = tracker(tag, w, h);
        if is_tracker && !out.trackers.contains(&url) {
            out.trackers.push(url.clone());
        }
        if !is_tracker && seen.insert(url.clone()) {
            out.pictures.push(url.clone());
        }
        // which listed picture this is (its laid-out box is looked at once
        // more after layout: a stylesheet can make it a pixel)
        let index = out.pictures.iter().position(|p| *p == url);
        let replaced = if show && !is_tracker {
            // the painter reads the same URL the fetcher fetched
            with_src(&url)
        } else {
            match (w, h) {
                (Some(w), Some(h)) if !is_tracker => with_src(&blank(w, h)),
                (Some(w), Some(h)) => with_src(&blank(w.min(2), h.min(2))),
                _ => hidden(&with_src(&blank(1, 1))),
            }
        };
        let replaced = match index {
            Some(i) if !is_tracker => mark(&replaced, i),
            _ => replaced,
        };
        res.push_str(&html[last..start]);
        res.push_str(&replaced);
        last = end;
    }
    res.push_str(&html[last..]);
    res
}

/// The name of the attribute that ties an `<img>` to its place in
/// [`Prepared::pictures`].
pub const PIC_ATTR: &str = "data-ewe-pic";

/// The tag with [`PIC_ATTR`] = `i` added.
fn mark(tag: &str, i: usize) -> String {
    let at = tag
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(tag.len());
    format!("{} {PIC_ATTR}=\"{i}\"{}", &tag[..at], &tag[at..])
}

/// The tag with `hidden` added.
fn hidden(tag: &str) -> String {
    match tag.strip_suffix("/>") {
        Some(t) => format!("{} hidden />", t.trim_end()),
        None => format!("{} hidden>", tag.trim_end_matches('>').trim_end()),
    }
}

/// A body with its nesting held to [`MAX_DEPTH`] and its stylesheets to
/// [`MAX_STYLE_BYTES`] / [`MAX_RULES`].
pub struct Tamed {
    pub html: String,
    /// Elements seen (start tags).
    pub elements: usize,
    /// Tags dropped for nesting too deep.
    pub flattened: usize,
    /// Bytes of `<style>` content dropped.
    pub css_dropped: usize,
    /// Bytes of text between the tags.
    pub text: usize,
}

const VOID: &[&str] = &[
    "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img", "input",
    "keygen", "link", "meta", "param", "source", "track", "wbr",
];
const RAW: &[&str] = &[
    "style",
    "script",
    "xmp",
    "iframe",
    "noembed",
    "noframes",
    "noscript",
    "plaintext",
    "textarea",
    "title",
];

/// Drop the tags nested deeper than [`MAX_DEPTH`] (their content stays, one
/// level up), count the elements and hold the `<style>`s to their budget
/// ([`cap_css`]). Reads the engine's serialised HTML (`clean`'s: `<` in text
/// is `&lt;`, attribute values quoted, end tags in order); anything else is
/// copied as it is.
pub fn tame(html: &str) -> Tamed {
    let b = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut kept: Vec<bool> = Vec::new();
    let mut depth = 0usize;
    let (mut elements, mut flattened) = (0usize, 0usize);
    let mut css = CssLeft {
        bytes: MAX_STYLE_BYTES,
        rules: MAX_RULES,
    };
    let mut css_dropped = 0usize;
    let mut text = 0usize;
    let mut i = 0;
    while i < b.len() {
        let Some(lt) = html[i..].find('<').map(|n| i + n) else {
            out.push_str(&html[i..]);
            text += html.len() - i;
            break;
        };
        out.push_str(&html[i..lt]);
        text += lt - i;
        let rest = &html[lt..];
        let next = b.get(lt + 1).copied().unwrap_or(0);
        // a comment, a doctype, a processing instruction: as they are
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(html.len(), |n| lt + n + 3);
            out.push_str(&html[lt..end]);
            i = end;
            continue;
        }
        if next == b'!' || next == b'?' {
            let end = rest.find('>').map_or(html.len(), |n| lt + n + 1);
            out.push_str(&html[lt..end]);
            i = end;
            continue;
        }
        let closing = next == b'/';
        let name_at = lt + 1 + usize::from(closing);
        let name_len = html[name_at..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == ':'))
            .unwrap_or(html.len() - name_at);
        if name_len == 0 {
            out.push('<');
            i = lt + 1;
            continue;
        }
        let name = html[name_at..name_at + name_len].to_ascii_lowercase();
        // the tag's end: the first '>' outside a quoted value
        let mut j = name_at + name_len;
        let mut quote = 0u8;
        while j < b.len() {
            match (quote, b[j]) {
                (0, b'"' | b'\'') => quote = b[j],
                (q, c) if q != 0 && c == q => quote = 0,
                (0, b'>') => break,
                _ => {}
            }
            j += 1;
        }
        let end = (j + 1).min(html.len());
        let tag = &html[lt..end];
        i = end;
        if closing {
            match kept.pop() {
                Some(true) => {
                    depth -= 1;
                    out.push_str(tag);
                }
                Some(false) => {}
                None => out.push_str(tag),
            }
            continue;
        }
        elements += 1;
        if RAW.contains(&name.as_str()) {
            // its text up to its end tag, as it is (a stylesheet within
            // what the body's stylesheets may keep)
            let stop = end_tag(html, i, &name);
            let stop_end = html[stop..].find('>').map_or(html.len(), |n| stop + n + 1);
            out.push_str(tag);
            let content = &html[i..stop];
            if name == "style" {
                let kept = cap_css(content, &mut css);
                css_dropped += content.len() - kept.len();
                out.push_str(kept);
            } else {
                out.push_str(content);
            }
            out.push_str(&html[stop..stop_end]);
            i = stop_end;
            continue;
        }
        if VOID.contains(&name.as_str()) || tag.ends_with("/>") {
            out.push_str(tag);
            continue;
        }
        let keep = depth < MAX_DEPTH;
        kept.push(keep);
        if keep {
            depth += 1;
            out.push_str(tag);
        } else {
            flattened += 1;
        }
    }
    Tamed {
        html: out,
        elements,
        flattened,
        css_dropped,
        text,
    }
}

/// Where the end tag `</name` of a raw-text element starting at `from` is
/// (ASCII case ignored), or the end of `html`. No lower-cased copy of the
/// rest: a body of many `<style>`s stays one pass.
fn end_tag(html: &str, from: usize, name: &str) -> usize {
    let b = html.as_bytes();
    let mut i = from;
    while let Some(n) = html[i..].find("</") {
        let at = i + n;
        let after = at + 2;
        if b.get(after..after + name.len())
            .is_some_and(|t| t.eq_ignore_ascii_case(name.as_bytes()))
        {
            return at;
        }
        i = after;
    }
    html.len()
}

/// What the body's stylesheets may still keep.
struct CssLeft {
    bytes: usize,
    rules: usize,
}

/// `css` cut after its last whole top-level item (a rule, an at-rule's
/// block or its statement) that fits what is `left`, which it then spends.
/// A rule is every `{` outside comments and strings, so the rules inside an
/// `@media` count too. All of it when it all fits.
fn cap_css<'a>(css: &'a str, left: &mut CssLeft) -> &'a str {
    let b = css.as_bytes();
    let (mut depth, mut rules) = (0usize, 0usize);
    // the end of the last whole item that fits, and its rules
    let (mut keep, mut keep_rules) = (0usize, 0usize);
    let fits = |end: usize, rules: usize| end <= left.bytes && rules <= left.rules;
    let mut i = 0;
    let mut whole = true;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i = css[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
            continue;
        }
        if c == b'"' || c == b'\'' {
            // a string ends at its quote or, unclosed, at a newline (as
            // CSS reads it: an unmatched quote hides no rules from the count)
            i += 1;
            while i < b.len() && b[i] != c && !matches!(b[i], b'\n' | b'\r' | 0x0c) {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i += 1;
            continue;
        }
        if c == b'\\' {
            i += 2;
            continue;
        }
        let end = match c {
            b'{' => {
                depth += 1;
                rules += 1;
                None
            }
            b'}' if depth > 0 => {
                depth -= 1;
                (depth == 0).then_some(i + 1)
            }
            b';' if depth == 0 => Some(i + 1),
            _ => None,
        };
        if let Some(end) = end {
            if !fits(end, rules) {
                whole = false;
                break;
            }
            (keep, keep_rules) = (end, rules);
        }
        if i >= left.bytes || rules > left.rules {
            whole = false;
            break;
        }
        i += 1;
    }
    if whole && fits(b.len(), rules) {
        (keep, keep_rules) = (b.len(), rules);
    }
    left.bytes -= keep;
    left.rules -= keep_rules;
    &css[..keep]
}

/// The web URLs named in `@font-face` rules.
pub fn font_urls(html: &str) -> HashSet<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = HashSet::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find("@font-face") {
        let start = from + i;
        let end = lower[start..].find('}').map_or(lower.len(), |n| start + n);
        from = end.max(start + 1);
        let block = &html[start..end];
        let lb = &lower[start..end];
        let mut k = 0;
        while let Some(j) = lb[k..].find("url(") {
            let s = k + j + 4;
            let close = lb[s..].find(')').map_or(lb.len(), |n| s + n);
            let u = block[s..close].trim().trim_matches(['"', '\'']);
            if let Some(u) = web(u) {
                out.insert(u);
            }
            k = close;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper() -> Paper {
        Paper {
            paper: "white".into(),
            ink: "black".into(),
            pad: 16.0,
        }
    }

    #[test]
    fn pictures_off_keep_their_declared_box_and_hide_without_one() {
        let html = r#"<p>a</p><img src="https://img.example/banner.png" width="560" height="168" alt="x"><img src="https://img.example/hero.jpg" style="width:100%"><img src="data:image/png;base64,AA">"#;
        let p = prepare(html, &paper(), false);
        assert!(
            !p.html.contains("https://img.example"),
            "no web URL left in the document"
        );
        assert!(p.html.contains("width%3D%22560%22%20height%3D%22168%22"));
        assert!(
            p.html.contains(" hidden>"),
            "a picture without a size is hidden"
        );
        assert!(
            p.html.contains("data:image/png;base64,AA"),
            "data: pictures stay"
        );
        assert_eq!(
            p.pictures,
            vec![
                "https://img.example/banner.png",
                "https://img.example/hero.jpg"
            ]
        );
    }

    #[test]
    fn a_tracking_pixel_is_never_listed_pictures_on_or_off() {
        let html = r#"<img src="https://track.shop.example/open.gif?u=1&amp;c=w26" width="1" height="1" alt="" style="display:block"><img src="https://x.example/a.png" style="display:none" width="300" height="100"><img src="https://cdn.example/logo.png" width="140" height="36">"#;
        for show in [false, true] {
            let p = prepare(html, &paper(), show);
            assert_eq!(p.trackers.len(), 2);
            assert_eq!(
                p.pictures,
                vec!["https://cdn.example/logo.png"],
                "show={show}"
            );
            assert!(!p.html.contains("track.shop.example"));
            assert!(!p.html.contains("x.example/a.png"));
        }
        let on = prepare(html, &paper(), true);
        assert!(on.html.contains("https://cdn.example/logo.png"));
    }

    #[test]
    fn web_fonts_are_listed_for_the_gate_to_refuse() {
        let html = r#"<style>@font-face{font-family:Lato;src:url("https://fonts.example/lato.woff2") format("woff2")}body{background:url(https://img.example/bg.png)}</style>"#;
        let p = prepare(html, &paper(), true);
        assert!(p.fonts.contains("https://fonts.example/lato.woff2"));
        assert!(!p.fonts.contains("https://img.example/bg.png"));
    }

    #[test]
    fn nesting_deeper_than_the_limit_loses_its_tags_not_its_text() {
        let n = 10_000;
        let html = format!("{}deep{}", "<div>".repeat(n), "</div>".repeat(n));
        let t = tame(&html);
        assert_eq!(t.elements, n);
        assert_eq!(t.flattened, n - MAX_DEPTH);
        assert_eq!(t.html.matches("<div>").count(), MAX_DEPTH);
        assert_eq!(t.html.matches("</div>").count(), MAX_DEPTH);
        assert!(t.html.contains("deep"));
        // tables and inline blocks the same way; quoted '>' and raw text kept
        let html = format!(
            "<style>a>b{{x:1}}</style>{}<img alt=\"a>b\">{}",
            "<table><tbody><tr><td>".repeat(100),
            "</td></tr></tbody></table>".repeat(100)
        );
        let t = tame(&html);
        assert_eq!(t.flattened, 400 - MAX_DEPTH);
        assert!(t.html.starts_with("<style>a>b{x:1}</style>"));
        assert!(t.html.contains("<img alt=\"a>b\">"));
        // ordinary mail is untouched
        let mail = r#"<div class="x"><p>Hi <b>there</b><br>you</p><!-- c --></div>"#;
        assert_eq!(tame(mail).html, mail);
        assert_eq!(tame(mail).elements, 4);
    }

    #[test]
    fn only_the_src_is_replaced_never_an_attribute_holding_the_same_url() {
        // the review's: an alt / a title holding the src's URL took the
        // blank, and the web URL stayed in src
        let u = "http://127.0.0.1:1";
        let html = format!(
            r#"<img alt="{u}/d.png" src="{u}/d.png" width="300" height="100"><img title="{u}/t.gif" src="{u}/t.gif" width="1" height="1">"#
        );
        for show in [false, true] {
            let p = prepare(&html, &paper(), show);
            let body = &p.html[p.html.find("<body>").unwrap()..];
            assert!(body.contains(&format!(r#"alt="{u}/d.png""#)), "{body}");
            assert!(body.contains(&format!(r#"title="{u}/t.gif""#)), "{body}");
            assert_eq!(
                body.contains(&format!(r#"src="{u}/d.png""#)),
                show,
                "show={show}: {body}"
            );
            assert!(!body.contains(&format!(r#"src="{u}/t.gif""#)), "{body}");
        }
        // a name inside another value is not the attribute
        let tag = r#"<img alt="see src=http://evil.example/x.png" data-x='width=1' src="https://real.example/a.png" width="300">"#;
        assert_eq!(attr(tag, "src"), Some("https://real.example/a.png"));
        assert_eq!(attr(tag, "width"), Some("300"));
        let p = prepare(tag, &paper(), false);
        assert_eq!(p.pictures, vec!["https://real.example/a.png"]);
        assert!(p.html.contains("see src=http://evil.example/x.png"));
        // unquoted, upper case, spaces around =, no value, the first wins
        let tag = "<IMG SRC = http://a.example/x.png?a=1 hidden src=\"http://b.example/\">";
        assert_eq!(attr(tag, "src"), Some("http://a.example/x.png?a=1"));
        assert_eq!(attr(tag, "hidden"), Some(""));
        assert_eq!(attr(tag, "alt"), None);
    }

    #[test]
    fn stylesheets_keep_whole_rules_up_to_the_budget() {
        // ordinary CSS: untouched, comments, strings and @media included
        let css = "/* { */ p{color:red} a[title='}{']{x:1}\n@media (max-width:600px){.a{b:c}.d{e:f}}@import url(x.css);";
        let t = tame(&format!("<style>{css}</style><p>x</p>"));
        assert_eq!(t.html, format!("<style>{css}</style><p>x</p>"));
        assert_eq!(t.css_dropped, 0);

        // the review's: 200 000 rules (4 MB) — cut to MAX_RULES whole rules,
        // the body kept, a second <style> gets nothing
        let rules: String = (0..200_000)
            .map(|i| format!("div.c{i}{{color:red}}"))
            .collect();
        let t = tame(&format!(
            "<style>{rules}</style><style>p{{x:1}}</style><div class=\"c1\">kept</div>"
        ));
        let kept = t.html.matches("{color:red}").count();
        assert_eq!(kept, MAX_RULES);
        assert!(
            t.html
                .contains("<style></style><div class=\"c1\">kept</div>")
        );
        assert_eq!(t.html.matches('{').count(), MAX_RULES, "whole rules only");
        assert!(t.css_dropped > 3 << 20);

        // by bytes: a few huge rules stop at MAX_STYLE_BYTES
        let big = format!("p{{content:\"{}\"}}", "x".repeat(200 << 10));
        let t = tame(&format!("<style>{big}{big}{big}{big}</style>"));
        assert_eq!(t.html.matches("content").count(), 2);
        assert!(t.html.len() <= MAX_STYLE_BYTES + 64);

        // an unclosed quote or comment hides no rules from the count
        let t = tame(&format!("<style>a{{content:'}}\n{rules}</style>"));
        assert!(t.html.matches('{').count() <= MAX_RULES);
        // an @media holding too many rules goes whole
        let t = tame(&format!("<style>p{{x:1}}@media all{{{rules}}}</style>"));
        assert_eq!(t.html, "<style>p{x:1}</style>");
        // many small stylesheets share one budget (and stay one pass)
        let many = "<style>b{x:1}</style>".repeat(10_000);
        let t = tame(&many);
        assert_eq!(t.html.matches("{x:1}").count(), MAX_RULES);
        assert_eq!(t.elements, 10_000);
        assert!(
            tame("<STYLE>a{}</Style ><p>x</p>")
                .html
                .ends_with("<p>x</p>")
        );
    }

    #[test]
    fn a_box_of_three_px_or_less_is_a_tracker_by_attribute_or_style() {
        let u = "https://t.example";
        let html = format!(
            r#"<img src="{u}/1.gif" width="1" height="1"><img src="{u}/2.gif" style="width:2px;height:2px"><img src="{u}/3.gif" width="3" height="3"><img src="{u}/4.gif" style="height: 0"><img src="{u}/ok.png" width="300" height="100" style="max-width:3px"><img src="{u}/pct.png" style="width:2%;height:2%">"#
        );
        let p = prepare(&html, &paper(), true);
        assert_eq!(p.trackers.len(), 4, "{:?}", p.trackers.len());
        assert_eq!(
            p.pictures,
            vec![format!("{u}/ok.png"), format!("{u}/pct.png")],
            "max-width is not width; a percentage is no pixel"
        );
        assert!(style_px("width:3px;height:1", "height") == Some(1.0));
        assert!(style_px("max-width:3px", "width").is_none());
    }

    #[test]
    fn urls_are_named_as_the_painter_parses_them() {
        let html = r#"<img src=" HTTP://Img.Example/a b.png" width="10" height="10"><img src="http:\\img.example\e.gif" width="10" height="10"><img src="//img.example/c.png" width="10" height="10">"#;
        let p = prepare(html, &paper(), false);
        assert_eq!(
            p.pictures,
            vec![
                "http://img.example/a%20b.png",
                "http://img.example/e.gif",
                "https://img.example/c.png"
            ]
        );
        let p = prepare(html, &paper(), true);
        assert!(p.html.contains(r#"src="http://img.example/a%20b.png""#));
        assert!(p.html.contains(r#"data-ewe-pic="2""#));
    }

    #[test]
    fn the_paper_wears_the_tokens() {
        let p = prepare(
            "<p>x</p>",
            &Paper {
                paper: "#ffffff".into(),
                ink: "#111111".into(),
                pad: 16.0,
            },
            false,
        );
        assert!(p.html.contains("background:#ffffff"));
        assert!(p.html.contains("color:#111111"));
        assert!(p.html.contains("padding:16px"));
        assert!(format!("{p:?}").contains("html"));
        assert!(!format!("{p:?}").contains("<p>x"));
    }
}
