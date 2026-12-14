//! The only way out of a mail body (docs/MAIL-LIBEWE.md: one network gate).
//! Blitz has no network of its own: every request the document makes — a
//! picture, a stylesheet, an `@import`, a font, anything — comes here, and
//! what the gate does not answer does not exist.
//!
//! - `data:` is answered (inline pictures, `data:` fonts — 0.1.0's
//!   `img-src data:` / `font-src data:`) when it is a font, or a picture of
//!   a format the painter draws whose header says at most
//!   [`mail_core::pictures::MAX_PIXELS`], within the document's
//!   [`DOC_PIXELS`] (a 470 KB PNG can decode to half a gigabyte);
//! - a web picture is answered only from what the fetcher brought
//!   ([`Pictures`], filled only once the person allowed pictures); any other
//!   picture gets a transparent pixel and is written down as *wanted* (the
//!   next fetch, if pictures are allowed);
//! - stylesheets (`Accept: text/css`), `@import` and web fonts are refused,
//!   and so is every other scheme (`file:`, `cid:` left over, `about:`…).
//!
//! The gate never fetches: it cannot reach the network even by mistake.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use mail_core::pictures::Pictures;

/// A transparent 1×1 PNG: a picture that is not shown keeps the box its
/// width and height give it, and draws nothing.
pub const BLANK_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

/// What the gate did, for the app (and the tests).
#[derive(Clone, Default, PartialEq)]
pub struct Log {
    /// Web pictures answered from the fetched set.
    pub answered: Vec<String>,
    /// Web pictures asked for and not fetched (yet): blank.
    pub wanted: Vec<String>,
    /// Refused: stylesheets, fonts, other schemes.
    pub refused: Vec<String>,
}

impl std::fmt::Debug for Log {
    // the URLs can say who the mail was for: counts only
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Log {{ answered: {}, wanted: {}, refused: {} }}",
            self.answered.len(),
            self.wanted.len(),
            self.refused.len()
        )
    }
}

/// The pixels all the pictures of one document may decode to together (two
/// of the largest picture allowed): beyond it a picture stays blank.
pub const DOC_PIXELS: u64 = 2 * mail_core::pictures::MAX_PIXELS;

/// The gate of one paint.
pub struct Gate {
    pictures: Pictures,
    fonts: HashSet<String>,
    log: Mutex<Log>,
    /// Pixels decoded so far.
    spent: AtomicU64,
}

impl Gate {
    pub fn new(pictures: Pictures, fonts: HashSet<String>) -> Gate {
        Gate {
            pictures,
            // compared as Blitz asks (a parsed URL: `HTTP://` is `http://`)
            fonts: fonts
                .into_iter()
                .map(|f| url::Url::parse(&f).map_or(f, |u| u.to_string()))
                .collect(),
            log: Mutex::new(Log::default()),
            spent: AtomicU64::new(0),
        }
    }

    /// The pixels the pictures answered so far decode to.
    pub fn pixels(&self) -> u64 {
        self.spent.load(Ordering::Relaxed)
    }

    /// May these bytes go to the painter: a font, or a picture it can size
    /// first that fits within the picture's and the document's limits.
    fn affordable(&self, bytes: &[u8]) -> bool {
        use mail_core::pictures::{Kind, pixels, shown_safely, sniff};
        if sniff(bytes).0 == Kind::Font {
            return true;
        }
        if !shown_safely(bytes) {
            return false;
        }
        let px = pixels(bytes);
        let before = self.spent.fetch_add(px, Ordering::Relaxed);
        if before + px > DOC_PIXELS {
            self.spent.fetch_sub(px, Ordering::Relaxed);
            return false;
        }
        true
    }

    pub fn log(&self) -> Log {
        self.log.lock().map(|l| l.clone()).unwrap_or_default()
    }

    fn note(&self, f: impl FnOnce(&mut Log)) {
        if let Ok(mut l) = self.log.lock() {
            f(&mut l);
        }
    }

    /// What the gate answers for `url` (`accept`: the request's Accept
    /// header) — `Some(bytes)`, or `None` for a refusal.
    pub fn answer(&self, url: &url::Url, accept: Option<&str>) -> Option<Bytes> {
        let s = url.as_str();
        match url.scheme() {
            "data" => {
                let decoded = data_url::DataUrl::process(s)
                    .ok()
                    .and_then(|d| d.decode_to_vec().ok());
                match decoded {
                    Some((body, _)) if self.affordable(&body) => Some(Bytes::from(body)),
                    Some(_) => {
                        // too big, or a format we cannot size first: its box
                        // stays, blank
                        self.note(|l| l.refused.push("data:…".into()));
                        Some(Bytes::from_static(BLANK_PNG))
                    }
                    None => {
                        self.note(|l| l.refused.push("data:…".into()));
                        None
                    }
                }
            }
            "http" | "https" => {
                let css = accept
                    .is_some_and(|a| a.trim_start().to_ascii_lowercase().starts_with("text/css"));
                if css || self.fonts.contains(s) {
                    self.note(|l| l.refused.push(s.to_string()));
                    return None;
                }
                match self.pictures.get(s) {
                    Some(b) if self.affordable(b) => {
                        self.note(|l| l.answered.push(s.to_string()));
                        Some(Bytes::from(b.as_ref().clone()))
                    }
                    Some(_) => {
                        self.note(|l| l.refused.push(s.to_string()));
                        Some(Bytes::from_static(BLANK_PNG))
                    }
                    None => {
                        self.note(|l| {
                            if !l.wanted.iter().any(|w| w == s) {
                                l.wanted.push(s.to_string());
                            }
                        });
                        Some(Bytes::from_static(BLANK_PNG))
                    }
                }
            }
            _ => {
                self.note(|l| l.refused.push(url.scheme().to_string() + ":…"));
                None
            }
        }
    }
}

