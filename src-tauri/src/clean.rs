//! The HTML cleaner (docs/PLAN.md §4.5). A message's HTML is someone else's
//! document; what reaches the window is what ammonia lets through: no
//! scripts, frames, forms or event handlers, links only to http(s)/mailto,
//! pictures only as data: or http(s) URLs. `style` stays (the frame's CSP
//! limits what CSS can fetch). `cid:` pictures become data: URLs first, so
//! the frame needs no access to anything.

use std::collections::HashMap;

/// A cleaned document and whether it still asks the web for pictures,
/// fonts or backgrounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    pub html: String,
    pub remote: bool,
}

/// The largest inline picture that becomes a data: URL (§4.5).
pub const MAX_CID_BYTES: usize = 5 * 1024 * 1024;

fn builder() -> ammonia::Builder<'static> {
    let mut b = ammonia::Builder::default();
    // mail is full of layout tables and old presentational tags
    b.add_tags(["font", "center", "style", "u", "s", "small", "big", "tt"]);
    b.rm_clean_content_tags(["style"]);
    b.add_tag_attributes("font", ["color", "face", "size"]);
    b.add_tag_attributes("img", ["width", "height", "align", "border"]);
    b.add_tag_attributes(
        "table",
        [
            "width",
            "height",
            "cellpadding",
            "cellspacing",
            "border",
            "align",
            "bgcolor",
        ],
    );
    b.add_tag_attributes(
        "td",
        [
            "width", "height", "colspan", "rowspan", "align", "valign", "bgcolor",
        ],
    );
    b.add_tag_attributes(
        "th",
        [
            "width", "height", "colspan", "rowspan", "align", "valign", "bgcolor",
        ],
    );
    b.add_tag_attributes("tr", ["align", "valign", "bgcolor"]);
    b.add_tag_attributes("a", ["target"]);
    b.add_generic_attributes(["style", "class", "id", "dir", "lang", "align", "bgcolor"]);
    b.url_schemes(["http", "https", "mailto", "data"].into_iter().collect());
    b.link_rel(Some("noopener noreferrer"));
    // data: is for pictures only — a data: link would open a document
    b.attribute_filter(|element, attribute, value| {
        let v = value.trim_start().to_ascii_lowercase();
        if v.starts_with("data:")
            && !(element == "img" && attribute == "src" && v.starts_with("data:image/"))
        {
            return None;
        }
        // CSS can name URLs too; strip only the dangerous schemes, the CSP
        // handles the rest
        if attribute == "style"
            && (v.contains("javascript:") || v.contains("vbscript:") || v.contains("expression("))
        {
            return None;
        }
        Some(value.into())
    });
    b
}

/// Replace `cid:<id>` references with the pictures' data: URLs.
fn inline_cids(html: &str, cids: &HashMap<String, String>) -> String {
    if cids.is_empty() || !html.contains("cid:") {
        return html.to_string();
    }
    let mut out = html.to_string();
    for (id, data) in cids {
        for (q, close) in [("\"cid:", "\""), ("'cid:", "'"), ("(cid:", ")")] {
            let needle = format!("{q}{id}{close}");
            let open = &q[..1];
            out = out.replace(&needle, &format!("{open}{data}{close}"));
        }
    }
    out
}

/// A `<style>` block inside `<head>` would be dropped with the head; lift
/// such blocks into the body first.
fn lift_head_styles(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let Some(head_end) = lower.find("</head>") else {
        return html.to_string();
    };
    let head = &html[..head_end];
    let mut styles = String::new();
    let mut i = 0;
    let lower_head = &lower[..head_end];
    while let Some(s) = lower_head[i..].find("<style") {
        let start = i + s;
        let Some(e) = lower_head[start..].find("</style>") else {
            break;
        };
        let end = start + e + "</style>".len();
        styles.push_str(&head[start..end]);
        i = end;
    }
    if styles.is_empty() {
        return html.to_string();
    }
    format!("{styles}{}", &html[head_end..])
}

