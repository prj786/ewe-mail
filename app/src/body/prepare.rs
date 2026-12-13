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
//! refuses them (0.1.0's frame allowed `font-src data:` only).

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

/// The document and what it asks of the web.
#[derive(Clone, Default, PartialEq)]
pub struct Prepared {
    pub html: String,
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
    let mut out = Prepared {
        fonts: font_urls(cleaned),
        ..Prepared::default()
    };
    let body = pictures(cleaned, show, &mut out);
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

/// A web URL as the painter and the fetcher take it (`//host/x` is https).
fn web(src: &str) -> Option<String> {
    let s = src.trim().replace("&amp;", "&");
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        Some(s)
    } else if s.starts_with("//") {
        Some(format!("https:{s}"))
    } else {
        None
    }
}

/// A box of `w`×`h` with nothing in it.
fn blank(w: u32, h: u32) -> String {
    format!(
        "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20width%3D%22{w}%22%20height%3D%22{h}%22%2F%3E"
    )
}

/// Is this picture a tracking pixel: a declared box of 2 px or less, or one
/// its style hides?
fn tracker(tag: &str, w: Option<u32>, h: Option<u32>) -> bool {
    if w.is_some_and(|w| w <= 2) && h.is_none_or(|h| h <= 2)
        || h.is_some_and(|h| h <= 2) && w.is_none()
    {
        return true;
    }
    let style = attr(tag, "style")
        .unwrap_or("")
        .to_ascii_lowercase()
        .replace(' ', "");
    style.contains("display:none")
        || style.contains("visibility:hidden")
        || style.contains("opacity:0;")
        || style.ends_with("opacity:0")
        || ["width:0", "width:1px", "height:0", "height:1px"]
            .iter()
            .any(|p| style.contains(p) && !style.contains(&format!("{p}0")))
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
        let replaced = if show && !is_tracker {
            if seen.insert(url.clone()) {
                out.pictures.push(url.clone());
            }
            // the painter reads the same URL the fetcher fetched (`//host`
            // as https)
            if src.trim_start().starts_with("//") {
                tag.replacen(src, &format!("https:{}", src.trim_start()), 1)
            } else {
                tag.to_string()
            }
        } else {
            if !is_tracker && seen.insert(url.clone()) {
                out.pictures.push(url.clone());
            }
            match (w, h) {
                (Some(w), Some(h)) if !is_tracker => tag.replacen(src, &blank(w, h), 1),
                (Some(w), Some(h)) => tag.replacen(src, &blank(w.min(2), h.min(2)), 1),
                _ => hidden(&tag.replacen(src, &blank(1, 1), 1)),
            }
        };
        res.push_str(&html[last..start]);
        res.push_str(&replaced);
        last = end;
    }
    res.push_str(&html[last..]);
    res
}

/// The tag with `hidden` added.
fn hidden(tag: &str) -> String {
    match tag.strip_suffix("/>") {
        Some(t) => format!("{} hidden />", t.trim_end()),
        None => format!("{} hidden>", tag.trim_end_matches('>').trim_end()),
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
