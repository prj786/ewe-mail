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
