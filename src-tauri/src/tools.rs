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

/// Run an ewe tool (`python3 <path> args…`) with a time limit and read the
/// last JSON line it prints. The tools are Python and print one JSON object;
/// stderr is theirs to keep. Nothing secret ever goes in `args` — a password
/// travels on stdin (`stdin`) when a tool needs one, which none here does.
pub async fn run_tool(
    name: &str,
    args: &[&str],
    stdin: Option<&str>,
    limit: std::time::Duration,
) -> Result<Value, String> {
    let Some(path) = ewe_tool(name) else {
        return Err(format!("{name} is not installed."));
    };
    let mut cmd = Command::new("python3");
    cmd.arg(&path)
        .args(args)
        .env("LANG", "C")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| format!("{name}: {e}"))?;
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        use tokio::io::AsyncWriteExt;
        let _ = pipe.write_all(text.as_bytes()).await;
        drop(pipe);
    }
    let out = tokio::time::timeout(limit, child.wait_with_output())
        .await
        .map_err(|_| format!("{name} did not answer in time."))?
        .map_err(|e| format!("{name}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str::<Value>(l).ok())
        .ok_or_else(|| format!("{name} printed no JSON."))
}

/// `$XDG_CACHE_HOME/ewe-mail` (the cache, opened attachments).
pub fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".cache"))
        .join("ewe-mail")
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

/// What `--status` prints: the accounts and their state, one JSON line,
/// from the tools alone — no network, no window (docs/PLAN.md §4.8).
pub fn status_json() -> Value {
    let accounts = tokio::runtime::Runtime::new()
        .ok()
        .map(|rt| {
            rt.block_on(async {
                let (sources, _) = crate::accounts::read_all().await;
                crate::sync::status_accounts(&sources)
            })
        })
        .unwrap_or_default();
    json!({ "ok": true, "accounts": accounts })
}