impl NetProvider for Gate {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let accept = request.headers.get("accept").and_then(|v| v.to_str().ok());
        let url = request.url.to_string();
        match self.answer(&request.url, accept) {
            Some(bytes) => handler.bytes(url, bytes),
            None => handler.error(url, "refused".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn u(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }

    /// A PNG header declaring `w`×`h` (all the gate reads).
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = BLANK_PNG[..16].to_vec();
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&BLANK_PNG[24..]);
        b
    }

    fn data(bytes: &[u8]) -> url::Url {
        let b64: String = bytes.iter().map(|b| format!("%{b:02X}")).collect();
        u(&format!("data:image/png,{b64}"))
    }

    #[test]
    fn the_gate_refuses_everything_but_data_and_allowed_pictures() {
        let mut got = Pictures::default();
        got.0.insert(
            "https://img.example/banner.png".into(),
            Arc::new(BLANK_PNG.to_vec()),
        );
        let fonts: HashSet<String> = ["HTTPS://Fonts.Example/lato.woff2".to_string()].into();
        let g = Gate::new(got, fonts);

        // an allowed, fetched picture: its bytes
        assert_eq!(
            g.answer(&u("https://img.example/banner.png"), None)
                .unwrap()
                .as_ref(),
            BLANK_PNG
        );
        // a picture not fetched (pictures off, or the tracker): a blank, never the web
        assert_eq!(
            g.answer(&u("https://track.shop.example/open.gif?u=1"), None)
                .unwrap()
                .as_ref(),
            BLANK_PNG
        );
        // stylesheets, @import and web fonts (compared as parsed URLs): refused
        assert!(
            g.answer(
                &u("https://fonts.googleapis.com/css2?family=Lato"),
                Some("text/css,*/*;q=0.1")
            )
            .is_none()
        );
        assert!(
            g.answer(&u("https://fonts.example/lato.woff2"), None)
                .is_none()
        );
        // every other scheme: refused
        for s in [
            "file:///etc/passwd",
            "cid:logo@x",
            "about:blank",
            "ftp://x.example/a.png",
            "javascript:alert(1)",
        ] {
            assert!(g.answer(&u(s), None).is_none(), "{s} was answered");
        }
        // a data: picture is answered; data: that is not a picture or a font
        // is a blank
        assert_eq!(
            g.answer(&data(BLANK_PNG), None).unwrap().as_ref(),
            BLANK_PNG
        );
        assert_eq!(
            g.answer(&u("data:text/plain,hi"), None).unwrap().as_ref(),
            BLANK_PNG
        );

        let log = g.log();
        assert_eq!(log.answered, vec!["https://img.example/banner.png"]);
        assert_eq!(log.wanted, vec!["https://track.shop.example/open.gif?u=1"]);
        assert_eq!(log.refused.len(), 8);
        assert!(
            !format!("{log:?}").contains("track"),
            "the log's Debug shows no URL"
        );
    }

    #[test]
    fn a_picture_that_would_decode_too_big_stays_blank() {
        let g = Gate::new(Pictures::default(), HashSet::new());
        // a 470 KB PNG can declare 11 000 × 11 000
        let bomb = png(11_000, 11_000);
        assert_eq!(g.answer(&data(&bomb), None).unwrap().as_ref(), BLANK_PNG);
        // two of the largest allowed fit one document; the third does not
        let big = png(4096, 4096);
        assert_eq!(g.answer(&data(&big), None).unwrap().as_ref(), &big[..]);
        assert_eq!(g.answer(&data(&big), None).unwrap().as_ref(), &big[..]);
        assert_eq!(g.answer(&data(&big), None).unwrap().as_ref(), BLANK_PNG);
        assert_eq!(g.pixels(), DOC_PIXELS);
        // a fetched picture is held to the same rules
        let mut got = Pictures::default();
        got.0
            .insert("https://img.example/bomb.png".into(), Arc::new(bomb));
        let g = Gate::new(got, HashSet::new());
        assert_eq!(
            g.answer(&u("https://img.example/bomb.png"), None)
                .unwrap()
                .as_ref(),
            BLANK_PNG
        );
    }
}
