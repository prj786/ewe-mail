//! The window's commands (docs/PLAN.md §3.2): thin wrappers over the engine
//! in `sync.rs`. Every argument is a string the page sent, so each goes
//! through the engine's checks; every error is one sentence.

use std::path::PathBuf;

use serde_json::{json, Value};
use tauri::State;

use crate::sync::Mail;
use crate::types::Draft;

/// The DE's live look (`mail_core::tools::de_prefs`).
#[tauri::command]
pub async fn de_prefs() -> Result<Value, String> {
    crate::tools::de_prefs().await
}

/// The generated tokens for the active look (`mail_core::tools::theme_tokens`).
#[tauri::command]
pub async fn theme_tokens() -> Result<Value, String> {
    crate::tools::theme_tokens().await
}

#[tauri::command]
pub async fn accounts(mail: State<'_, Mail>) -> Result<Value, String> {
    Ok(mail.accounts().await)
}

#[tauri::command]
pub async fn refresh_accounts(mail: State<'_, Mail>) -> Result<Value, String> {
    Ok(mail.load_accounts().await)
}

#[tauri::command]
pub async fn folders(mail: State<'_, Mail>, account: String) -> Result<Value, String> {
    let f = mail.folders(&account).await?;
    Ok(serde_json::to_value(f).unwrap_or(Value::Null))
}

#[tauri::command]
pub async fn conversations(
    mail: State<'_, Mail>,
    account: Option<String>,
    folder: String,
    query: Option<String>,
    cursor: Option<String>,
) -> Result<Value, String> {
    mail.conversations(
        account.as_deref(),
        &folder,
        query.as_deref().unwrap_or(""),
        cursor.as_deref(),
    )
    .await
}

#[tauri::command]
pub async fn thread(
    mail: State<'_, Mail>,
    account: String,
    folder: String,
    thread: String,
) -> Result<Value, String> {
    mail.thread(&account, &folder, &thread).await
}

#[tauri::command]
pub async fn message(
    mail: State<'_, Mail>,
    account: String,
    folder: String,
    id: String,
) -> Result<Value, String> {
    mail.message(&account, &folder, &id).await
}

#[tauri::command]
pub async fn mark(
    mail: State<'_, Mail>,
    account: String,
    folder: String,
    ids: Vec<String>,
    what: String,
) -> Result<Value, String> {
    mail.mark(&account, &folder, &ids, &what).await?;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub async fn move_to(
    mail: State<'_, Mail>,
    account: String,
    folder: String,
    ids: Vec<String>,
    to: String,
) -> Result<Value, String> {
    mail.move_to(&account, &folder, &ids, &to).await
}

#[tauri::command]
pub async fn send(mail: State<'_, Mail>, draft: Draft) -> Result<Value, String> {
    mail.send(&draft).await?;
    Ok(json!({ "ok": true }))
}

/// ewe's file picker (the portal); the choice never passes through the page.
#[tauri::command]
pub async fn attach_pick(app: tauri::AppHandle, mail: State<'_, Mail>) -> Result<Value, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Attach files")
            .blocking_pick_files()
    })
    .await
    .map_err(|e| e.to_string())?;
    let files: Vec<PathBuf> = picked
        .unwrap_or_default()
        .into_iter()
        .filter_map(|f| f.into_path().ok())
        .collect();
    Ok(Value::Array(mail.offer(&files)))
}

#[tauri::command]
pub async fn attach_dropped(mail: State<'_, Mail>, paths: Vec<String>) -> Result<Value, String> {
    Ok(Value::Array(mail.attach_dropped(&paths)))
}

#[tauri::command]
pub async fn attachment_save(
    app: tauri::AppHandle,
    mail: State<'_, Mail>,
    account: String,
    folder: String,
    id: String,
    index: usize,
) -> Result<Value, String> {
    use tauri_plugin_dialog::DialogExt;
    let (name, _mime, bytes) = mail.attachment(&account, &folder, &id, index).await?;
    let suggested = name.clone();
    let chosen = tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Save attachment")
            .set_file_name(&suggested)
            .blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(path) = chosen.and_then(|f| f.into_path().ok()) else {
        return Ok(json!({ "ok": false }));
    };
    std::fs::write(&path, &bytes).map_err(|e| format!("The file could not be written: {e}"))?;
    Ok(json!({ "ok": true, "path": path.to_string_lossy() }))
}

#[tauri::command]
pub async fn attachment_open(
    mail: State<'_, Mail>,
    account: String,
    folder: String,
    id: String,
    index: usize,
) -> Result<Value, String> {
    mail.attachment_open(&account, &folder, &id, index).await?;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub async fn suggest(mail: State<'_, Mail>, prefix: String) -> Result<Value, String> {
    Ok(serde_json::to_value(mail.suggest(&prefix)).unwrap_or(Value::Null))
}

#[tauri::command]
pub async fn trust_sender(mail: State<'_, Mail>, email: String) -> Result<Value, String> {
    mail.trust_sender(&email)?;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub async fn settings(mail: State<'_, Mail>) -> Result<Value, String> {
    Ok(mail.settings().await)
}

#[tauri::command]
pub async fn set_setting(
    mail: State<'_, Mail>,
    key: String,
    value: Value,
) -> Result<Value, String> {
    mail.set_setting(&key, &value).await?;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub async fn open_link(mail: State<'_, Mail>, url: String) -> Result<Value, String> {
    mail.open_link(&url)?;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub async fn open_sync(mail: State<'_, Mail>, pane: String) -> Result<Value, String> {
    mail.open_sync(&pane)?;
    Ok(json!({ "ok": true }))
}
