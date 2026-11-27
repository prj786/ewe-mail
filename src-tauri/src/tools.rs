//! Small things the rest leans on: where files live, the ewe tools (the
//! theme generator, ewe-conf, ewe-mail, ewe-auth), processes started and reaped.

use std::path::PathBuf;
use std::process::Stdio;

use serde_json::{json, Value};
use tokio::process::Command;

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".local/share"))
}

/// Is `bin` on PATH?
pub fn which(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}

/// Fire-and-forget a process, reaped off-thread (a child nobody waits for
/// stays a zombie for the life of this app).
pub fn spawn_reaped(bin: &str, args: &[&str]) -> bool {
    let child = std::process::Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

/// `$EWE_REPO/bin/<name>` (a developer checkout), the deployed payload
/// (`~/.local/share/ewe/bin`), then `/usr/bin` — the way every ewe app finds
/// the ewe tools.
pub fn ewe_tool(name: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(repo) = std::env::var_os("EWE_REPO") {
        candidates.push(PathBuf::from(repo).join("bin").join(name));
    }
    let h = home();
    candidates.push(h.join(".local/share/ewe/bin").join(name));
    candidates.push(h.join(".config/quickshell/../../bin").join(name));
    candidates.push(PathBuf::from("/usr/bin").join(name));
    candidates.into_iter().find(|p| p.is_file())
}

/// The DE's live look (the whole user-theme.json): the front end keys its
/// theme refresh on it, so a scheme or accent picked in ewe Settings reaches
/// an open window.
#[tauri::command]
pub async fn de_prefs() -> Result<Value, String> {
    let p = home().join(".config/quickshell/user-theme.json");
    let Ok(text) = std::fs::read_to_string(&p) else {
        return Ok(Value::Null);
    };
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

/// The generated tokens for the active look, straight from `ewe-theme show`
/// — the generator is reused, never reimplemented, so the derivation exists
/// in one place.
#[tauri::command]
pub async fn theme_tokens() -> Result<Value, String> {
    let Some(path) = ewe_tool("ewe-theme") else {
        return Err("ewe-theme is not installed".into());
    };
    let out = Command::new("python3")
        .arg(&path)
        .args(["show", "ewe"])
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("ewe-theme: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    Ok(stdout
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str::<Value>(l).ok())
        .unwrap_or(Value::Null))
}

/// `{"ok":true,"name":…}` — what `--version` prints (rule 5: JSON, exit 0).
pub fn version_json() -> Value {
    json!({
        "ok": true,
        "name": "ewe-mail-app",
        "product": "ewe Mail",
        "version": env!("CARGO_PKG_VERSION"),
    })
}

/// What `--status` prints: the accounts and their state, one JSON line.
/// (The backend fills this in from the accounts module — docs/PLAN.md §3.)
pub fn status_json() -> Value {
    json!({ "ok": true, "accounts": [] })
}
