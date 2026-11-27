//! ewe Mail — your mail: Gmail and any other account, in one inbox.
//!
//! A window over your mail servers. Accounts are ewe Sync's (Gmail through
//! the `ewe-auth` broker and your own Google client; any other mailbox
//! through `ewe-mail`'s records in ewe.conf and its password in the keyring).
//! The bar's envelope, the Inbox page and new-mail notifications are the
//! `ewe.mail` plugin's, in the shell (a Tauri window cannot be a layer
//! surface); the plugin opens this app for everything it has no room for.
//!
//!   ewe-mail-app                         open the window (a second launch focuses it)
//!   ewe-mail-app mailto:<…>              … with a new message to that address
//!   ewe-mail-app --compose [mailto:<…>]  … with a new message
//!   ewe-mail-app --open <account> <folder> <id>
//!                                        … on that message (the plugin's rows)
//!   ewe-mail-app --status                one JSON line: the accounts and their state
//!   ewe-mail-app --inbox [--limit N]     one JSON line: every inbox looked at now —
//!                                        the Mail plugin's source (docs/PLAN.md §6)
//!   ewe-mail-app --version               one JSON line
//!
//! Every verb prints JSON and exits 0, like every ewe tool (rule 5).
//! The contract is docs/PLAN.md. The engine (`sync.rs`) and what it leans
//! on know nothing of Tauri; `commands.rs` is the thin layer between.

pub mod accounts;
pub mod cache;
pub mod clean;
mod commands;
mod crash;
pub mod gmail;
pub mod imap;
mod launch;
pub mod mime;
mod pointer;
pub mod settings;
pub mod smtp;
pub mod sync;
pub mod threads;
pub mod tools;
pub mod types;

use std::sync::Mutex;

use tauri::{
    AppHandle, DragDropEvent, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder,
    WindowEvent,
};

use launch::Launch;

const MAIN: &str = "main";

/// What a launch asked for, until the window takes it.
struct Pending(Mutex<Option<Launch>>);

#[tauri::command]
fn take_launch(pending: State<'_, Pending>) -> Option<Launch> {
    pending.0.lock().ok().and_then(|mut p| p.take())
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    // Undecorated: Hyprland tiles it and draws the border. No minimum size:
    // Hyprland gives a tiled window its tile whatever the window asks for,
    // and one that insists on more is drawn squeezed while the pointer is
    // not, so every click lands beside what is drawn (komble-arch#26). The
    // page takes any size.
    let built = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::default())
        .title("ewe Mail")
        .inner_size(1180.0, 760.0)
        .center()
        .decorations(false)
        .build();
    match built {
        Ok(w) => pointer::forget_hover_on_leave(&w),
        Err(e) => eprintln!("ewe-mail-app: could not open the window: {e}"),
    }
}

/// `--inbox [--limit N]`: the Mail plugin's look at every inbox (§6), one
/// JSON line, exit 0 — whatever goes wrong is said in the JSON (rule 5).
fn inbox_json(args: &[String]) -> serde_json::Value {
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
        let mail = match sync::Mail::open() {
            Ok(m) => m,
            Err(e) => match cache::Cache::in_memory() {
                Ok(c) => {
                    eprintln!("ewe-mail-app: {e}; looking without a cache file");
                    sync::Mail::new(c)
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

pub fn run() {
    // a panic aborts (release profile): say why in the journal first
    crash::log_panics();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("{}", tools::version_json());
        return;
    }
    if args.iter().any(|a| a == "--status") {
        println!("{}", tools::status_json());
        return;
    }
    if args.iter().any(|a| a == "--inbox") {
        println!("{}", inbox_json(&args));
        return;
    }
    let first = launch::parse(&args);
    let mail = match sync::Mail::open() {
        Ok(m) => m,
        Err(e) => {
            // a cache that cannot be opened is no reason not to read mail
            eprintln!("ewe-mail-app: {e}; working without a cache file");
            sync::Mail::new(cache::Cache::in_memory().expect("an in-memory cache"))
        }
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // a second launch (the launcher, the plugin, a mailto: link)
            // brings the window forward, with what it asked for
            let rest: Vec<String> = argv.into_iter().skip(1).collect();
            if let Some(l) = launch::parse(&rest) {
                if let Ok(mut slot) = app.state::<Pending>().0.lock() {
                    *slot = Some(l);
                }
                let _ = app.emit("launch", ());
            }
            show_main(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(Pending(Mutex::new(first)))
        .manage(mail)
        .on_window_event(|window, event| match event {
            // files dropped on the window are the ones `attach_dropped` may take
            WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
                window.state::<sync::Mail>().dropped(paths);
            }
            // focus: the account list when stale, and a look for new mail
            WindowEvent::Focused(true) => {
                let mail = window.state::<sync::Mail>().inner().clone();
                tauri::async_runtime::spawn(async move { mail.focus().await });
            }
            _ => {}
        })
        .setup(|app| {
            // the engine's events become the window's `mail` events (§3.3)
            let handle = app.handle().clone();
            let mut rx = app.state::<sync::Mail>().subscribe();
            tauri::async_runtime::spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(e) => {
                            let _ = handle.emit("mail", e.payload());
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
            });
            show_main(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            take_launch,
            tools::de_prefs,
            tools::theme_tokens,
            commands::accounts,
            commands::refresh_accounts,
            commands::folders,
            commands::conversations,
            commands::thread,
            commands::message,
            commands::mark,
            commands::move_to,
            commands::send,
            commands::attach_pick,
            commands::attach_dropped,
            commands::attachment_save,
            commands::attachment_open,
            commands::suggest,
            commands::trust_sender,
            commands::settings,
            commands::set_setting,
            commands::open_link,
            commands::open_sync,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ewe Mail");
}
