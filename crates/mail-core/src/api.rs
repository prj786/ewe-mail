//! Every command of docs/PLAN.md §3.2 as one call — `invoke(cmd, args)` — and
//! as typed async methods over it ([`Api`]), the way the page's `api.js` was
//! a typed layer over Tauri's `invoke`.
//!
//! Who answers is a [`Backend`]: the engine ([`crate::sync::Mail`], the real
//! mail), the libewe app's demo (the dev mock's made-up mail, for `--shot=`
//! scenes and UI work) or a test's recording fake (what each control asked
//! for, in order). The app never calls the engine any other way, so a test
//! of the window is a test of exactly what it would ask the real back end.
//!
//! Errors are one sentence a person can read (§3.2) — never a password, a
//! token or a stack trace.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::broadcast;

use crate::pictures::{self, Pictures};
use crate::sync::{Event, Mail};
use crate::types::{Account, Folder, Message, Person, Row};

/// What a command answers, later.
pub type Answer = Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'static>>;

/// Something that answers the commands.
pub trait Backend: Send + Sync + 'static {
    /// One command of §3.2 (`"conversations"`, `{"account": …}`), plus the
    /// app's own `attachment_write` (Save: the bytes go to a path the
    /// person chose in ewe's file picker, never through a message).
    fn invoke(&self, cmd: &str, args: Value) -> Answer;

    /// The engine's events (§3.3): the account list, folders or a folder
    /// changed, new mail. `None` when this back end never tells.
    fn events(&self) -> Option<broadcast::Receiver<Event>> {
        None
    }

    /// The pictures an HTML body asked for, once the person allowed them —
    /// the only way a body reaches the web ([`crate::pictures`]). A back end
    /// without a network answers none.
    fn pictures(&self, urls: Vec<String>) -> PicturesAnswer {
        let _ = urls;
        Box::pin(async { Pictures::default() })
    }
}

/// What [`Backend::pictures`] answers, later.
pub type PicturesAnswer = Pin<Box<dyn Future<Output = Pictures> + Send + 'static>>;

/// The typed commands over one [`Backend`]. Cheap to clone (one `Arc`).
#[derive(Clone)]
pub struct Api(Arc<dyn Backend>);

impl std::fmt::Debug for Api {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Api")
    }
}

/// `accounts` / `refresh_accounts`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Accounts {
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub google: Google,
    /// ewe Sync is installed (its buttons work).
    #[serde(default = "yes")]
    pub sync_app: bool,
}

fn yes() -> bool {
    true
}

impl std::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Accounts")
            .field("accounts", &self.accounts.len())
            .field("google", &self.google)
            .field("sync_app", &self.sync_app)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Google {
    #[serde(default)]
    pub client: bool,
    #[serde(default)]
    pub signed_in: bool,
    /// "none" | "read" | "full"
    #[serde(default)]
    pub mail: String,
}

/// `conversations`: one page of rows, newest first.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Page {
    #[serde(default)]
    pub rows: Vec<Row>,
    /// The next page's cursor (`None`: this was the last).
    #[serde(default)]
    pub cursor: Option<String>,
    /// "live" | "cache"
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub offline: bool,
}

impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Page")
            .field("rows", &self.rows.len())
            .field("more", &self.cursor.is_some())
            .field("source", &self.source)
            .field("offline", &self.offline)
            .finish()
    }
}

/// `move_to`'s answer: where the messages are now, for a move back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undo {
    pub folder: String,
    pub ids: Vec<String>,
}

/// `settings`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// "ask" | "always"
    pub remote_images: String,
    /// "open" | "manual"
    pub mark_read: String,
    /// address → signature text
    #[serde(default)]
    pub signatures: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            remote_images: "ask".into(),
            mark_read: "open".into(),
            signatures: BTreeMap::new(),
        }
    }
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("remote_images", &self.remote_images)
            .field("mark_read", &self.mark_read)
            .field("signatures", &self.signatures.len())
            .finish()
    }
}

fn read<T: for<'de> Deserialize<'de>>(v: Value, what: &str) -> Result<T, String> {
    serde_json::from_value(v)
        .map_err(|_| format!("The mail engine answered {what} in a shape this window can't read."))
}

