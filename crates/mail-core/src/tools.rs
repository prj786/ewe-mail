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

/// Make `dir` (and what is missing above it) and leave it `0700`: the mail
/// cache holds bodies and opened attachments, nobody else's to read. An
/// existing folder (0.1.0 made it `0755`) is narrowed too.
pub fn private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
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
/// an open window. (The Tauri build's `de_prefs` command.)
pub async fn de_prefs() -> Result<Value, String> {
    let p = home().join(".config/quickshell/user-theme.json");
    let Ok(text) = std::fs::read_to_string(&p) else {
        return Ok(Value::Null);
    };
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

/// The generated tokens for the active look, straight from `ewe-theme show`
/// — the generator is reused, never reimplemented, so the derivation exists
/// in one place. (The Tauri build's `theme_tokens` command; the libewe app
/// follows `theme-tokens.json` itself.)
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

/// `--inbox [--limit N]`: the Mail plugin's look at every inbox (§6), one
/// JSON line, exit 0 — whatever goes wrong is said in the JSON (rule 5).
pub fn inbox_json(args: &[String]) -> serde_json::Value {
    let limit = args
        .iter()
        .position(|a| a == "--limit")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(1, 50);
    let Ok(rt) = tokio::runtime::Runtime::new() else {
        return serde_json::json!({"ok": false, "error": "internal", "message": "No runtime."});
    };
    let out = rt.block_on(async {
        let mail = match crate::sync::Mail::open() {
            Ok(m) => m,
            Err(e) => match crate::cache::Cache::in_memory() {
                Ok(c) => {
                    eprintln!("ewe-mail-app: {e}; looking without a cache file");
                    crate::sync::Mail::new(c)
                }
                Err(e) => {
                    return serde_json::json!({"ok": false, "error": "cache", "message": e})
                }
            },
        };
        let out = tokio::time::timeout(std::time::Duration::from_secs(50), mail.inbox_look(limit))
            .await
            .unwrap_or_else(|_| {
                serde_json::json!({"ok": false, "error": "timeout", "message": "The mail servers took too long to answer."})
            });
        out
    });
    // whatever the look left running ends with it, without waiting on it
    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    out
}
