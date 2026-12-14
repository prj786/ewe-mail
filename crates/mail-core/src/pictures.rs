//! Pictures from the web for an HTML body — fetched only when the person
//! allowed them (Show, Always for a sender, or `remote_images = always`),
//! and only the URLs the body's painter asked for (docs/MAIL-LIBEWE.md: one
//! network gate). The painter itself has no network: it is handed what this
//! fetched, and answers everything else with a blank.
//!
//! The fetch is a plain GET: no cookies, no Referer, a generic agent, only
//! `http(s)`, at most [`MAX_PICTURES`] pictures of [`MAX_BYTES`] each, an
//! image content type or nothing, a time limit per picture and for the lot.
//! A picture that fails is simply not there (the box stays blank).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;

/// The most pictures one body may fetch.
pub const MAX_PICTURES: usize = 64;
/// The largest picture taken (§4.5's limit for inline ones).
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// At once.
const PARALLEL: usize = 6;
const EACH: Duration = Duration::from_secs(15);
const ALL: Duration = Duration::from_secs(30);

/// Fetched pictures by URL.
#[derive(Clone, Default)]
pub struct Pictures(pub HashMap<String, Arc<Vec<u8>>>);

impl std::fmt::Debug for Pictures {
    // the URLs can carry who the mail was for (a tracking id): counts only
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pictures({})", self.0.len())
    }
}

impl Pictures {
    pub fn get(&self, url: &str) -> Option<&Arc<Vec<u8>>> {
        self.0.get(url)
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A URL this fetcher would ask for: http(s), one line, no credentials in it.
pub fn fetchable(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && url.len() <= 4096
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
        && !url
            .split("//")
            .nth(1)
            .and_then(|rest| rest.split('/').next())
            .is_some_and(|host| host.contains('@'))
}

/// The most pixels one picture may decode to (4096 × 4096): a 470 KB PNG can
/// say 11 000 × 11 000 and decode to half a gigabyte, twice over once painted.
pub const MAX_PIXELS: u64 = 4096 * 4096;

/// What a picture's first bytes say it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
    Svg,
    /// A font (`data:` fonts pass the painter's gate as 0.1.0's `font-src
    /// data:` let them).
    Font,
    /// Anything else (AVIF, TIFF, EXR, HDR, ICO, …): not shown.
    Other,
}

/// The kind of a picture and the size its header declares (width × height,
/// when the format says it before any pixel). Reads headers only.
pub fn sniff(b: &[u8]) -> (Kind, Option<(u32, u32)>) {
    let be16 = |i: usize| {
        b.get(i..i + 2)
            .map(|x| u32::from(u16::from_be_bytes([x[0], x[1]])))
    };
    let le16 = |i: usize| {
        b.get(i..i + 2)
            .map(|x| u32::from(u16::from_le_bytes([x[0], x[1]])))
    };
    let be32 = |i: usize| {
        b.get(i..i + 4)
            .map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
    };
    let le32 = |i: usize| {
        b.get(i..i + 4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
    };
    let both = |w: Option<u32>, h: Option<u32>| w.zip(h);
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (Kind::Png, both(be32(16), be32(20)));
    }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        return (Kind::Gif, both(le16(6), le16(8)));
    }
    if b.starts_with(&[0xff, 0xd8]) {
        // the segments up to the first frame header (SOF0–SOF15 but DHT,
        // JPG and DAC)
        let mut i = 2;
        while i + 4 <= b.len() {
            if b[i] != 0xff {
                i += 1;
                continue;
            }
            let m = b[i + 1];
            if m == 0xff || m == 0x01 || (0xd0..=0xd8).contains(&m) {
                i += if m == 0xff { 1 } else { 2 };
                continue;
            }
            let len = be16(i + 2).unwrap_or(0) as usize;
            if (0xc0..=0xcf).contains(&m) && ![0xc4, 0xc8, 0xcc].contains(&m) {
                return (Kind::Jpeg, both(be16(i + 7), be16(i + 5)));
            }
            if len < 2 {
                break;
            }
            i += 2 + len;
        }
        return (Kind::Jpeg, None);
    }
    if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        let size = match b.get(12..16) {
            Some(b"VP8 ") => both(le16(26).map(|w| w & 0x3fff), le16(28).map(|h| h & 0x3fff)),
            Some(b"VP8L") => le32(21).map(|v| ((v & 0x3fff) + 1, ((v >> 14) & 0x3fff) + 1)),
            Some(b"VP8X") => {
                let u24 = |i: usize| {
                    b.get(i..i + 3)
                        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], 0]) + 1)
                };
                both(u24(24), u24(27))
            }
            _ => None,
        };
        return (Kind::Webp, size);
    }
    if b.starts_with(b"BM") {
        let h = le32(22).map(|h| (h as i32).unsigned_abs());
        return (
            Kind::Bmp,
            both(le32(18).map(|w| (w as i32).unsigned_abs()), h),
        );
    }
    if b.starts_with(b"wOFF")
        || b.starts_with(b"wOF2")
        || b.starts_with(b"OTTO")
        || b.starts_with(b"true")
        || b.starts_with(b"ttcf")
        || b.starts_with(&[0, 1, 0, 0])
    {
        return (Kind::Font, None);
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(4096)]).to_ascii_lowercase();
    if let Some(at) = head.find("<svg") {
        let tag_end = head[at..].find('>').map_or(head.len(), |n| at + n);
        let tag = &head[at..tag_end];
        let px = |name: &str| -> Option<u32> {
            let i = tag.find(&format!(" {name}="))? + name.len() + 2;
            let v = tag[i..].trim_start_matches(['"', '\'']);
            let n: String = v
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            n.parse::<f64>()
                .ok()
                .map(|f| f.min(f64::from(u32::MAX)) as u32)
        };
        return (Kind::Svg, both(px("width"), px("height")));
    }
    (Kind::Other, None)
}