/// Undo the entities the serializer writes into attribute values: a
/// `style='…url("http…")'` comes out as `url(&quot;http…&quot;)` and names
/// the web just the same. One pass, so `&amp;quot;` stays `&quot;`.
fn decode_entities(s: &str) -> String {
    const ENTITIES: [(&str, char); 5] = [
        ("&quot;", '"'),
        ("&#34;", '"'),
        ("&apos;", '\''),
        ("&#39;", '\''),
        ("&amp;", '&'),
    ];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        match ENTITIES.iter().find(|(e, _)| rest.starts_with(e)) {
            Some((e, c)) => {
                out.push(*c);
                rest = &rest[e.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Undo CSS escapes the way the engine's CSS tokenizer does (css-syntax
/// §4.3.7): `\68` and `\000068 ` are "h", `\h` is "h", and a backslash
/// before a newline is a line continuation that vanishes.
fn decode_css_escapes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.peek().copied() {
            None => {}
            Some('\n' | '\x0c') => {
                it.next();
            }
            Some('\r') => {
                it.next();
                it.next_if_eq(&'\n');
            }
            Some(h) if h.is_ascii_hexdigit() => {
                let mut v = 0u32;
                for _ in 0..6 {
                    match it.next_if(char::is_ascii_hexdigit) {
                        Some(d) => v = v * 16 + d.to_digit(16).unwrap_or(0),
                        None => break,
                    }
                }
                // one whitespace after the digits belongs to the escape
                if it.next_if_eq(&'\r').is_some() {
                    it.next_if_eq(&'\n');
                } else {
                    it.next_if(|w| matches!(w, ' ' | '\t' | '\n' | '\x0c'));
                }
                out.push(
                    char::from_u32(v)
                        .filter(|&c| c != '\0')
                        .unwrap_or('\u{fffd}'),
                );
            }
            Some(other) => {
                it.next();
                out.push(other);
            }
        }
    }
    out
}

/// Does the URL that starts here (an attribute value, or a CSS string or
/// url() after its quote) go to the web? Read as a URL parser reads it:
/// leading spaces and control characters go, tabs and newlines inside are
/// dropped; then `http:`, `https:` or protocol-relative `//` (a backslash
/// counts as a slash). `rest` is lower-case.
fn is_web(rest: &str) -> bool {
    let head: String = rest
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .take(6)
        .collect();
    let mut two = head.chars();
    head.starts_with("http:")
        || head.starts_with("https:")
        || matches!(
            (two.next(), two.next()),
            (Some('/' | '\\'), Some('/' | '\\'))
        )
}

/// What follows each `needle` in `hay`.
fn after_each<'a>(hay: &'a str, needle: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    hay.match_indices(needle)
        .map(move |(i, _)| &hay[i + needle.len()..])
}

/// A value after `=` or `(`: past the spaces and one opening quote.
fn unquoted(rest: &str) -> &str {
    let v = rest.trim_start_matches(|c: char| c <= ' ');
    v.strip_prefix(['"', '\'']).unwrap_or(v)
}

/// `image-set("http…" 1x)`: the strings in it are URLs too. Looks at each
/// string up to the closing parenthesis; says whether one names the web
/// and where in `rest` it stopped looking.
fn image_set_names_web(rest: &str) -> (bool, usize) {
    let mut depth = 1;
    let mut chars = rest.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' | '\'' => {
                if is_web(&rest[i + 1..]) {
                    return (true, i);
                }
                for (_, d) in chars.by_ref() {
                    if d == c || d == '\n' {
                        break;
                    }
                }
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return (false, i);
                }
            }
            '<' | '>' | ';' | '}' => return (false, i),
            _ => {}
        }
    }
    (false, rest.len())
}

/// Every `image-set(` in the CSS, each part of it read once: one nested in
/// another was already read with it (a mail of nested image-sets stays a
/// linear read, not a quadratic one).
fn any_image_set_names_web(css: &str) -> bool {
    const F: &str = "image-set(";
    let mut read_to = 0;
    for (i, _) in css.match_indices(F) {
        if i < read_to {
            continue;
        }
        let start = i + F.len();
        let (web, end) = image_set_names_web(&css[start..]);
        if web {
            return true;
        }
        read_to = start + end;
    }
    false
}

/// Does the cleaned HTML still name a picture, font or background on the
/// web? Only http(s) (and protocol-relative) URLs count: data: is local.
///
/// This decides only whether the window offers "Show pictures"; it does
/// NOT decide whether pictures load. That is the person's say alone (Show,
/// Always for the sender, `remote_images = always`) and the frame's CSP
/// holds to it, because a scan of text can always miss what the engine
/// still fetches. Still it reads the HTML the way the engine will: the
/// serializer's entities undone, CSS escapes and line continuations
/// decoded, the spaces a URL parser drops skipped — 0.1.0 missed
/// `url(\68ttp://…)`, `src=" http://…"` and `url("\⏎http://…")`.
pub fn names_remote(html: &str) -> bool {
    let html = decode_entities(html).to_ascii_lowercase();
    // pictures named by attributes: src="http…", src=" http…", src="//…"
    for name in ["src=", "background=", "poster="] {
        if after_each(&html, name).any(|rest| is_web(unquoted(rest))) {
            return true;
        }
    }
    // CSS: url(http…), url( "\68ttp…"), src("http…"), image-set("http…"),
    // @import — escapes decoded first, so `u\72l(` is url( too
    let css = decode_css_escapes(&html).to_ascii_lowercase();
    for f in ["url(", "src("] {
        if after_each(&css, f).any(|rest| is_web(unquoted(rest))) {
            return true;
        }
    }
    any_image_set_names_web(&css) || css.contains("@import")
}

