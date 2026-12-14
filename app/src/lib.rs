//! ewe Mail on libewe (`docs/MAIL-LIBEWE.md`). The back end is `mail-core`
//! (the engine that was `src-tauri/src`); this crate is the window.
//!
//! - [`app`]: the [`MailApp`] — its [`Message`] tree, `update`, the launch,
//!   the keys, the engine's events.
//! - [`view`]: the rail, the list, the reading pane (App.svelte, Rail,
//!   MailList, Thread, MessageView).
//! - [`body`]: HTML bodies — Blitz on the painter's thread, one network gate.
//! - [`demo`]: the dev mock's answers (shots and tests); [`shot`]: the
//!   `--shot=` scenes of `scripts/scenes.md`.
//! - [`compose`], [`settings`], [`find`]: phase 2.

pub mod app;
pub mod body;
pub mod compose;
pub mod demo;
pub mod events;
pub mod find;
pub mod keys;
pub mod launch;
pub mod layout;
pub mod settings;
pub mod shot;
pub mod trace;
pub mod view;
pub mod when;

pub use app::{MailApp, Message};

/// `--inbox [--limit N]` and `--status`: one JSON line, exit 0, no window —
/// answered before the window runtime (and its single instance) starts, so a
/// running window never takes them (the Mail plugin runs `--inbox` every two
/// minutes).
pub fn cli(args: &[String]) -> Option<serde_json::Value> {
    if args.iter().any(|a| a == "--status") {
        return Some(mail_core::tools::status_json());
    }
    if args.iter().any(|a| a == "--inbox") {
        return Some(mail_core::tools::inbox_json(args));
    }
    None
}