impl Api {
    pub fn new(backend: impl Backend) -> Api {
        Api(Arc::new(backend))
    }

    pub fn from_arc(backend: Arc<dyn Backend>) -> Api {
        Api(backend)
    }

    /// One command, as it is.
    pub async fn invoke(&self, cmd: &str, args: Value) -> Result<Value, String> {
        self.0.invoke(cmd, args).await
    }

    pub fn events(&self) -> Option<broadcast::Receiver<Event>> {
        self.0.events()
    }

    /// Allowed pictures, fetched ([`Backend::pictures`]).
    pub async fn pictures(&self, urls: Vec<String>) -> Pictures {
        self.0.pictures(urls).await
    }

    pub async fn accounts(&self) -> Result<Accounts, String> {
        read(self.invoke("accounts", json!({})).await?, "the accounts")
    }

    pub async fn refresh_accounts(&self) -> Result<Accounts, String> {
        read(
            self.invoke("refresh_accounts", json!({})).await?,
            "the accounts",
        )
    }

    pub async fn folders(&self, account: &str) -> Result<Vec<Folder>, String> {
        read(
            self.invoke("folders", json!({ "account": account }))
                .await?,
            "the folders",
        )
    }

    /// `account` `None` = every account (`folder` is a role then).
    pub async fn conversations(
        &self,
        account: Option<&str>,
        folder: &str,
        query: &str,
        cursor: Option<&str>,
    ) -> Result<Page, String> {
        let args =
            json!({ "account": account, "folder": folder, "query": query, "cursor": cursor });
        read(self.invoke("conversations", args).await?, "the list")
    }

    /// The thread's messages, oldest first.
    pub async fn thread(
        &self,
        account: &str,
        folder: &str,
        thread: &str,
    ) -> Result<Vec<Message>, String> {
        #[derive(Deserialize)]
        struct T {
            #[serde(default)]
            messages: Vec<Message>,
        }
        let args = json!({ "account": account, "folder": folder, "thread": thread });
        let t: T = read(self.invoke("thread", args).await?, "the conversation")?;
        Ok(t.messages)
    }

    pub async fn message(&self, account: &str, folder: &str, id: &str) -> Result<Message, String> {
        let args = json!({ "account": account, "folder": folder, "id": id });
        read(self.invoke("message", args).await?, "the message")
    }

    /// `what`: "read" | "unread" | "star" | "unstar".
    pub async fn mark(
        &self,
        account: &str,
        folder: &str,
        ids: &[String],
        what: &str,
    ) -> Result<(), String> {
        let args = json!({ "account": account, "folder": folder, "ids": ids, "what": what });
        self.invoke("mark", args).await.map(|_| ())
    }

    /// `to`: "archive" | "trash" | "inbox" | "spam" | a folder id.
    pub async fn move_to(
        &self,
        account: &str,
        folder: &str,
        ids: &[String],
        to: &str,
    ) -> Result<Option<Undo>, String> {
        let args = json!({ "account": account, "folder": folder, "ids": ids, "to": to });
        let v = self.invoke("move_to", args).await?;
        Ok(serde_json::from_value(v.get("undo").cloned().unwrap_or(Value::Null)).unwrap_or(None))
    }

    /// Written under the cache, opened with the default app; refused for
    /// files that could run (§4.6).
    pub async fn attachment_open(
        &self,
        account: &str,
        folder: &str,
        id: &str,
        index: usize,
    ) -> Result<(), String> {
        let args = json!({ "account": account, "folder": folder, "id": id, "index": index });
        self.invoke("attachment_open", args).await.map(|_| ())
    }

    /// Save: the attachment's bytes written to `path` (the person chose it).
    pub async fn attachment_write(
        &self,
        account: &str,
        folder: &str,
        id: &str,
        index: usize,
        path: &Path,
    ) -> Result<(), String> {
        let args =
            json!({ "account": account, "folder": folder, "id": id, "index": index, "path": path });
        self.invoke("attachment_write", args).await.map(|_| ())
    }

