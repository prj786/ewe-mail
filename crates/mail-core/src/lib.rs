//! ewe Mail's back end — your mail: Gmail and any other account, in one inbox.
//!
//! The engine that was 0.1's `src-tauri/src` (docs/MAIL-LIBEWE.md, "Phase 1";
//! the tag `tauri-final`), with no UI toolkit in it: accounts (Gmail through the `ewe-auth` broker and your
//! own Google client; any other mailbox through `ewe-mail`'s records in
//! ewe.conf and its password in the keyring), IMAP/SMTP, Gmail's REST, MIME,
//! the HTML cleaner, threads, the cache, settings and the launch. The window
//! is somebody else's: the libewe app (`app/`) drives [`sync::Mail`] and
//! listens to its events ([`sync::Mail::subscribe`], a broadcast of
//! [`sync::Event`]).
//!
//! [`api`] is every command of docs/PLAN.md §3.2 as one call
//! (`invoke(cmd, args)`), answered by the engine or by a stand-in (the app's
//! demo, the tests' recording fake); [`text`] is the page's pure helpers
//! (`src/lib/mail.js`) in Rust.

pub mod accounts;
pub mod api;
pub mod cache;
pub mod clean;
pub mod crash;
pub mod gmail;
pub mod imap;
pub mod launch;
pub mod mime;
pub mod pictures;
pub mod rich;
pub mod rt;
pub mod settings;
pub mod smtp;
pub mod sync;
pub mod text;
pub mod threads;
pub mod tools;
pub mod types;
