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
//!   ewe-mail-app --version               one JSON line
//!
//! Every verb prints JSON and exits 0, like every ewe tool (rule 5).
//! The contract is docs/PLAN.md. The engine (`sync.rs`) and what it leans
//! on know nothing of Tauri; `commands.rs` is the thin layer between.

pub mod accounts;
pub mod cache;
pub mod clean;
mod commands;
pub mod gmail;
pub mod imap;
mod launch;
pub mod mime;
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
    // undecorated: Hyprland tiles it and draws the border
    let built = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::default())
        .title("ewe Mail")
        .inner_size(1180.0, 760.0)
        .min_inner_size(420.0, 520.0)
        .center()
        .decorations(false)
        .build();
    if let Err(e) = built {
        eprintln!("ewe-mail-app: could not open the window: {e}");
    }
}

pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("{}", tools::version_json());
        return;
    }
    if args.iter().any(|a| a == "--status") {
        println!("{}", tools::status_json());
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
