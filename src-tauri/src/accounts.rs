//! What the app reads about accounts (docs/PLAN.md §2): Gmail from
//! `ewe-auth status`, the IMAP/SMTP records from `ewe-mail accounts`, the
//! password from the keyring, the Google token from `ewe-auth token --json`.
//! Nothing here adds, changes or removes an account — ewe Sync owns that.
//!
//! Two generations of the tools are read: the shipped `ewe-mail` (one
//! account, no `accounts` verb: an unknown verb prints `status`) and the one
//! with records (§5.1, "CHANGED (core)"). Likewise `ewe-auth status` with
//! and without `mail`.

use std::time::Duration;

use serde_json::Value;

use crate::tools;

/// One IMAP/SMTP record as `ewe-mail accounts` prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapRecord {
    pub id: String,
    pub email: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub starttls: bool,
    pub user: String,
    pub smtp_host: String,
    pub smtp_port: u16,
    /// "tls" (implicit) | "starttls"
    pub smtp_security: String,
    pub smtp_user: String,
    pub keyring: bool,
}

impl ImapRecord {
    /// The address mail goes out as: the record's, else the user when it is
    /// one (an old record has `email: ""`).
    pub fn from_email(&self) -> String {
        if !self.email.is_empty() {
            self.email.clone()
        } else if self.user.contains('@') {
            self.user.to_lowercase()
        } else {
            format!("{}@{}", self.user, self.host).to_lowercase()
        }
    }
    pub fn can_send(&self) -> bool {
        !self.smtp_host.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Gmail {
        email: String,
        name: String,
        /// "none" | "read" | "full"
        mail: String,
    },
    Imap(ImapRecord),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GoogleInfo {
    pub client: bool,
    pub signed_in: bool,
    pub mail: String,
}

const TOOL_TIMEOUT: Duration = Duration::from_secs(20);

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}
fn b(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}
fn port(v: &Value, k: &str, dflt: u16) -> u16 {
    v.get(k)
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p > 0)
        .unwrap_or(dflt)
}

/// `ewe-auth status` → the Google account, if signed in with an address.
pub async fn google() -> (GoogleInfo, Option<Source>) {
    let v = match tools::run_tool("ewe-auth", &["status"], None, TOOL_TIMEOUT).await {
        Ok(v) => v,
        Err(_) => return (GoogleInfo::default(), None),
    };
    let signed_in = b(&v, "signed_in");
    let mail = match v.get("mail").and_then(Value::as_str) {
        Some(m) if ["none", "read", "full"].contains(&m) => m.to_string(),
        // an older ewe-auth says nothing about the scope: it works for reading
        _ if signed_in => "read".to_string(),
        _ => "none".to_string(),
    };
    let info = GoogleInfo {
        client: b(&v, "configured"),
        signed_in,
        mail: mail.clone(),
    };
    let profile = v.get("profile").cloned().unwrap_or(Value::Null);
    let email = s(&profile, "email").trim().to_lowercase();
    if !signed_in || email.is_empty() || !email.contains('@') {
        return (info, None);
    }
    (
        info,
        Some(Source::Gmail {
            email,
            name: s(&profile, "name"),
            mail,
        }),
    )
}

/// One record from the `accounts` list (§5.1 shape).
fn record(v: &Value) -> Option<ImapRecord> {
    let host = s(v, "host");
    let user = s(v, "user");
    if host.is_empty() || user.is_empty() {
        return None;
    }
    let email = s(v, "email").trim().to_lowercase();
    let id = {
        let given = s(v, "id");
        if !given.is_empty() {
            given
        } else if !email.is_empty() {
            format!("imap:{email}")
        } else {
            format!("imap:{}@{}", user, host).to_lowercase()
        }
    };
    let smtp_security = match s(v, "smtp_security").as_str() {
        "starttls" => "starttls".to_string(),
        _ => "tls".to_string(),
    };
    let smtp_user = {
        let u = s(v, "smtp_user");
        if u.is_empty() {
            user.clone()
        } else {
            u
        }
    };
    Some(ImapRecord {
        id,
        email,
        name: s(v, "name"),
        host,
        port: port(v, "port", 993),
        starttls: b(v, "starttls"),
        user,
        smtp_host: s(v, "smtp_host"),
        smtp_port: port(
            v,
            "smtp_port",
            if smtp_security == "starttls" {
                587
            } else {
                465
            },
        ),
        smtp_security,
        smtp_user,
        keyring: b(v, "keyring"),
    })
}

/// The accounts of an `ewe-mail accounts` answer — or of the old tool's
/// `status`, which an unknown verb falls through to.
pub fn imap_records_of(v: &Value) -> Vec<ImapRecord> {
    if let Some(list) = v.get("accounts").and_then(Value::as_array) {
        return list.iter().filter_map(record).collect();
    }
    if b(v, "configured") {
        // the old shape: one account, no SMTP
        let user = s(v, "user");
        let email = if user.contains('@') {
            user.to_lowercase()
        } else {
            String::new()
        };
        let mut one = serde_json::json!({
            "email": email,
            "host": s(v, "host"),
            "user": user,
            "port": v.get("port").cloned().unwrap_or(Value::from(993)),
            "starttls": b(v, "starttls"),
            "keyring": b(v, "keyring"),
        });
        // this old tool has no idea of an outgoing server: can_send stays off
        one["smtp_host"] = Value::from("");
        return record(&one).into_iter().collect();
    }
    vec![]
}

