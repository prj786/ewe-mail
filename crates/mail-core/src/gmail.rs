//! Gmail over REST (docs/PLAN.md §4.2): `https://gmail.googleapis.com/gmail/v1/
//! users/me/…` with the token `ewe-auth` hands out. The base URL comes from
//! `EWE_MAIL_GMAIL_API` in tests. The token is a parameter of every call and
//! never stored here; errors carry a sentence, never the token.

use std::time::Duration;

use base64::Engine;
use serde_json::{json, Value};

use crate::mime;
use crate::types::Person;

const DEFAULT_BASE: &str = "https://gmail.googleapis.com";
pub const CONCURRENCY: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// 401: the token is no good
    Auth,
    /// 403 insufficientPermissions: read-only scope
    Scope,
    NotFound,
    Network(String),
    Other(String),
}

impl Fail {
    pub fn sentence(&self, email: &str) -> String {
        match self {
            Fail::Auth => format!(
                "Google no longer accepts the sign-in for {email} — reconnect Google in ewe Sync."
            ),
            Fail::Scope => "Reconnect Google in ewe Sync to send and organise mail.".to_string(),
            Fail::NotFound => "Gmail no longer has that message.".to_string(),
            Fail::Network(_) => "Gmail could not be reached.".to_string(),
            Fail::Other(m) => format!("Gmail answered with an error: {m}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub id: String,
    pub name: String,
    pub system: bool,
    pub unread: i64,
    pub total: i64,
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct MsgMeta {
    pub id: String,
    pub labels: Vec<String>,
    pub snippet: String,
    pub date: i64,
    pub from: Person,
    pub to: Vec<Person>,
    pub subject: String,
}

impl std::fmt::Debug for MsgMeta {
    // what the mail says (people, subject, text) stays out of `{:?}`
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MsgMeta")
            .field("id", &self.id)
            .field("labels", &self.labels)
            .field("date", &self.date)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ThreadMeta {
    pub id: String,
    pub history_id: u64,
    pub messages: Vec<MsgMeta>,
}

/// What `history.list` said since a historyId.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct History {
    pub latest: u64,
    /// messages that landed in the inbox
    pub new_inbox: Vec<String>,
    /// anything at all happened
    pub any: bool,
}

pub struct Gmail {
    http: reqwest::Client,
    base: String,
}

impl Default for Gmail {
    fn default() -> Gmail {
        Gmail::new()
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn u64_of(v: &Value) -> u64 {
    match v {
        Value::String(t) => t.parse().unwrap_or(0),
        Value::Number(n) => n.as_u64().unwrap_or(0),
        _ => 0,
    }
}

impl Gmail {
    pub fn new() -> Gmail {
        let base = std::env::var("EWE_MAIL_GMAIL_API")
            .ok()
            .filter(|b| {
                b.starts_with("http://127.0.0.1")
                    || b.starts_with("http://localhost")
                    || b.starts_with("https://")
            })
            .unwrap_or_else(|| DEFAULT_BASE.to_string());
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_default();
        Gmail {
            http,
            base: format!("{}/gmail/v1/users/me", base.trim_end_matches('/')),
        }
    }

    async fn answer(res: Result<reqwest::Response, reqwest::Error>) -> Result<Value, Fail> {
        let res = res.map_err(|e| Fail::Network(e.to_string()))?;
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        if status.is_success() {
            if text.trim().is_empty() {
                return Ok(Value::Null);
            }
            return serde_json::from_str(&text).map_err(|_| Fail::Other("not JSON".into()));
        }
        let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let reason = body
            .pointer("/error/errors/0/reason")
            .and_then(Value::as_str)
            .unwrap_or("");
        let message = body
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        Err(match status.as_u16() {
            401 => Fail::Auth,
            403 if reason.contains("insufficient")
                || message.to_ascii_lowercase().contains("insufficient") =>
            {
                Fail::Scope
            }
            404 => Fail::NotFound,
            code => Fail::Other(if message.is_empty() {
                format!("HTTP {code}")
            } else {
                message
            }),
        })
    }

    async fn get(&self, token: &str, path: &str, query: &[(&str, &str)]) -> Result<Value, Fail> {
        let res = self
            .http
            .get(format!("{}/{path}", self.base))
            .bearer_auth(token)
            .query(query)
            .send()
            .await;
        Gmail::answer(res).await
    }

    async fn post(&self, token: &str, path: &str, body: Value) -> Result<Value, Fail> {
        let res = self
            .http
            .post(format!("{}/{path}", self.base))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await;
        Gmail::answer(res).await
    }

    /// `labels.list` then `labels.get` for the counts, 8 at a time.
    pub async fn labels(&self, token: &str) -> Result<Vec<Label>, Fail> {
        let list = self.get(token, "labels", &[]).await?;
        let ids: Vec<(String, String, bool)> = list
            .get("labels")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|l| (s(l, "id"), s(l, "name"), s(l, "type") == "system"))
                    .filter(|(id, _, _)| !id.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let mut out: Vec<Label> = Vec::new();
        for chunk in ids.chunks(CONCURRENCY) {
            let paths: Vec<String> = chunk
                .iter()
                .map(|(id, _, _)| format!("labels/{id}"))
                .collect();
            let gets = paths.iter().map(|p| self.get(token, p, &[]));
            let answers = futures_util::future::join_all(gets).await;
            for ((id, name, system), a) in chunk.iter().zip(answers) {
                let a = a?;
                out.push(Label {
                    id: id.clone(),
                    name: if s(&a, "name").is_empty() {
                        name.clone()
                    } else {
                        s(&a, "name")
                    },
                    system: *system,
                    unread: a.get("threadsUnread").and_then(Value::as_i64).unwrap_or(0),
                    total: a.get("threadsTotal").and_then(Value::as_i64).unwrap_or(-1),
                });
            }
        }
        Ok(out)
    }

    /// One label's counts (`labels.get`): what a refresh needs, instead of
    /// every label of the account.
    pub async fn label(&self, token: &str, id: &str) -> Result<Label, Fail> {
        let a = self.get(token, &format!("labels/{id}"), &[]).await?;
        Ok(Label {
            id: id.to_string(),
            name: s(&a, "name"),
            system: s(&a, "type") == "system",
            unread: a.get("threadsUnread").and_then(Value::as_i64).unwrap_or(0),
            total: a.get("threadsTotal").and_then(Value::as_i64).unwrap_or(-1),
        })
    }

    /// `threads.list` → (thread ids, next page token).
    pub async fn threads_list(
        &self,
        token: &str,
        label: Option<&str>,
        q: &str,
        page: Option<&str>,
    ) -> Result<(Vec<String>, Option<String>), Fail> {
        let (threads, next) = self.threads_page(token, label, q, page).await?;
        Ok((threads.into_iter().map(|(id, _)| id).collect(), next))
    }

    /// `threads.list` → ((thread id, its historyId), next page token): a
    /// thread whose historyId has not moved since its row was read is the
    /// same thread, so its `threads.get` can be skipped.
    pub async fn threads_page(
        &self,
        token: &str,
        label: Option<&str>,
        q: &str,
        page: Option<&str>,
    ) -> Result<(Vec<(String, u64)>, Option<String>), Fail> {
        let mut query: Vec<(&str, &str)> = vec![("maxResults", "50")];
        if let Some(l) = label {
            query.push(("labelIds", l));
        }
        if !q.is_empty() {
            query.push(("q", q));
        }
        if let Some(p) = page {
            query.push(("pageToken", p));
        }
        let v = self.get(token, "threads", &query).await?;
        let ids = v
            .get("threads")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|t| (s(t, "id"), s(t, "historyId").parse::<u64>().unwrap_or(0)))
                    .filter(|(i, _)| !i.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let next = v
            .get("nextPageToken")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .map(str::to_string);
        Ok((ids, next))
    }

    /// `threads.get format=metadata` with From, To, Subject, Date.
    pub async fn thread_meta(&self, token: &str, id: &str) -> Result<ThreadMeta, Fail> {
        let v = self
            .get(
                token,
                &format!("threads/{id}"),
                &[
                    ("format", "metadata"),
                    ("metadataHeaders", "From"),
                    ("metadataHeaders", "To"),
                    ("metadataHeaders", "Subject"),
                    ("metadataHeaders", "Date"),
                ],
            )
            .await?;
        Ok(thread_meta_of(&v))
    }

    /// `threads.get format=minimal` → the messages' ids and labels.
    pub async fn thread_messages(
        &self,
        token: &str,
        id: &str,
    ) -> Result<Vec<(String, Vec<String>)>, Fail> {
        let v = self
            .get(token, &format!("threads/{id}"), &[("format", "minimal")])
            .await?;
        Ok(v.get("messages")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|m| (s(m, "id"), labels_of(m)))
                    .filter(|(i, _)| !i.is_empty())
                    .collect()
            })
            .unwrap_or_default())
    }

    /// `messages.get format=raw` → (the RFC 5322 bytes, labels, threadId).
    pub async fn message_raw(
        &self,
        token: &str,
        id: &str,
    ) -> Result<(Vec<u8>, Vec<String>, String), Fail> {
        let v = self
            .get(token, &format!("messages/{id}"), &[("format", "raw")])
            .await?;
        let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(s(&v, "raw").trim_end_matches('='))
            .map_err(|_| Fail::Other("the raw message is not base64url".into()))?;
        Ok((raw, labels_of(&v), s(&v, "threadId")))
    }

    pub async fn batch_modify(
        &self,
        token: &str,
        ids: &[String],
        add: &[&str],
        remove: &[&str],
    ) -> Result<(), Fail> {
        if ids.is_empty() {
            return Ok(());
        }
        self.post(
            token,
            "messages/batchModify",
            json!({ "ids": ids, "addLabelIds": add, "removeLabelIds": remove }),
        )
        .await
        .map(|_| ())
    }

    pub async fn trash(&self, token: &str, id: &str) -> Result<(), Fail> {
        self.post(token, &format!("messages/{id}/trash"), json!({}))
            .await
            .map(|_| ())
    }

    pub async fn untrash(&self, token: &str, id: &str) -> Result<(), Fail> {
        self.post(token, &format!("messages/{id}/untrash"), json!({}))
            .await
            .map(|_| ())
    }

    /// `messages.send` with the raw bytes (and the thread for a reply) → the
    /// new message's id.
    pub async fn send(
        &self,
        token: &str,
        raw: &[u8],
        thread_id: Option<&str>,
    ) -> Result<String, Fail> {
        let mut body =
            json!({ "raw": base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw) });
        if let Some(t) = thread_id.filter(|t| !t.is_empty()) {
            body["threadId"] = Value::from(t);
        }
        let v = self.post(token, "messages/send", body).await?;
        Ok(s(&v, "id"))
    }

    /// `history.list` since `start`; `Ok(None)` when Gmail has forgotten
    /// that id (404 → the caller re-baselines).
    pub async fn history(&self, token: &str, start: u64) -> Result<Option<History>, Fail> {
        let start_s = start.to_string();
        let mut out = History::default();
        let mut page: Option<String> = None;
        for _ in 0..10 {
            let mut query: Vec<(&str, &str)> =
                vec![("startHistoryId", &start_s), ("maxResults", "100")];
            if let Some(p) = page.as_deref() {
                query.push(("pageToken", p));
            }
            let v = match self.get(token, "history", &query).await {
                Ok(v) => v,
                Err(Fail::NotFound) => return Ok(None),
                Err(e) => return Err(e),
            };
            out.latest = out
                .latest
                .max(u64_of(v.get("historyId").unwrap_or(&Value::Null)));
            if let Some(items) = v.get("history").and_then(Value::as_array) {
                for h in items {
                    out.any = true;
                    out.latest = out.latest.max(u64_of(h.get("id").unwrap_or(&Value::Null)));
                    if let Some(added) = h.get("messagesAdded").and_then(Value::as_array) {
                        for a in added {
                            let m = a.get("message").unwrap_or(&Value::Null);
                            let id = s(m, "id");
                            if !id.is_empty()
                                && labels_of(m).iter().any(|l| l == "INBOX")
                                && !out.new_inbox.contains(&id)
                            {
                                out.new_inbox.push(id);
                            }
                        }
                    }
                }
            }
            page = v
                .get("nextPageToken")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
                .map(str::to_string);
            if page.is_none() {
                break;
            }
        }
        Ok(Some(out))
    }
}

fn labels_of(m: &Value) -> Vec<String> {
    m.get("labelIds")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn header(m: &Value, name: &str) -> String {
    m.pointer("/payload/headers")
        .and_then(Value::as_array)
        .and_then(|hs| {
            hs.iter()
                .find(|h| s(h, "name").eq_ignore_ascii_case(name))
                .map(|h| s(h, "value"))
        })
        .unwrap_or_default()
}

/// A `threads.get format=metadata` answer.
pub fn thread_meta_of(v: &Value) -> ThreadMeta {
    let mut t = ThreadMeta {
        id: s(v, "id"),
        history_id: u64_of(v.get("historyId").unwrap_or(&Value::Null)),
        messages: vec![],
    };
    if let Some(msgs) = v.get("messages").and_then(Value::as_array) {
        for m in msgs {
            t.history_id = t
                .history_id
                .max(u64_of(m.get("historyId").unwrap_or(&Value::Null)));
            let mut date = u64_of(m.get("internalDate").unwrap_or(&Value::Null)) as i64;
            if date == 0 {
                date = mime::date_line(&header(m, "Date"));
            }
            t.messages.push(MsgMeta {
                id: s(m, "id"),
                labels: labels_of(m),
                snippet: s(m, "snippet"),
                date,
                from: mime::address_line(&header(m, "From"))
                    .into_iter()
                    .next()
                    .unwrap_or_default(),
                to: mime::address_line(&header(m, "To")),
                subject: header(m, "Subject"),
            });
        }
    }
    t.messages.sort_by_key(|m| m.date);
    t
}

/// A Gmail system label's role (§4.2); "" for the ones not shown.
pub fn role_of_label(id: &str) -> Option<&'static str> {
    Some(match id {
        "INBOX" => "inbox",
        "STARRED" => "starred",
        "SENT" => "sent",
        "DRAFT" => "drafts",
        "SPAM" => "spam",
        "TRASH" => "trash",
        "IMPORTANT" => "important",
        "UNREAD" | "CHAT" => return None,
        other if other.starts_with("CATEGORY_") => return None,
        _ => "",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_answer_becomes_metadata() {
        let v = json!({"id": "t1", "historyId": "40", "messages": [
            {"id": "m2", "threadId": "t1", "labelIds": ["INBOX"], "snippet": "later", "internalDate": "2000", "historyId": "42",
             "payload": {"headers": [{"name": "From", "value": "B <b@x.y>"}, {"name": "Subject", "value": "Re: Hi"}]}},
            {"id": "m1", "threadId": "t1", "labelIds": ["INBOX", "UNREAD"], "snippet": "first", "internalDate": "1000",
             "payload": {"headers": [{"name": "From", "value": "=?utf-8?q?Nino_Bera=C3=B0?= <a@x.y>"}, {"name": "To", "value": "me@x.y, c@x.y"}, {"name": "Subject", "value": "Hi"}]}}
        ]});
        let t = thread_meta_of(&v);
        assert_eq!(t.history_id, 42);
        assert_eq!(t.messages[0].id, "m1");
        assert_eq!(t.messages[0].from, Person::new("Nino Berað", "a@x.y"));
        assert_eq!(t.messages[0].to.len(), 2);
        assert_eq!(t.messages[1].from.email, "b@x.y");
        assert!(t.messages[0].labels.contains(&"UNREAD".to_string()));
    }

    #[test]
    fn label_roles() {
        assert_eq!(role_of_label("INBOX"), Some("inbox"));
        assert_eq!(role_of_label("Label_3"), Some(""));
        assert_eq!(role_of_label("CATEGORY_SOCIAL"), None);
        assert_eq!(role_of_label("UNREAD"), None);
    }
}
