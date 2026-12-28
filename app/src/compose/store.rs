//! Unsent drafts kept across a closed window (`src/lib/drafts.js`): the app's
//! own state file `$XDG_STATE_HOME/ewe-mail-app/drafts.json` (written
//! atomically, `0600`, through [`ewe::desktop::AppState`]), at most 20, the
//! newest first. Never the attachment tokens (they die with the process): an
//! attachment is kept as its name and size only.
//!
//! **0.1.0's drafts** lived in WebKit's localStorage under `ewe-mail.drafts`.
//! The first start of the native app reads them once, read-only: WebKit's
//! localStorage files under the Tauri app's data folder
//! (`$XDG_DATA_HOME/io.github.prj786.ewe-mail/`, either layout WebKit has
//! used: `localstorage/<origin>.localstorage` and
//! `storage/<salt>/<origin>/LocalStorage/localstorage.sqlite3`) are COPIED
//! (with their `-wal`) into a private folder of ours and read there, so
//! nothing — not even SQLite's lock or index files — is ever made next to
//! WebKit's. The import is marked done in the state file whatever it found;
//! a missing or unreadable file is nothing to import.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ewe::desktop::AppState;
use mail_core::rich::Marks;
use mail_core::types::{Person, ReplyRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Mode;

/// At most this many drafts are kept (drafts.js' `slice(0, 20)`).
pub const KEEP: usize = 20;
/// The localStorage key 0.1.0 kept them under.
pub const WEBKIT_KEY: &str = "ewe-mail.drafts";
/// The Tauri app's identifier: its WebKit data folder's name.
pub const TAURI_ID: &str = "io.github.prj786.ewe-mail";

/// An attachment as a draft remembers it: no token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Kept {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: u64,
}

/// One kept draft: drafts.js' `toSaved` shape, so 0.1.0's import as they are.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub id: String,
    #[serde(default = "new_mode")]
    pub mode: Mode,
    #[serde(default)]
    pub account: String,
    #[serde(default)]
    pub to: Vec<Person>,
    #[serde(default)]
    pub cc: Vec<Person>,
    #[serde(default)]
    pub bcc: Vec<Person>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub text: String,
    /// What of the text is bold, italic or a link (none before 0.3.0).
    #[serde(default, skip_serializing_if = "Marks::is_empty")]
    pub marks: Marks,
    #[serde(default)]
    pub reply: Option<ReplyRef>,
    #[serde(default)]
    pub forward: bool,
    #[serde(default)]
    pub attachments: Vec<Kept>,
    /// When it was kept (ms).
    #[serde(default)]
    pub saved: i64,
}

fn new_mode() -> Mode {
    Mode::New
}

impl std::fmt::Debug for Saved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Saved")
            .field("mode", &self.mode)
            .field("to", &self.to.len())
            .field("text_len", &self.text.len())
            .field("attachments", &self.attachments.len())
            .finish_non_exhaustive()
    }
}

impl Saved {
    /// Does this draft say anything worth keeping (drafts.js' `worthKeeping`)?
    pub fn worth_keeping(&self) -> bool {
        !self.text.trim().is_empty()
            || !self.subject.trim().is_empty()
            || !self.to.is_empty()
            || !self.cc.is_empty()
            || !self.bcc.is_empty()
    }
}

/// Keep `d` first (replacing one with its id); an empty one is dropped.
pub fn keep(list: &mut Vec<Saved>, d: Saved) {
    list.retain(|x| x.id != d.id);
    if d.worth_keeping() {
        list.insert(0, d);
    }
    list.truncate(KEEP);
}

/// Forget the draft `id`.
pub fn forget(list: &mut Vec<Saved>, id: &str) {
    list.retain(|x| x.id != id);
}

/// The state file.
#[derive(Clone, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    version: u32,
    /// 0.1.0's drafts were looked for (found or not).
    #[serde(default)]
    imported: bool,
    #[serde(default)]
    drafts: Vec<Saved>,
}

/// Where the drafts are kept. Without one (the demo, shots, `--demo`, the
/// tests that don't make one) they live in memory only.
#[derive(Clone)]
pub struct Store {
    state: AppState,
    /// The Tauri app's data folder, to look for 0.1.0's drafts in.
    webkit: Option<PathBuf>,
    /// The newest snapshot written so far (an older write that comes late is
    /// skipped).
    written: Arc<Mutex<u64>>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Store")
    }
}

