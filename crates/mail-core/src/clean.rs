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

/// Does the cleaned HTML still name a picture, font or background on the
/// web? Only http(s) (and protocol-relative) URLs count: data: is local.
pub fn names_remote(html: &str) -> bool {
    let l = html.to_ascii_lowercase();
    let attrs = [
        "src=\"http",
        "src='http",
        "src=\"//",
        "src='//",
        "background=\"http",
        "background='http",
        "poster=\"http",
    ];
    if attrs.iter().any(|a| l.contains(a)) {
        return true;
    }
    // CSS: url(http…), url("http…"), url('//…'), @import
    let mut i = 0;
    while let Some(p) = l[i..].find("url(") {
        let after = l[i + p + 4..].trim_start().trim_start_matches(['"', '\'']);
        if after.starts_with("http") || after.starts_with("//") {
            return true;
        }
        i += p + 4;
    }
    l.contains("@import")
}

/// The deepest an element may nest in a mail before it is cleaned: deeper
/// start tags (and their end tags) are dropped, their content kept one level
/// up. The HTML parser's scope checks walk the open elements on every tag,
/// so 10 000 nested `<div>`s took seconds; real mail nests a few dozen.
pub const MAX_DEPTH: usize = 200;

/// Elements that never nest: no end tag (void), or closed by the parser
/// when a sibling or a block starts (`p`, the document's own).
const FLAT: &[&str] = &[
    "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img", "input",
    "keygen", "link", "meta", "param", "source", "track", "wbr", "p", "html", "head", "body",
    "image",
];
/// Whose text runs to their end tag, tags and all.
const RAW: &[&str] = &[
    "script", "style", "textarea", "title", "xmp", "iframe", "noembed", "noframes", "noscript",
];
/// A `</x>` of most elements is ignored past one of these (the parser's
/// "special" elements); a start of one of the table's or a list's parts
/// closes the open one of its kind no further than its table or list.
const SPECIAL: &[&str] = &[
    "address",
    "applet",
    "article",
    "aside",
    "blockquote",
    "button",
    "caption",
    "center",
    "colgroup",
    "dd",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "li",
    "listing",
    "main",
    "marquee",
    "menu",
    "nav",
    "object",
    "ol",
    "pre",
    "section",
    "select",
    "summary",
    "table",
    "tbody",
    "td",
    "template",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
];
const BLOCK_ENDS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "button",
    "center",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "header",
    "hgroup",
    "listing",
    "main",
    "menu",
    "nav",
    "ol",
    "pre",
    "section",
    "summary",
    "ul",
    "table",
    "tbody",
    "thead",
    "tfoot",
    "tr",
    "td",
    "th",
    "li",
    "dd",
    "dt",
    "form",
    "select",
    "caption",
];
const SCOPE: &[&str] = &[
    "applet", "caption", "html", "table", "td", "th", "marquee", "object", "template",
];

