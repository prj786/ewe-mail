//! The only way out of a mail body (docs/MAIL-LIBEWE.md: one network gate).
//! Blitz has no network of its own: every request the document makes — a
//! picture, a stylesheet, an `@import`, a font, anything — comes here, and
//! what the gate does not answer does not exist.
//!
//! - `data:` is answered (inline pictures, `data:` fonts — 0.1.0's
//!   `img-src data:` / `font-src data:`);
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

/// The gate of one paint.
pub struct Gate {
    pictures: Pictures,
    fonts: HashSet<String>,
    log: Mutex<Log>,
}

impl Gate {
    pub fn new(pictures: Pictures, fonts: HashSet<String>) -> Gate {
        Gate {
            pictures,
            fonts,
            log: Mutex::new(Log::default()),
        }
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
                if decoded.is_none() {
                    self.note(|l| l.refused.push("data:…".into()));
                }
                decoded.map(|(body, _)| Bytes::from(body))
            }
            "http" | "https" => {
                let css = accept
                    .is_some_and(|a| a.trim_start().to_ascii_lowercase().starts_with("text/css"));
                if css || self.fonts.contains(s) {
                    self.note(|l| l.refused.push(s.to_string()));
                    return None;
                }
                match self.pictures.get(s) {
                    Some(b) => {
                        self.note(|l| l.answered.push(s.to_string()));
                        Some(Bytes::from(b.as_ref().clone()))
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

    #[test]
    fn the_gate_refuses_everything_but_data_and_allowed_pictures() {
        let mut got = Pictures::default();
        got.0.insert(
            "https://img.example/banner.png".into(),
            Arc::new(vec![1, 2, 3]),
        );
        let fonts: HashSet<String> = ["https://fonts.example/lato.woff2".to_string()].into();
        let g = Gate::new(got, fonts);

        // an allowed, fetched picture: its bytes
        assert_eq!(
            g.answer(&u("https://img.example/banner.png"), None)
                .unwrap()
                .as_ref(),
            &[1, 2, 3]
        );
        // a picture not fetched (pictures off, or the tracker): a blank, never the web
        assert_eq!(
            g.answer(&u("https://track.shop.example/open.gif?u=1"), None)
                .unwrap()
                .as_ref(),
            BLANK_PNG
        );
        // stylesheets, @import and web fonts: refused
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
        // data: is answered
        assert_eq!(
            g.answer(&u("data:text/plain,hi"), None).unwrap().as_ref(),
            b"hi"
        );

        let log = g.log();
        assert_eq!(log.answered, vec!["https://img.example/banner.png"]);
        assert_eq!(log.wanted, vec!["https://track.shop.example/open.gif?u=1"]);
        assert_eq!(log.refused.len(), 7);
        assert!(
            !format!("{log:?}").contains("track"),
            "the log's Debug shows no URL"
        );
    }
}