/// What a load found.
#[derive(Clone, Default)]
pub struct Loaded {
    pub drafts: Vec<Saved>,
    /// Drafts of 0.1.0 brought over by this load (0 after the first start).
    pub imported: usize,
}

impl std::fmt::Debug for Loaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loaded")
            .field("drafts", &self.drafts.len())
            .field("imported", &self.imported)
            .finish()
    }
}

const NAME: &str = "drafts";

impl Store {
    /// The app's: `$XDG_STATE_HOME/<app id>/drafts.json`, and 0.1.0's drafts
    /// looked for in `$XDG_DATA_HOME/io.github.prj786.ewe-mail/`.
    pub fn real(app_id: &str) -> Store {
        Store::at(
            AppState::new(app_id).dir().to_path_buf(),
            Some(ewe::desktop::xdg::data_home().join(TAURI_ID)),
        )
    }

    /// A store in `dir`, importing from `webkit` (tests: fixtures only).
    pub fn at(dir: impl Into<PathBuf>, webkit: Option<PathBuf>) -> Store {
        Store {
            state: AppState::at(dir.into()),
            webkit,
            written: Arc::new(Mutex::new(0)),
        }
    }

    /// The state file's path.
    pub fn file(&self) -> PathBuf {
        self.state.file(NAME)
    }

    fn read(&self) -> File {
        self.state.load::<File>(NAME).unwrap_or_default()
    }

    /// The kept drafts — and, the first time, 0.1.0's (written back with the
    /// import marked done). Blocking: run it off the UI thread.
    pub fn load(&self) -> Loaded {
        let mut f = self.read();
        let mut imported = 0;
        if !f.imported {
            let found = self
                .webkit
                .as_deref()
                .map(|root| import(root, &self.state))
                .unwrap_or_default();
            for d in found {
                if f.drafts.iter().any(|x| x.id == d.id) {
                    continue;
                }
                f.drafts.push(d);
                imported += 1;
            }
            f.drafts.sort_by_key(|d| std::cmp::Reverse(d.saved));
            f.drafts.truncate(KEEP);
            f.imported = true;
            f.version = 1;
            if let Err(e) = self.state.save(NAME, &f) {
                eprintln!(
                    "ewe-mail: the drafts file could not be written: {}",
                    e.kind()
                );
            }
        }
        f.drafts.retain(|d| !d.id.is_empty());
        Loaded {
            drafts: f.drafts,
            imported,
        }
    }

    /// Write `drafts` as snapshot `generation` (a later snapshot already written
    /// wins). Blocking.
    pub fn write(&self, generation: u64, drafts: &[Saved]) -> bool {
        let Ok(mut last) = self.written.lock() else {
            return false;
        };
        if generation < *last {
            return true;
        }
        let f = File {
            version: 1,
            // whoever writes has loaded first: the import is behind us
            imported: true,
            drafts: drafts.to_vec(),
        };
        match self.state.save(NAME, &f) {
            Ok(()) => {
                *last = generation;
                true
            }
            Err(e) => {
                eprintln!(
                    "ewe-mail: the drafts file could not be written: {}",
                    e.kind()
                );
                false
            }
        }
    }
}

// ── 0.1.0's drafts, from WebKit's localStorage ──────────────────────────

/// The localStorage files under `root`: `*.localstorage` (the older layout)
/// and `localstorage.sqlite3` (the per-origin one), a few levels deep, no
/// symlinks followed, at most 32.
fn candidates(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_dir() && depth < 5 {
                stack.push((p, depth + 1));
            } else if ft.is_file() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.ends_with(".localstorage") || name == "localstorage.sqlite3" {
                    out.push(p);
                    if out.len() >= 32 {
                        return out;
                    }
                }
            }
        }
    }
    out.sort();
    out
}

/// A localStorage value: UTF-16 (little-endian) as WebKit writes it, or
/// UTF-8 text.
fn decode(v: rusqlite::types::ValueRef<'_>) -> Option<String> {
    use rusqlite::types::ValueRef;
    let looks = |s: &str| matches!(s.trim_start().chars().next(), Some('[' | '{'));
    match v {
        ValueRef::Text(b) => String::from_utf8(b.to_vec()).ok(),
        ValueRef::Blob(b) => {
            if b.len() % 2 == 0 {
                let units: Vec<u16> = b
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect();
                if let Ok(s) = String::from_utf16(&units)
                    && looks(&s)
                {
                    return Some(s);
                }
            }
            std::str::from_utf8(b)
                .ok()
                .filter(|s| looks(s))
                .map(str::to_string)
        }
        _ => None,
    }
}