/// Hold a raw mail's nesting to [`MAX_DEPTH`] before the parser sees it —
/// one pass, at most `MAX_DEPTH` steps per tag. The open elements are kept
/// as the parser would keep them, roughly: an end tag closes through what
/// was left open above its element (but not past a table or a cell, or for
/// most tags a block), a cell, row or list item closes the one before it;
/// what the parser would ignore is ignored here too. A mail that never goes
/// deeper than the limit comes back unchanged.
pub fn cap_depth(html: &str) -> std::borrow::Cow<'_, str> {
    let b = html.as_bytes();
    let mut out = String::new();
    let mut copied = 0; // html[..copied] is in `out` or was dropped
    let mut open: Vec<String> = Vec::new();
    let mut dropped: HashMap<String, usize> = HashMap::new();
    let mut changed = false;
    let mut i = 0;
    let name_end = |from: usize| {
        let mut j = from;
        while j < b.len() && !(b[j].is_ascii_whitespace() || b[j] == b'>' || b[j] == b'/') {
            j += 1;
        }
        j
    };
    while let Some(n) = html[i..].find('<') {
        let lt = i + n;
        let rest = &b[lt..];
        if rest.starts_with(b"<!--") {
            i = html[lt + 4..]
                .find("-->")
                .map_or(b.len(), |e| lt + 4 + e + 3);
            continue;
        }
        let closing = rest.get(1) == Some(&b'/');
        let first = rest.get(1 + usize::from(closing)).copied().unwrap_or(0);
        if !first.is_ascii_alphabetic() {
            // a doctype, a processing instruction, a '<' in text
            i = lt + 1;
            continue;
        }
        let name_at = lt + 1 + usize::from(closing);
        let ne = name_end(name_at);
        let name = html[name_at..ne].to_ascii_lowercase();
        // the tag's end: '>' outside a quoted attribute value
        let mut j = ne;
        let mut quote = 0u8;
        let mut after_eq = false;
        while j < b.len() {
            let c = b[j];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'>' {
                break;
            } else if after_eq && (c == b'"' || c == b'\'') {
                quote = c;
            }
            if !c.is_ascii_whitespace() {
                after_eq = c == b'=';
            }
            j += 1;
        }
        let end = (j + 1).min(b.len());
        i = end;
        let n = name.as_str();
        if closing {
            if let Some(d) = dropped.get_mut(n).filter(|d| **d > 0) {
                *d -= 1;
                out.push_str(&html[copied..lt]);
                copied = end;
                changed = true;
                continue;
            }
            // the open element it closes, if the parser would close one
            let at = open.iter().rposition(|o| o == n);
            let stop = open.iter().rposition(|o| {
                o != n
                    && (SCOPE.contains(&o.as_str())
                        || !BLOCK_ENDS.contains(&n) && SPECIAL.contains(&o.as_str()))
            });
            if let Some(at) = at {
                if stop.is_none_or(|s| s < at) {
                    open.truncate(at);
                }
            }
            continue;
        }
        if RAW.contains(&n) {
            let close = format!("</{n}");
            let lower_rest = html[end..].to_ascii_lowercase();
            i = lower_rest.find(&close).map_or(b.len(), |e| end + e);
            continue;
        }
        if FLAT.contains(&n) {
            continue;
        }
        // a part of a table or a list closes the open one of its kind
        let kin: &[&str] = match n {
            "td" | "th" => &["td", "th"],
            "tr" => &["tr"],
            "tbody" | "thead" | "tfoot" => &["tbody", "thead", "tfoot"],
            "li" => &["li"],
            "dt" | "dd" => &["dt", "dd"],
            "option" => &["option"],
            _ => &[],
        };
        if !kin.is_empty() {
            let bound: &[&str] = match n {
                "li" => &["ul", "ol", "menu", "table", "td", "th"],
                "dt" | "dd" => &["dl", "table", "td", "th"],
                "option" => &["select", "optgroup"],
                _ => &["table"],
            };
            let at = open
                .iter()
                .rposition(|o| kin.contains(&o.as_str()) || bound.contains(&o.as_str()));
            if let Some(at) = at.filter(|at| kin.contains(&open[*at].as_str())) {
                open.truncate(at);
            }
        }
        if open.len() >= MAX_DEPTH {
            *dropped.entry(name).or_default() += 1;
            out.push_str(&html[copied..lt]);
            copied = end;
            changed = true;
        } else {
            open.push(name);
        }
    }
    if !changed {
        return std::borrow::Cow::Borrowed(html);
    }
    out.push_str(&html[copied..]);
    std::borrow::Cow::Owned(out)
}

pub fn clean(html: &str, cids: &HashMap<String, String>) -> Cleaned {
    let html = &*cap_depth(html);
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

    #[test]
    fn nesting_beyond_the_limit_is_dropped_before_the_parser_and_quickly() {
        for (open, close) in [
            ("<div>", "</div>"),
            ("<table><tr><td>", "</td></tr></table>"),
            ("<span style=\"display:inline-block\">", "</span>"),
            ("<b>", "</b>"),
            ("<ul><li>", "</li></ul>"),
        ] {
            let n = 10_000;
            let raw = format!("{}deep{}", open.repeat(n), close.repeat(n));
            let t = std::time::Instant::now();
            let capped = cap_depth(&raw);
            assert!(
                t.elapsed() < std::time::Duration::from_millis(500),
                "{open}"
            );
            let opens = capped.matches(open.split('>').next().unwrap()).count();
            assert!(opens <= MAX_DEPTH, "{open}: {opens} left");
            assert!(capped.contains("deep"));
            let t = std::time::Instant::now();
            let c = clean(&raw, &HashMap::new());
            // a debug build: the release one is many times faster
            eprintln!("clean of {n} × {open}: {:?}", t.elapsed());
            assert!(
                t.elapsed() < std::time::Duration::from_secs(2),
                "{open}: {:?}",
                t.elapsed()
            );
            assert!(c.html.contains("deep"));
        }
        // end tags that close nothing can't hide depth (`</b>` with no <b>)
        let raw = format!("{}x", "<div></b>".repeat(10_000));
        assert!(cap_depth(&raw).matches("<div>").count() <= MAX_DEPTH);
        // a table of cells left open, rows, lists: not nesting at all
        let raw = format!("<table>{}</table>", "<tr><td>a<td>b".repeat(5_000));
        assert!(matches!(cap_depth(&raw), std::borrow::Cow::Borrowed(_)));
        let raw = format!(
            "<ul>{}</ul><p>{}",
            "<li>x".repeat(5_000),
            "<p>y".repeat(5_000)
        );
        assert!(matches!(cap_depth(&raw), std::borrow::Cow::Borrowed(_)));
        // tags left open inside closed blocks are closed with them
        let raw = format!("{}x", "<div><font><b>a</div>".repeat(5_000));
        assert!(matches!(cap_depth(&raw), std::borrow::Cow::Borrowed(_)));
        // ordinary mail is untouched
        let mail = r#"<html><head><style>p>b{x:1}</style></head><body><div class="a"><p>Hi <b>there</b><br><img src="x" alt="a>b"></div><!-- <div> --></body></html>"#;
        assert_eq!(cap_depth(mail), mail);
    }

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