pub fn clean(html: &str, cids: &HashMap<String, String>) -> Cleaned {
    let with_cids = inline_cids(&lift_head_styles(html), cids);
    let out = builder().clean(&with_cids).to_string();
    let remote = names_remote(&out);
    Cleaned { html: out, remote }
}

/// The HTML as readable text, for `Message.text` when a message has no
/// plain part and for snippets.
pub fn html_to_text(html: &str) -> String {
    mail_parser::decoders::html::html_to_text(html)
}

/// One line of at most `max` characters, for a list row.
pub fn snippet(text: &str, max: usize) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    let mut cut: String = one.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(html: &str) -> Cleaned {
        clean(html, &HashMap::new())
    }

    #[test]
    fn scripts_handlers_and_frames_go() {
        let out = c(
            r#"<p onclick="x()">Hi</p><script>alert(1)</script><iframe src="https://x"></iframe><form><input><button>b</button></form><object></object><embed><link rel=stylesheet href="https://x"><meta http-equiv=refresh><base href="https://x">"#,
        );
        assert!(!out.html.contains("script"));
        assert!(!out.html.contains("onclick"));
        assert!(!out.html.contains("iframe"));
        assert!(
            !out.html.contains("<form")
                && !out.html.contains("<input")
                && !out.html.contains("<button")
        );
        assert!(
            !out.html.contains("<link")
                && !out.html.contains("<meta")
                && !out.html.contains("<base")
        );
        assert!(out.html.contains("<p>Hi</p>"));
        assert!(!out.remote);
    }

    #[test]
    fn dangerous_links_go_and_good_ones_stay() {
        let out = c(
            r#"<a href="javascript:alert(1)">a</a><a href="vbscript:x">b</a><a href="data:text/html,hi">c</a><a href="https://ewe.example/x">d</a><a href="mailto:me@x.y">e</a>"#,
        );
        assert!(!out.html.contains("javascript:"));
        assert!(!out.html.contains("vbscript:"));
        assert!(!out.html.contains("data:text"));
        assert!(out.html.contains(r#"href="https://ewe.example/x""#));
        assert!(out.html.contains(r#"href="mailto:me@x.y""#));
        assert!(out.html.contains("noopener"));
    }

    #[test]
    fn style_stays_pictures_decide_remote() {
        let out = c(
            r#"<html><head><style>p{color:red}</style></head><body><p style="font-weight:bold">x</p><img src="data:image/png;base64,iVBORw0KGgo="></body></html>"#,
        );
        assert!(
            out.html.contains("<style>p{color:red}</style>"),
            "{}",
            out.html
        );
        assert!(out.html.contains(r#"style="font-weight:bold""#));
        assert!(out.html.contains("data:image/png;base64,iVBORw0KGgo="));
        assert!(!out.remote);

        assert!(c(r#"<img src="https://t.example/p.png">"#).remote);
        assert!(c(r#"<p style="background:url(https://t.example/b.png)">x</p>"#).remote);
        assert!(c(r#"<style>@import url(https://t.example/f.css);</style>"#).remote);
        assert!(c(r#"<p style="background:url('//t.example/b.png')">x</p>"#).remote);
        let bad_style = c(r#"<p style="width:expression(alert(1))">x</p>"#);
        assert!(!bad_style.html.contains("expression"));
    }

    /// 0.1.0's scan called these local, and the window then let them load
    /// unasked. The window no longer trusts the scan (pictures wait for the
    /// person), but the scan should still see them, so the bar is offered.
    #[test]
    fn remote_spelled_the_way_an_engine_still_fetches() {
        let remote = [
            // CSS escapes: \68 is "h", \000068 + one space too, \h is h
            r#"<p style="background:url(\68ttp://t.example/b.png)">x</p>"#,
            r#"<p style="background:url('\000068 ttp://t.example/b.png')">x</p>"#,
            r#"<style>p{background:url("\h\t\t\p://t.example/b.png")}</style><p>x</p>"#,
            r#"<p style="background:u\72l(http://t.example/b.png)">x</p>"#,
            r#"<style>@\69mport "https://t.example/f.css";</style>"#,
            // a leading space or control character: the URL parser drops it
            r#"<img src=" http://t.example/p.png">"#,
            r#"<img src="&#10;&#9; https://t.example/p.png">"#,
            r#"<img src="&#1;http://t.example/p.png">"#,
            r#"<p style="background:url(' http://t.example/b.png')">x</p>"#,
            r#"<p style="background:url(   	http://t.example/b.png)">x</p>"#,
            // tabs and newlines inside a URL are dropped too
            r#"<img src="ht&#9;tp://t.example/p.png">"#,
            // CSS line continuation: backslash, newline, gone
            "<p style=\"background:url('\\\nhttp://t.example/b.png')\">x</p>",
            "<style>p{background:url(\"\\\r\nhttp://t.example/b.png\")}</style><p>x</p>",
            // the serializer writes a quote inside a style as &quot;
            r#"<p style='background:url("http://t.example/b.png")'>x</p>"#,
            // the strings in image-set() are URLs
            r#"<p style="background-image:image-set('https://t.example/b.png' 1x)">x</p>"#,
            r#"<p style="background-image:-webkit-image-set(url(a.png) 1x, 'https://t.example/b.png' 2x)">x</p>"#,
            // the scheme in any case, and without its slashes
            r#"<img src="HTTPS://T.EXAMPLE/P.PNG">"#,
            r#"<img src="http:t.example/p.png">"#,
        ];
        for html in remote {
            let out = c(html);
            assert!(out.remote, "missed: {html}\ncleaned: {}", out.html);
        }
    }

    #[test]
    fn local_stays_local() {
        let local = [
            r#"<p>Hello</p>"#,
            r#"<img src="data:image/png;base64,iVBORw0KGgo=">"#,
            // links are not fetched; a URL in the text is not either
            r#"<a href="https://t.example/x">see (https://t.example/x)</a>"#,
            r#"<p>url: https://t.example/x</p>"#,
            r#"<p style="background:url(data:image/png;base64,iVBORw0KGgo=)">x</p>"#,
            r#"<p style="background:url('\64 ata:image/png;base64,iVBORw0KGgo=')">x</p>"#,
            r#"<p style="background-image:image-set('data:image/png;base64,iVBORw0KGgo=' 1x)">x</p><a href="https://t.example/x">x</a>"#,
            r#"<p style="color:red;font-family:'Helvetica Neue'">x</p><a href="http://t.example/">x</a>"#,
        ];
        for html in local {
            let out = c(html);
            assert!(!out.remote, "remote?: {html}\ncleaned: {}", out.html);
        }
    }

    #[test]
    fn nested_image_sets_are_read_once() {
        // 100 000 nested image-sets: read once, not once per image-set
        let deep = "<p style=\"background:".to_string() + &"image-set(".repeat(100_000);
        let t = std::time::Instant::now();
        assert!(!names_remote(&(deep.clone() + "'a.png' 1x)\">x</p>")));
        assert!(names_remote(
            &(deep + "'http://t.example/b.png' 1x)\">x</p>")
        ));
        assert!(t.elapsed().as_secs() < 5, "took {:?}", t.elapsed());
    }

    #[test]
    fn css_escapes_decode_like_a_tokenizer() {
        assert_eq!(decode_css_escapes(r"\68ttp"), "http");
        assert_eq!(decode_css_escapes(r"\000068 ttp"), "http");
        assert_eq!(decode_css_escapes("\\68\r\nttp"), "http");
        assert_eq!(decode_css_escapes(r"\h\t\t\p"), "http");
        assert_eq!(decode_css_escapes("a\\\nb\\\r\nc\\\x0cd"), "abcd");
        assert_eq!(decode_css_escapes(r"\0 x\110000 y"), "\u{fffd}x\u{fffd}y");
        assert_eq!(decode_css_escapes(r#"\'q\"\\"#), r#"'q"\"#);
        assert_eq!(decode_css_escapes("end\\"), "end");
        assert_eq!(
            decode_entities("&amp;quot;&quot;&#39;&lt;"),
            "&quot;\"'&lt;"
        );
    }

    #[test]
    fn cid_pictures_become_data_urls() {
        let mut cids = HashMap::new();
        cids.insert(
            "img1@x".to_string(),
            "data:image/gif;base64,R0lGODlh".to_string(),
        );
        let out = clean(r#"<img src="cid:img1@x"><img src="cid:missing@x">"#, &cids);
        assert!(out.html.contains("data:image/gif;base64,R0lGODlh"));
        assert!(!out.html.contains("cid:img1"));
        // an unresolved cid: is not a URL we allow; the img keeps no src
        assert!(!out.html.contains("cid:missing"));
        assert!(!out.remote);
    }

    #[test]
    fn text_and_snippets() {
        let t = html_to_text("<p>Hello <b>world</b></p><p>Bye</p>");
        assert!(t.contains("Hello world"));
        assert!(t.contains("Bye"));
        assert_eq!(snippet("  a\n b   c ", 200), "a b c");
        assert_eq!(snippet("abcdef", 4), "abc…");
    }
}