/// drafts.js' `load`: a JSON array; entries without an id (or that don't
/// read as a draft) are left out.
fn parse(json: &str) -> Vec<Saved> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    list.into_iter()
        .filter(|v| {
            v.get("id")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
        })
        .filter_map(|v| serde_json::from_value::<Saved>(v).ok())
        .collect()
}

/// Read the drafts key of one localStorage file, from a private copy.
fn read_one(file: &Path, scratch: &Path) -> Vec<Saved> {
    let copy = scratch.join("ls.sqlite3");
    if std::fs::copy(file, &copy).is_err() {
        return Vec::new();
    }
    // the write-ahead log holds what was not checkpointed yet
    let mut wal = file.as_os_str().to_owned();
    wal.push("-wal");
    let wal = PathBuf::from(wal);
    if wal.is_file() {
        let _ = std::fs::copy(&wal, scratch.join("ls.sqlite3-wal"));
    }
    let Ok(db) = rusqlite::Connection::open(&copy) else {
        return Vec::new();
    };
    let found = db
        .query_row(
            "SELECT value FROM ItemTable WHERE key = ?1",
            [WEBKIT_KEY],
            |r| Ok(decode(r.get_ref(0)?)),
        )
        .ok()
        .flatten();
    drop(db);
    for n in [
        "ls.sqlite3",
        "ls.sqlite3-wal",
        "ls.sqlite3-shm",
        "ls.sqlite3-journal",
    ] {
        let _ = std::fs::remove_file(scratch.join(n));
    }
    found.map(|s| parse(&s)).unwrap_or_default()
}

/// Every draft 0.1.0 left in WebKit's localStorage under `root` (one per
/// id, the newest kept). Never writes under `root`.
pub fn import(root: &Path, state: &AppState) -> Vec<Saved> {
    let files = candidates(root);
    if files.is_empty() {
        return Vec::new();
    }
    let scratch = state.dir().join(format!("import-{}", std::process::id()));
    {
        use std::os::unix::fs::DirBuilderExt;
        if std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&scratch)
            .is_err()
        {
            return Vec::new();
        }
    }
    let mut out: Vec<Saved> = Vec::new();
    for f in files {
        for d in read_one(&f, &scratch) {
            match out.iter_mut().find(|x| x.id == d.id) {
                Some(x) if x.saved >= d.saved => {}
                Some(x) => *x = d,
                None => out.push(d),
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(id: &str, text: &str) -> Saved {
        Saved {
            id: id.into(),
            mode: Mode::New,
            account: "imap:me@example.org".into(),
            to: vec![],
            cc: vec![],
            bcc: vec![],
            subject: String::new(),
            text: text.into(),
            marks: Marks::default(),
            reply: None,
            forward: false,
            attachments: vec![],
            saved: 1,
        }
    }

    #[test]
    fn kept_replaced_newest_first_and_empty_ones_dropped() {
        let mut l = Vec::new();
        keep(&mut l, saved("d1", "Hello"));
        keep(&mut l, saved("d2", "Two"));
        keep(&mut l, saved("d1", "Changed"));
        assert_eq!(
            l.iter().map(|d| d.text.as_str()).collect::<Vec<_>>(),
            ["Changed", "Two"]
        );
        keep(&mut l, saved("d2", "  \n"));
        assert_eq!(l.len(), 1, "an empty draft is not worth keeping");
        for i in 0..30 {
            keep(&mut l, saved(&format!("n{i}"), "x"));
        }
        assert_eq!(l.len(), KEEP);
        forget(&mut l, "n29");
        assert_eq!(l[0].id, "n28");
    }

    #[test]
    fn garbage_reads_as_nothing() {
        assert!(parse("{not json").is_empty());
        assert!(parse("{\"a\":1}").is_empty());
        let l = parse("[null, {\"id\":\"ok\"}, {\"noid\":true}, {\"id\":\"\"}]");
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].id, "ok");
        assert_eq!(l[0].mode, Mode::New);
    }

    #[test]
    fn debug_shows_no_draft_text() {
        let mut d = saved("d1", "Dinner with Nino");
        d.to = vec![Person::new("Nino", "nino@example.org")];
        d.subject = "Saturday".into();
        let s = format!("{d:?}");
        assert!(!s.contains("Nino") && !s.contains("Saturday") && !s.contains("Dinner"));
    }
}
