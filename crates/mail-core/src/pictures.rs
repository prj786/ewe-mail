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