pub async fn imap() -> Vec<ImapRecord> {
    match tools::run_tool("ewe-mail", &["accounts"], None, TOOL_TIMEOUT).await {
        Ok(v) => imap_records_of(&v),
        Err(_) => vec![],
    }
}

/// Everything, in the order shown: Gmail first, then the records.
pub async fn read_all() -> (Vec<Source>, GoogleInfo) {
    let ((info, gmail), records) = tokio::join!(google(), imap());
    let mut out: Vec<Source> = Vec::new();
    out.extend(gmail);
    out.extend(records.into_iter().map(Source::Imap));
    (out, info)
}

/// The password for `host`/`user`: the fake keyring file in tests (only when
/// `EWE_MAIL_FAKE_KEYRING` is set), else `secret-tool lookup`. "" = none.
/// The result goes into memory and nowhere else.
pub async fn password(host: &str, user: &str) -> String {
    if let Some(path) = std::env::var_os("EWE_MAIL_FAKE_KEYRING") {
        let Ok(text) = std::fs::read_to_string(path) else {
            return String::new();
        };
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        return v
            .get(format!("{host}\n{user}"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
    }
    let out = tokio::time::timeout(
        Duration::from_secs(15),
        tokio::process::Command::new("secret-tool")
            .args(["lookup", "service", "ewe-mail", "host", host, "user", user])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .output(),
    )
    .await;
    match out {
        Ok(Ok(o)) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => String::new(),
    }
}

/// The SMTP password: its own entry when ewe Sync stored one, else IMAP's.
pub async fn smtp_password(rec: &ImapRecord) -> String {
    if rec.smtp_host != rec.host || rec.smtp_user != rec.user {
        let own = password(&rec.smtp_host, &rec.smtp_user).await;
        if !own.is_empty() {
            return own;
        }
    }
    password(&rec.host, &rec.user).await
}

/// `ewe-auth token --json` → (access token, expires_at in seconds).
pub async fn gmail_token() -> Result<(String, f64), String> {
    let v = tools::run_tool(
        "ewe-auth",
        &["token", "--json"],
        None,
        Duration::from_secs(30),
    )
    .await
    .map_err(|_| {
        "Google did not answer with a token — reconnect Google in ewe Sync.".to_string()
    })?;
    if !b(&v, "ok") {
        return Err("Google did not answer with a token — reconnect Google in ewe Sync.".into());
    }
    let token = s(&v, "access_token");
    if token.is_empty() {
        return Err("Google did not answer with a token — reconnect Google in ewe Sync.".into());
    }
    let exp = v.get("expires_at").and_then(Value::as_f64).unwrap_or(0.0);
    Ok((token, exp))
}

/// Is ewe Sync installed? (The window's "Add account" needs it.)
pub fn sync_app_installed() -> bool {
    tools::which("ewe-sync")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_old_status_shape_is_one_account_without_smtp() {
        let v = json!({"ok": true, "configured": true, "host": "imap.example.org", "user": "me@example.org",
                       "port": 993, "starttls": false, "keyring": true});
        let recs = imap_records_of(&v);
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].id, "imap:me@example.org");
        assert_eq!(recs[0].from_email(), "me@example.org");
        assert!(!recs[0].can_send());
        assert!(recs[0].keyring);

        let v = json!({"ok": true, "configured": true, "host": "mail.example.org", "user": "tester", "keyring": false});
        let recs = imap_records_of(&v);
        assert_eq!(recs[0].id, "imap:tester@mail.example.org");
        assert_eq!(recs[0].from_email(), "tester@mail.example.org");
        assert!(imap_records_of(&json!({"ok": true, "configured": false})).is_empty());
    }

    #[test]
    fn the_new_accounts_shape() {
        let v = json!({"ok": true, "accounts": [
            {"id": "imap:me@example.org", "email": "me@example.org", "name": "Me", "host": "imap.example.org",
             "port": 993, "starttls": false, "user": "me@example.org", "smtp_host": "smtp.example.org",
             "smtp_port": 587, "smtp_security": "starttls", "smtp_user": "me@example.org", "keyring": true},
            {"id": "imap:tester@127.0.0.1", "email": "", "name": "", "host": "127.0.0.1", "port": 1143,
             "starttls": false, "user": "tester", "smtp_host": "127.0.0.1", "smtp_port": 1025,
             "smtp_security": "tls", "smtp_user": "tester", "keyring": true},
            {"host": "", "user": "x"}
        ]});
        let recs = imap_records_of(&v);
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].smtp_security, "starttls");
        assert_eq!(recs[0].smtp_port, 587);
        assert!(recs[0].can_send());
        assert_eq!(recs[1].id, "imap:tester@127.0.0.1");
        assert_eq!(recs[1].from_email(), "tester@127.0.0.1");
    }
}