/// May the painter decode this picture? A format it draws whose header
/// declares at most [`MAX_PIXELS`]; an SVG that parses, loads no picture of
/// its own ([`svg_draws_alone`]: its pictures would be decoded with no
/// check) and declares no more; never a format we cannot size first.
pub fn shown_safely(b: &[u8]) -> bool {
    match sniff(b) {
        (Kind::Other | Kind::Font, _) => false,
        (Kind::Svg, size) => {
            size.is_none_or(|(w, h)| u64::from(w) * u64::from(h) <= MAX_PIXELS)
                && svg_draws_alone(b)
        }
        (_, Some((w, h))) => w > 0 && h > 0 && u64::from(w) * u64::from(h) <= MAX_PIXELS,
        (_, None) => false,
    }
}

/// The most XML nodes an SVG may have to be checked (and so drawn).
pub const SVG_NODES: u32 = 200_000;

/// Does this SVG draw without loading a picture of its own? It is parsed
/// as the painter parses it (roxmltree, UTF-8, a DTD's entities expanded —
/// roxmltree refuses entity loops and billion laughs), and refused when it
/// does not parse, or when any element is an `image` or `feImage` — by its
/// local name, whatever prefix or namespace it was written with
/// (`<svg:image>` is the painter's `<image>`) — or any `href` (plain,
/// `xlink:` or another prefix) names a `data:` URL. A string search cannot
/// do this: a prefix, an entity or a default namespace hides the element's
/// name from it.
pub fn svg_draws_alone(b: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(b) else {
        return false;
    };
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: SVG_NODES,
        ..Default::default()
    };
    let Ok(doc) = roxmltree::Document::parse_with_options(text, options) else {
        return false;
    };
    let loads = |n: &roxmltree::Node| {
        let name = n.tag_name().name();
        name.eq_ignore_ascii_case("image")
            || name.eq_ignore_ascii_case("feimage")
            || n.attributes().any(|a| {
                a.name().eq_ignore_ascii_case("href")
                    && a.value()
                        .trim_start()
                        .get(..5)
                        .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
            })
    };
    !doc.descendants().any(|n| n.is_element() && loads(&n))
}

/// The pixels a picture decodes to, as its header says (0 when unknown or
/// vector).
pub fn pixels(b: &[u8]) -> u64 {
    match sniff(b) {
        (Kind::Svg | Kind::Font | Kind::Other, _) => 0,
        (_, Some((w, h))) => u64::from(w) * u64::from(h),
        (_, None) => 0,
    }
}

fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(EACH)
        // a generic agent: the picture's server learns that a mail program
        // looked, not which one
        .user_agent("Mozilla/5.0")
        .redirect(reqwest::redirect::Policy::limited(5))
        .referer(false)
        .build()
        .ok()
}

async fn one(http: &reqwest::Client, url: String) -> Option<(String, Arc<Vec<u8>>)> {
    let res = http
        .get(&url)
        .header("Accept", "image/*")
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let image = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.trim_start().to_ascii_lowercase().starts_with("image/"));
    if !image || res.content_length().is_some_and(|n| n as usize > MAX_BYTES) {
        return None;
    }
    let mut res = res;
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.ok()? {
        if body.len() + chunk.len() > MAX_BYTES {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    if !shown_safely(&body) {
        // a format the painter does not take, or a decompression bomb
        return None;
    }
    Some((url, Arc::new(body)))
}

/// Fetch these pictures (the allowed ones a body asked for).
pub async fn fetch(urls: Vec<String>) -> Pictures {
    let mut seen = std::collections::HashSet::new();
    let urls: Vec<String> = urls
        .into_iter()
        .filter(|u| fetchable(u) && seen.insert(u.clone()))
        .take(MAX_PICTURES)
        .collect();
    let Some(http) = client() else {
        return Pictures::default();
    };
    if urls.is_empty() {
        return Pictures::default();
    }
    let got = futures_util::stream::iter(urls.into_iter().map(|u| one(&http, u)))
        .buffer_unordered(PARALLEL)
        .filter_map(|x| async move { x })
        .collect::<Vec<_>>();
    let got = tokio::time::timeout(ALL, got).await.unwrap_or_default();
    Pictures(got.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0]);
        b
    }

    #[test]
    fn a_picture_is_sized_by_its_header_and_bombs_are_refused() {
        assert_eq!(sniff(&png(560, 168)), (Kind::Png, Some((560, 168))));
        assert!(shown_safely(&png(4096, 4096)));
        assert!(!shown_safely(&png(11_000, 11_000)), "a decompression bomb");
        assert!(!shown_safely(&png(0, 10)));
        let gif = b"GIF89a\x40\x01\xf0\x00rest";
        assert_eq!(sniff(gif), (Kind::Gif, Some((320, 240))));
        // a JPEG: SOI, an APP0 segment, then SOF0 (height 600, width 800)
        let jpeg = [
            0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x00, 0x00, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x02,
            0x58, 0x03, 0x20, 0x03,
        ];
        assert_eq!(sniff(&jpeg), (Kind::Jpeg, Some((800, 600))));
        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\0\0\0\0\0\0\0\0".to_vec();
        webp.extend_from_slice(&[0xff, 0xff, 0x00, 0xff, 0xff, 0x00]);
        assert_eq!(sniff(&webp), (Kind::Webp, Some((65_536, 65_536))));
        assert!(!shown_safely(&webp));
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="60000" height="60000"/>"#;
        assert!(!shown_safely(svg));
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><image href="data:image/png;base64,AA"/></svg>"#;
        assert!(!shown_safely(svg), "an SVG's own pictures are not checked");
        assert!(shown_safely(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"/>"#
        ));
        assert_eq!(sniff(b"wOF2...."), (Kind::Font, None));
        assert!(
            !shown_safely(b"\0\0\0\x1cftypavif"),
            "a format we cannot size first"
        );
    }

    /// The re-review's SVGs: each spelling of a picture inside an SVG that a
    /// string search missed (`<svg:image>`) or could miss, all refused; an
    /// SVG that draws only shapes passes.
    #[test]
    fn an_svg_that_loads_a_picture_is_refused_however_it_is_spelled() {
        let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAH0AAAB9AAgGAAAA";
        let x = r#"xmlns:xlink="http://www.w3.org/1999/xlink""#;
        let refused = [
            // the review's: the SVG namespace behind a prefix
            format!(
                r#"<svg:svg xmlns:svg="http://www.w3.org/2000/svg" {x} width="100" height="100"><svg:image width="100" height="100" xlink:href="{png}"/></svg:svg>"#
            ),
            // the plain spelling, href and xlink:href, and another prefix
            // bound to xlink
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" {x}><image xlink:href="{png}"/></svg>"#
            ),
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:l="http://www.w3.org/1999/xlink"><image l:href="{png}"/></svg>"#
            ),
            // a default namespace declared on the picture itself
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg"><g><image xmlns="http://www.w3.org/2000/svg" href="{png}"/></g></svg>"#
            ),
            // a filter's picture, in a pattern, upper case
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg"><filter id="f"><feImage href="{png}"/></filter></svg>"#
            ),
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg"><pattern id="p"><IMAGE href="{png}"/></pattern></svg>"#
            ),
            // the picture written by an entity the DTD declares
            format!(
                r#"<!DOCTYPE svg [<!ENTITY p "<image href='{png}'/>">]><svg xmlns="http://www.w3.org/2000/svg">&p;</svg>"#
            ),
            // a data: URL on any element (a <use> pointing out of the file)
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg"><use href=" DATA:{png}"/></svg>"#),
            // what does not parse is not drawn
            r#"<svg xmlns="http://www.w3.org/2000/svg"><g></svg>"#.to_string(),
            // entities that expand without end
            r#"<!DOCTYPE svg [<!ENTITY a "&b;"><!ENTITY b "&a;">]><svg xmlns="http://www.w3.org/2000/svg">&a;</svg>"#.to_string(),
        ];
        for svg in &refused {
            assert_eq!(sniff(svg.as_bytes()).0, Kind::Svg, "{svg}");
            assert!(!shown_safely(svg.as_bytes()), "drawn: {svg}");
        }
        // not UTF-8 (the painter takes UTF-8 only)
        assert!(!shown_safely(
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"><desc>\xff</desc></svg>"
        ));
        // shapes, a local <use>, a gradient, text: drawn
        for svg in [
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="40"><defs><linearGradient id="g"><stop offset="0"/></linearGradient><rect id="r" width="4" height="4"/></defs><use xlink:href="#r"/><rect width="40" height="40" fill="url(#g)"/><text>image</text></svg>"##,
            r#"<?xml version="1.0"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd"><svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><circle r="4"/></svg>"#,
        ] {
            assert!(shown_safely(svg.as_bytes()), "refused: {svg}");
        }
    }

    /// The fetcher holds a picture it fetched to the same check: an SVG
    /// with a picture in it is never handed on (a listener on 127.0.0.1).
    #[tokio::test]
    async fn a_fetched_svg_with_a_picture_of_its_own_is_dropped() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let bomb = r#"<svg:svg xmlns:svg="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="100" height="100"><svg:image xlink:href="data:image/png;base64,AAAA"/></svg:svg>"#;
        let fine = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut req = vec![0u8; 4096];
                let n = s.read(&mut req).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&req[..n]).to_string();
                let body = if req.starts_with("GET /bomb.svg") {
                    bomb
                } else {
                    fine
                };
                let res = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(res.as_bytes()).await;
            }
        });
        let at = |p: &str| format!("http://127.0.0.1:{port}/{p}");
        let got = fetch(vec![at("bomb.svg"), at("fine.svg")]).await;
        assert!(got.get(&at("bomb.svg")).is_none(), "the SVG bomb was kept");
        assert!(got.get(&at("fine.svg")).is_some(), "a plain SVG is kept");
    }

    #[test]
    fn only_web_pictures_without_credentials() {
        assert!(fetchable(
            "https://img.woolweekly.example/issue-42/banner.png"
        ));
        assert!(fetchable("http://x.example/a.gif?u=1"));
        assert!(!fetchable("file:///etc/passwd"));
        assert!(!fetchable("data:image/png;base64,AAAA"));
        assert!(!fetchable("https://user:pw@x.example/a.png"));
        assert!(!fetchable("https://x.example/a b.png"));
    }

    #[test]
    fn debug_counts_only() {
        let mut p = Pictures::default();
        p.0.insert(
            "https://track.example/open.gif?u=ana".into(),
            Arc::new(vec![1]),
        );
        assert_eq!(format!("{p:?}"), "Pictures(1)");
    }
}