    pub async fn suggest(&self, prefix: &str) -> Result<Vec<Person>, String> {
        read(
            self.invoke("suggest", json!({ "prefix": prefix })).await?,
            "the suggestions",
        )
    }

    pub async fn trust_sender(&self, email: &str) -> Result<(), String> {
        self.invoke("trust_sender", json!({ "email": email }))
            .await
            .map(|_| ())
    }

    pub async fn settings(&self) -> Result<Settings, String> {
        read(self.invoke("settings", json!({})).await?, "the settings")
    }

    pub async fn set_setting(&self, key: &str, value: Value) -> Result<(), String> {
        self.invoke("set_setting", json!({ "key": key, "value": value }))
            .await
            .map(|_| ())
    }

    /// `pane`: "mail" | "google".
    pub async fn open_sync(&self, pane: &str) -> Result<(), String> {
        self.invoke("open_sync", json!({ "pane": pane }))
            .await
            .map(|_| ())
    }
}

// ── the engine as a back end ────────────────────────────────────────────

fn s(args: &Value, k: &str) -> String {
    args.get(k)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn opt(args: &Value, k: &str) -> Option<String> {
    args.get(k).and_then(Value::as_str).map(str::to_string)
}

fn list(args: &Value, k: &str) -> Vec<String> {
    args.get(k)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn index(args: &Value) -> Result<usize, String> {
    args.get("index")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .ok_or_else(|| "That message has no such attachment.".to_string())
}

impl Mail {
    /// One command of §3.2 (what src-tauri's `commands.rs` does, by name).
    pub async fn dispatch(&self, cmd: &str, args: Value) -> Result<Value, String> {
        match cmd {
            "accounts" => Ok(self.accounts().await),
            "refresh_accounts" => Ok(self.load_accounts().await),
            "folders" => {
                let f = self.folders(&s(&args, "account")).await?;
                Ok(serde_json::to_value(f).unwrap_or(Value::Null))
            }
            "conversations" => {
                let account = opt(&args, "account");
                let query = opt(&args, "query").unwrap_or_default();
                let cursor = opt(&args, "cursor");
                self.conversations(
                    account.as_deref(),
                    &s(&args, "folder"),
                    &query,
                    cursor.as_deref(),
                )
                .await
            }
            "thread" => {
                self.thread(
                    &s(&args, "account"),
                    &s(&args, "folder"),
                    &s(&args, "thread"),
                )
                .await
            }
            "message" => {
                self.message(&s(&args, "account"), &s(&args, "folder"), &s(&args, "id"))
                    .await
            }
            "mark" => {
                self.mark(
                    &s(&args, "account"),
                    &s(&args, "folder"),
                    &list(&args, "ids"),
                    &s(&args, "what"),
                )
                .await?;
                Ok(json!({ "ok": true }))
            }
            "move_to" => {
                self.move_to(
                    &s(&args, "account"),
                    &s(&args, "folder"),
                    &list(&args, "ids"),
                    &s(&args, "to"),
                )
                .await
            }
            "attachment_open" => {
                let i = index(&args)?;
                self.attachment_open(
                    &s(&args, "account"),
                    &s(&args, "folder"),
                    &s(&args, "id"),
                    i,
                )
                .await?;
                Ok(json!({ "ok": true }))
            }
            "attachment_write" => {
                let i = index(&args)?;
                let path = std::path::PathBuf::from(s(&args, "path"));
                if !path.is_absolute() {
                    return Err("The file could not be written: no place was chosen.".into());
                }
                let (_, _, bytes) = self
                    .attachment(
                        &s(&args, "account"),
                        &s(&args, "folder"),
                        &s(&args, "id"),
                        i,
                    )
                    .await?;
                std::fs::write(&path, &bytes)
                    .map_err(|e| format!("The file could not be written: {e}"))?;
                Ok(json!({ "ok": true, "path": path }))
            }
            "suggest" => {
                Ok(serde_json::to_value(self.suggest(&s(&args, "prefix"))).unwrap_or(Value::Null))
            }
            // writing (phase 2, compose): the Tauri build's `send`; the files
            // ewe's picker gave (`attach_pick` there: the picker ran in Rust,
            // here the window runs it and hands the paths over); the files
            // the window system dropped on the window (the libewe app's
            // transfer worker saw the drop: they are recorded, then offered)
            "send" => {
                let draft: crate::types::Draft =
                    serde_json::from_value(args.get("draft").cloned().unwrap_or(Value::Null))
                        .map_err(|_| "The message could not be read.".to_string())?;
                self.send(&draft).await?;
                Ok(json!({ "ok": true }))
            }
            "attach_offer" | "attach_dropped" => {
                let paths: Vec<std::path::PathBuf> = list(&args, "paths")
                    .into_iter()
                    .map(std::path::PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .collect();
                if cmd == "attach_offer" {
                    return Ok(Value::Array(self.offer(&paths)));
                }
                self.dropped(&paths);
                let names: Vec<String> = paths
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect();
                Ok(Value::Array(self.attach_dropped(&names)))
            }
            "trust_sender" => {
                self.trust_sender(&s(&args, "email"))?;
                Ok(json!({ "ok": true }))
            }
            "settings" => Ok(self.settings().await),
            "set_setting" => {
                let value = args.get("value").cloned().unwrap_or(Value::Null);
                self.set_setting(&s(&args, "key"), &value).await?;
                Ok(json!({ "ok": true }))
            }
            "open_link" => {
                self.open_link(&s(&args, "url"))?;
                Ok(json!({ "ok": true }))
            }
            "open_sync" => {
                self.open_sync(&s(&args, "pane"))?;
                Ok(json!({ "ok": true }))
            }
            _ => Err(format!("The mail engine has no command {cmd}.")),
        }
    }
}

impl Backend for Mail {
    fn invoke(&self, cmd: &str, args: Value) -> Answer {
        let mail = self.clone();
        let cmd = cmd.to_string();
        Box::pin(async move { mail.dispatch(&cmd, args).await })
    }

    fn events(&self) -> Option<broadcast::Receiver<Event>> {
        Some(self.subscribe())
    }

    fn pictures(&self, urls: Vec<String>) -> PicturesAnswer {
        Box::pin(pictures::fetch(urls))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;
    impl Backend for Echo {
        fn invoke(&self, cmd: &str, args: Value) -> Answer {
            let cmd = cmd.to_string();
            Box::pin(async move {
                match cmd.as_str() {
                    "accounts" => Ok(
                        json!({ "accounts": [], "google": { "client": false, "signed_in": false, "mail": "none" } }),
                    ),
                    "conversations" => Ok(
                        json!({ "rows": [], "cursor": null, "source": "cache", "offline": true, "echo": args }),
                    ),
                    "move_to" => {
                        Ok(json!({ "ok": true, "undo": { "folder": "Trash", "ids": ["7"] } }))
                    }
                    _ => Err("no".into()),
                }
            })
        }
    }

    #[tokio::test]
    async fn the_typed_calls_read_the_shapes_of_plan_3_2() {
        let api = Api::new(Echo);
        let a = api.accounts().await.unwrap();
        assert!(a.sync_app, "an answer without sync_app means it is there");
        assert!(a.accounts.is_empty());
        let p = api.conversations(None, "inbox", "", None).await.unwrap();
        assert!(p.offline && p.cursor.is_none());
        let u = api
            .move_to("imap:a@b.c", "INBOX", &["7".into()], "trash")
            .await
            .unwrap();
        assert_eq!(
            u,
            Some(Undo {
                folder: "Trash".into(),
                ids: vec!["7".into()]
            })
        );
        assert_eq!(api.settings().await.unwrap_err(), "no");
    }

    #[test]
    fn debug_never_shows_what_the_mail_says() {
        let p = Page {
            rows: vec![],
            cursor: Some("o:50".into()),
            source: "live".into(),
            offline: false,
        };
        assert!(!format!("{p:?}").contains("o:50"));
        let mut st = Settings::default();
        st.signatures
            .insert("me@example.org".into(), "Ana · private line".into());
        assert!(!format!("{st:?}").contains("private"));
    }
}
