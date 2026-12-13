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
//! [`MAX_ELEMENTS`] is shown as its text instead of laid out.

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

/// The document and what it asks of the web.
#[derive(Clone, Default, PartialEq)]
pub struct Prepared {
    pub html: String,
    /// Elements in the body (before [`MAX_DEPTH`] dropped any).
    pub elements: usize,
    /// Tags dropped for nesting deeper than [`MAX_DEPTH`].
    pub flattened: usize,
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
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before = lower[..at].chars().last();
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = lower[from..].trim_start();
        if !rest.starts_with('=') {
            continue;
        }
        let vstart = tag.len() - rest.len() + 1;
        let v = tag[vstart..].trim_start();
        let vstart = tag.len() - v.len();
        let (q, body) = match v.chars().next() {
            Some(c @ ('"' | '\'')) => (Some(c), &tag[vstart + 1..]),
            _ => (None, &tag[vstart..]),
        };
        let end = match q {
            Some(c) => body.find(c).unwrap_or(body.len()),
            None => body
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .unwrap_or(body.len()),
        };
        return Some(&body[..end]);
    }
    None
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
        let Some(src) = attr(tag, "src") else {
            continue;
        };
        let Some(url) = web(src) else { continue };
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
            tag.replacen(src, &url, 1)
        } else {
            match (w, h) {
                (Some(w), Some(h)) if !is_tracker => tag.replacen(src, &blank(w, h), 1),
                (Some(w), Some(h)) => tag.replacen(src, &blank(w.min(2), h.min(2)), 1),
                _ => hidden(&tag.replacen(src, &blank(1, 1), 1)),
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

/// A body with its nesting held to [`MAX_DEPTH`].
pub struct Tamed {
    pub html: String,
    /// Elements seen (start tags).
    pub elements: usize,
    /// Tags dropped for nesting too deep.
    pub flattened: usize,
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
/// level up) and count the elements. Reads the engine's serialised HTML
/// (`clean`'s: `<` in text is `&lt;`, attribute values quoted, end tags in
/// order); anything else is copied as it is.
pub fn tame(html: &str) -> Tamed {
    let b = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut kept: Vec<bool> = Vec::new();
    let mut depth = 0usize;
    let (mut elements, mut flattened) = (0usize, 0usize);
    let mut i = 0;
    while i < b.len() {
        let Some(lt) = html[i..].find('<').map(|n| i + n) else {
            out.push_str(&html[i..]);
            break;
        };
        out.push_str(&html[i..lt]);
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
            // its text up to its end tag, as it is
            let lower = html[i..].to_ascii_lowercase();
            let close = format!("</{name}");
            let stop = lower.find(&close).map_or(html.len(), |n| i + n);
            let stop_end = html[stop..].find('>').map_or(html.len(), |n| stop + n + 1);
            out.push_str(tag);
            out.push_str(&html[i..stop_end]);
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
    }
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
