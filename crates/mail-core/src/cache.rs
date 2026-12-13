//! The cache (docs/PLAN.md §4.7): `$XDG_CACHE_HOME/ewe-mail/mail.sqlite`.
//! It holds what makes the list instant — rows, the IMAP metadata threads
//! are computed from, folder lists and their sync marks, the last 500 opened
//! messages' raw bytes, people seen, trusted senders. Deleting it loses
//! nothing but time. No password or token is ever written here.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};

use crate::types::{Folder, Person, Row};

pub const KEEP_MESSAGES: i64 = 500;

/// What the list fetch keeps about one IMAP message (the threads module
/// groups these; the rows are derived from them).
#[derive(Clone, PartialEq, Eq)]
pub struct MetaRow {
    pub account: String,
    pub folder: String,
    pub uid: u32,
    pub message_id: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub subject: String,
    pub from: Person,
    pub date: i64,
    pub unread: bool,
    pub starred: bool,
    pub has_attachment: bool,
    pub snippet: String,
}

impl std::fmt::Debug for MetaRow {
    // what the mail says (people, subject, text) stays out of `{:?}`
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MetaRow")
            .field("folder", &self.folder)
            .field("uid", &self.uid)
            .field("date", &self.date)
            .field("unread", &self.unread)
            .field("starred", &self.starred)
            .field("has_attachment", &self.has_attachment)
            .finish_non_exhaustive()
    }
}

/// Where a folder's sync stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FolderState {
    pub account: String,
    pub folder: String,
    pub uidvalidity: u32,
    /// the highest UID whose metadata is here
    pub highest_uid: u32,
    /// the lowest UID fetched so far (older pages go below it)
    pub lowest_uid: u32,
    /// nothing older is left on the server
    pub complete: bool,
    /// Gmail: the historyId new mail is asked from
    pub history_id: u64,
    /// Gmail: the page token for the rows after the cached ones
    pub page_token: String,
}

pub struct Cache {
    conn: Mutex<Connection>,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS accounts(id TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS folders(account TEXT PRIMARY KEY, json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS rows(
  account TEXT NOT NULL, folder TEXT NOT NULL, thread TEXT NOT NULL,
  date INTEGER NOT NULL, json TEXT NOT NULL,
  PRIMARY KEY(account, folder, thread));
CREATE INDEX IF NOT EXISTS rows_by_date ON rows(account, folder, date DESC);
CREATE TABLE IF NOT EXISTS meta(
  account TEXT NOT NULL, folder TEXT NOT NULL, uid INTEGER NOT NULL,
  message_id TEXT NOT NULL, in_reply_to TEXT NOT NULL, refs TEXT NOT NULL,
  subject TEXT NOT NULL, from_name TEXT NOT NULL, from_email TEXT NOT NULL,
  date INTEGER NOT NULL, unread INTEGER NOT NULL, starred INTEGER NOT NULL,
  has_att INTEGER NOT NULL, snippet TEXT NOT NULL,
  PRIMARY KEY(account, folder, uid));
CREATE TABLE IF NOT EXISTS folder_state(
  account TEXT NOT NULL, folder TEXT NOT NULL,
  uidvalidity INTEGER NOT NULL, highest_uid INTEGER NOT NULL, lowest_uid INTEGER NOT NULL,
  complete INTEGER NOT NULL, history_id INTEGER NOT NULL, page_token TEXT NOT NULL,
  PRIMARY KEY(account, folder));
CREATE TABLE IF NOT EXISTS messages(
  account TEXT NOT NULL, folder TEXT NOT NULL, id TEXT NOT NULL,
  raw BLOB NOT NULL, opened_at INTEGER NOT NULL,
  PRIMARY KEY(account, folder, id));
CREATE TABLE IF NOT EXISTS people(
  email TEXT PRIMARY KEY, name TEXT NOT NULL,
  seen INTEGER NOT NULL, sent INTEGER NOT NULL, last INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS trusted(email TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS gthreads(
  account TEXT NOT NULL, thread TEXT NOT NULL, history INTEGER NOT NULL,
  PRIMARY KEY(account, thread));
";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn e(err: rusqlite::Error) -> String {
    format!("The cache could not be read or written: {err}")
}

impl Cache {
    /// Open (or make) the cache file: its folder `0700`, the file and its
    /// WAL and shared-memory files `0600` (bodies are private; 0.1.0 left
    /// them `0755`/`0644`, narrowed here). SQLite makes `-wal` and `-shm`
    /// with the database file's own mode.
    pub fn open(path: &Path) -> Result<Cache, String> {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        if let Some(dir) = path.parent() {
            crate::tools::private_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        for suffix in ["", "-wal", "-shm"] {
            let mut f = path.as_os_str().to_owned();
            f.push(suffix);
            let f = std::path::PathBuf::from(f);
            if f.exists() {
                let _ = std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600));
            }
        }
        let conn = Connection::open(path).map_err(e)?;
        Cache::init(conn)
    }

    pub fn in_memory() -> Result<Cache, String> {
        Cache::init(Connection::open_in_memory().map_err(e)?)
    }

    fn init(conn: Connection) -> Result<Cache, String> {
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")
            .map_err(e)?;
        // two processes share the file: the window and the Mail plugin's
        // `--inbox` look; a write in one waits for the other, never fails
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(e)?;
        conn.execute_batch(SCHEMA).map_err(e)?;
        Ok(Cache {
            conn: Mutex::new(conn),
        })
    }

    fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "The cache is busy.".to_string())?;
        f(&conn).map_err(e)
    }

    // ── accounts ────────────────────────────────────────────────────────

    /// Remember the accounts in the list; everything of an account that
    /// left is deleted (§4.7).
    pub fn keep_accounts(&self, ids: &[String]) -> Result<(), String> {
        self.with(|c| {
            let mut gone: Vec<String> = Vec::new();
            {
                let mut st = c.prepare("SELECT id FROM accounts")?;
                for id in st.query_map([], |r| r.get::<_, String>(0))? {
                    let id = id?;
                    if !ids.contains(&id) {
                        gone.push(id);
                    }
                }
            }
            for id in gone {
                for table in [
                    "folders",
                    "rows",
                    "meta",
                    "folder_state",
                    "messages",
                    "accounts",
                ] {
                    let col = if table == "accounts" { "id" } else { "account" };
                    c.execute(&format!("DELETE FROM {table} WHERE {col} = ?1"), [&id])?;
                }
            }
            for id in ids {
                c.execute("INSERT OR IGNORE INTO accounts(id) VALUES (?1)", [id])?;
            }
            Ok(())
        })
    }

    // ── folders ─────────────────────────────────────────────────────────

    pub fn folders(&self, account: &str) -> Result<Option<Vec<Folder>>, String> {
        self.with(|c| {
            let json: Option<String> = c
                .query_row(
                    "SELECT json FROM folders WHERE account = ?1",
                    [account],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
        })
    }

    pub fn set_folders(&self, account: &str, folders: &[Folder]) -> Result<(), String> {
        let json = serde_json::to_string(folders).unwrap_or_default();
        self.with(|c| {
            c.execute(
                "INSERT INTO folders(account, json) VALUES (?1, ?2) ON CONFLICT(account) DO UPDATE SET json = excluded.json",
                params![account, json],
            )?;
            Ok(())
        })
    }

    // ── rows ────────────────────────────────────────────────────────────

    pub fn rows(
        &self,
        account: &str,
        folder: &str,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<Row>, String> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT json FROM rows WHERE account = ?1 AND folder = ?2 ORDER BY date DESC, thread LIMIT ?3 OFFSET ?4",
            )?;
            let it = st.query_map(params![account, folder, limit, offset], |r| r.get::<_, String>(0))?;
            Ok(it.filter_map(|j| j.ok().and_then(|j| serde_json::from_str(&j).ok())).collect())
        })
    }

    pub fn row_count(&self, account: &str, folder: &str) -> Result<i64, String> {
        self.with(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM rows WHERE account = ?1 AND folder = ?2",
                params![account, folder],
                |r| r.get(0),
            )
        })
    }

    pub fn row(&self, account: &str, folder: &str, thread: &str) -> Result<Option<Row>, String> {
        self.with(|c| {
            let json: Option<String> = c
                .query_row(
                    "SELECT json FROM rows WHERE account = ?1 AND folder = ?2 AND thread = ?3",
                    params![account, folder, thread],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
        })
    }

    /// The folder's rows become exactly these (IMAP: recomputed from meta).
    pub fn replace_rows(&self, account: &str, folder: &str, rows: &[Row]) -> Result<(), String> {
        self.with(|c| {
            c.execute(
                "DELETE FROM rows WHERE account = ?1 AND folder = ?2",
                params![account, folder],
            )?;
            let mut st = c.prepare(
                "INSERT INTO rows(account, folder, thread, date, json) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for r in rows {
                st.execute(params![
                    account,
                    folder,
                    r.thread,
                    r.date,
                    serde_json::to_string(r).unwrap_or_default()
                ])?;
            }
            Ok(())
        })
    }

    /// Gmail: a page of rows lands; rows newer than the page's oldest that
    /// the page no longer names have left the folder.
    pub fn merge_rows(
        &self,
        account: &str,
        folder: &str,
        rows: &[Row],
        first_page: bool,
    ) -> Result<(), String> {
        self.with(|c| {
            if first_page {
                let oldest = rows.iter().map(|r| r.date).min().unwrap_or(0);
                let keep: Vec<String> = rows.iter().map(|r| r.thread.clone()).collect();
                let mut st = c.prepare("SELECT thread FROM rows WHERE account = ?1 AND folder = ?2 AND date >= ?3")?;
                let gone: Vec<String> = st
                    .query_map(params![account, folder, oldest], |r| r.get::<_, String>(0))?
                    .filter_map(|t| t.ok())
                    .filter(|t| !keep.contains(t))
                    .collect();
                for t in gone {
                    c.execute("DELETE FROM rows WHERE account = ?1 AND folder = ?2 AND thread = ?3", params![account, folder, t])?;
                }
                if rows.is_empty() {
                    c.execute("DELETE FROM rows WHERE account = ?1 AND folder = ?2", params![account, folder])?;
                }
            }
            let mut st = c.prepare(
                "INSERT INTO rows(account, folder, thread, date, json) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(account, folder, thread) DO UPDATE SET date = excluded.date, json = excluded.json",
            )?;
            for r in rows {
                st.execute(params![account, folder, r.thread, r.date, serde_json::to_string(r).unwrap_or_default()])?;
            }
            Ok(())
        })
    }

    pub fn put_row(&self, r: &Row) -> Result<(), String> {
        self.merge_rows(&r.account, &r.folder, std::slice::from_ref(r), false)
    }

    pub fn delete_row(&self, account: &str, folder: &str, thread: &str) -> Result<(), String> {
        self.with(|c| {
            c.execute(
                "DELETE FROM rows WHERE account = ?1 AND folder = ?2 AND thread = ?3",
                params![account, folder, thread],
            )?;
            Ok(())
        })
    }

    /// Every cached row of a folder (for diffing after a refresh).
    pub fn all_rows(&self, account: &str, folder: &str) -> Result<Vec<Row>, String> {
        self.rows(account, folder, 0, i64::MAX)
    }

    // ── IMAP metadata ───────────────────────────────────────────────────

    pub fn meta(&self, account: &str, folder: &str) -> Result<Vec<MetaRow>, String> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT uid, message_id, in_reply_to, refs, subject, from_name, from_email, date, unread, starred, has_att, snippet
                 FROM meta WHERE account = ?1 AND folder = ?2 ORDER BY uid",
            )?;
            let it = st.query_map(params![account, folder], |r| {
                Ok(MetaRow {
                    account: account.to_string(),
                    folder: folder.to_string(),
                    uid: r.get::<_, i64>(0)? as u32,
                    message_id: r.get(1)?,
                    in_reply_to: r.get(2)?,
                    references: r
                        .get::<_, String>(3)?
                        .split(' ')
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect(),
                    subject: r.get(4)?,
                    from: Person {
                        name: r.get(5)?,
                        email: r.get(6)?,
                    },
                    date: r.get(7)?,
                    unread: r.get::<_, i64>(8)? != 0,
                    starred: r.get::<_, i64>(9)? != 0,
                    has_attachment: r.get::<_, i64>(10)? != 0,
                    snippet: r.get(11)?,
                })
            })?;
            Ok(it.filter_map(|m| m.ok()).collect())
        })
    }

    pub fn upsert_meta(&self, rows: &[MetaRow]) -> Result<(), String> {
        self.with(|c| {
            let mut st = c.prepare(
                "INSERT INTO meta(account, folder, uid, message_id, in_reply_to, refs, subject, from_name, from_email, date, unread, starred, has_att, snippet)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                 ON CONFLICT(account, folder, uid) DO UPDATE SET unread = excluded.unread, starred = excluded.starred,
                   snippet = CASE WHEN excluded.snippet = '' THEN meta.snippet ELSE excluded.snippet END",
            )?;
            for m in rows {
                st.execute(params![
                    m.account,
                    m.folder,
                    m.uid as i64,
                    m.message_id,
                    m.in_reply_to,
                    m.references.join(" "),
                    m.subject,
                    m.from.name,
                    m.from.email,
                    m.date,
                    m.unread as i64,
                    m.starred as i64,
                    m.has_attachment as i64,
                    m.snippet
                ])?;
            }
            Ok(())
        })
    }

    pub fn set_meta_flags(
        &self,
        account: &str,
        folder: &str,
        uid: u32,
        unread: Option<bool>,
        starred: Option<bool>,
    ) -> Result<(), String> {
        self.with(|c| {
            if let Some(u) = unread {
                c.execute(
                    "UPDATE meta SET unread = ?4 WHERE account = ?1 AND folder = ?2 AND uid = ?3",
                    params![account, folder, uid as i64, u as i64],
                )?;
            }
            if let Some(s) = starred {
                c.execute(
                    "UPDATE meta SET starred = ?4 WHERE account = ?1 AND folder = ?2 AND uid = ?3",
                    params![account, folder, uid as i64, s as i64],
                )?;
            }
            Ok(())
        })
    }

    pub fn set_snippet(
        &self,
        account: &str,
        folder: &str,
        uid: u32,
        snippet: &str,
    ) -> Result<(), String> {
        self.with(|c| {
            c.execute(
                "UPDATE meta SET snippet = ?4 WHERE account = ?1 AND folder = ?2 AND uid = ?3",
                params![account, folder, uid as i64, snippet],
            )?;
            Ok(())
        })
    }

    pub fn delete_meta(&self, account: &str, folder: &str, uids: &[u32]) -> Result<(), String> {
        self.with(|c| {
            let mut st =
                c.prepare("DELETE FROM meta WHERE account = ?1 AND folder = ?2 AND uid = ?3")?;
            for u in uids {
                st.execute(params![account, folder, *u as i64])?;
            }
            Ok(())
        })
    }

    /// A UIDVALIDITY change: the folder's rows and metadata are stale.
    pub fn clear_folder(&self, account: &str, folder: &str) -> Result<(), String> {
        self.with(|c| {
            for table in ["rows", "meta", "folder_state", "messages"] {
                c.execute(
                    &format!("DELETE FROM {table} WHERE account = ?1 AND folder = ?2"),
                    params![account, folder],
                )?;
            }
            Ok(())
        })
    }

    // ── folder state ────────────────────────────────────────────────────

    pub fn state(&self, account: &str, folder: &str) -> Result<Option<FolderState>, String> {
        self.with(|c| {
            c.query_row(
                "SELECT uidvalidity, highest_uid, lowest_uid, complete, history_id, page_token FROM folder_state WHERE account = ?1 AND folder = ?2",
                params![account, folder],
                |r| {
                    Ok(FolderState {
                        account: account.to_string(),
                        folder: folder.to_string(),
                        uidvalidity: r.get::<_, i64>(0)? as u32,
                        highest_uid: r.get::<_, i64>(1)? as u32,
                        lowest_uid: r.get::<_, i64>(2)? as u32,
                        complete: r.get::<_, i64>(3)? != 0,
                        history_id: r.get::<_, i64>(4)? as u64,
                        page_token: r.get(5)?,
                    })
                },
            )
            .optional()
        })
    }

    pub fn set_state(&self, s: &FolderState) -> Result<(), String> {
        self.with(|c| {
            c.execute(
                "INSERT INTO folder_state(account, folder, uidvalidity, highest_uid, lowest_uid, complete, history_id, page_token)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(account, folder) DO UPDATE SET uidvalidity = excluded.uidvalidity, highest_uid = excluded.highest_uid,
                   lowest_uid = excluded.lowest_uid, complete = excluded.complete, history_id = excluded.history_id, page_token = excluded.page_token",
                params![
                    s.account,
                    s.folder,
                    s.uidvalidity as i64,
                    s.highest_uid as i64,
                    s.lowest_uid as i64,
                    s.complete as i64,
                    s.history_id as i64,
                    s.page_token
                ],
            )?;
            Ok(())
        })
    }

    // ── opened messages ─────────────────────────────────────────────────

    pub fn raw(&self, account: &str, folder: &str, id: &str) -> Result<Option<Vec<u8>>, String> {
        self.with(|c| {
            c.query_row(
                "SELECT raw FROM messages WHERE account = ?1 AND folder = ?2 AND id = ?3",
                params![account, folder, id],
                |r| r.get(0),
            )
            .optional()
        })
    }

    pub fn put_raw(&self, account: &str, folder: &str, id: &str, raw: &[u8]) -> Result<(), String> {
        self.with(|c| {
            c.execute(
                "INSERT INTO messages(account, folder, id, raw, opened_at) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(account, folder, id) DO UPDATE SET raw = excluded.raw, opened_at = excluded.opened_at",
                params![account, folder, id, raw, now_ms()],
            )?;
            c.execute(
                "DELETE FROM messages WHERE rowid IN (SELECT rowid FROM messages ORDER BY opened_at DESC LIMIT -1 OFFSET ?1)",
                [KEEP_MESSAGES],
            )?;
            Ok(())
        })
    }

    pub fn forget_raw(&self, account: &str, folder: &str, id: &str) -> Result<(), String> {
        self.with(|c| {
            c.execute(
                "DELETE FROM messages WHERE account = ?1 AND folder = ?2 AND id = ?3",
                params![account, folder, id],
            )?;
            Ok(())
        })
    }

    // ── people ──────────────────────────────────────────────────────────

    /// People seen in mail (`sent`: addressed by me — they rank first).
    pub fn saw_people(&self, people: &[Person], sent: bool) -> Result<(), String> {
        self.with(|c| {
            let mut st = c.prepare(
                "INSERT INTO people(email, name, seen, sent, last) VALUES (?1, ?2, 1, ?3, ?4)
                 ON CONFLICT(email) DO UPDATE SET seen = people.seen + 1, sent = people.sent + excluded.sent,
                   name = CASE WHEN excluded.name = '' THEN people.name ELSE excluded.name END, last = excluded.last",
            )?;
            for p in people {
                if p.email.contains('@') {
                    st.execute(params![p.email.to_lowercase(), p.name, sent as i64, now_ms()])?;
                }
            }
            Ok(())
        })
    }

    pub fn suggest(&self, prefix: &str, limit: i64) -> Result<Vec<Person>, String> {
        let p = prefix.trim().to_lowercase();
        if p.is_empty() {
            return Ok(vec![]);
        }
        let like = format!("{}%", p.replace(['%', '_'], ""));
        let word = format!("% {}%", p.replace(['%', '_'], ""));
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT name, email FROM people
                 WHERE email LIKE ?1 OR lower(name) LIKE ?1 OR lower(name) LIKE ?2
                 ORDER BY sent DESC, seen DESC, last DESC LIMIT ?3",
            )?;
            let it = st.query_map(params![like, word, limit], |r| {
                Ok(Person {
                    name: r.get(0)?,
                    email: r.get(1)?,
                })
            })?;
            Ok(it.filter_map(|p| p.ok()).collect())
        })
    }

    // ── trusted senders ─────────────────────────────────────────────────

    pub fn trusted(&self, email: &str) -> Result<bool, String> {
        self.with(|c| {
            c.query_row(
                "SELECT 1 FROM trusted WHERE email = ?1",
                [email.trim().to_lowercase()],
                |_| Ok(()),
            )
            .optional()
            .map(|o| o.is_some())
        })
    }

    /// Gmail: the historyId each thread had when its row was last read —
    /// a thread whose id has not moved needs no `threads.get` again.
    pub fn thread_history(
        &self,
        account: &str,
    ) -> Result<std::collections::HashMap<String, u64>, String> {
        self.with(|c| {
            let mut st = c.prepare("SELECT thread, history FROM gthreads WHERE account = ?1")?;
            let it = st.query_map([account], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?;
            let mut out = std::collections::HashMap::new();
            for x in it {
                let (t, h) = x?;
                out.insert(t, h.max(0) as u64);
            }
            Ok(out)
        })
    }

    pub fn set_thread_history(
        &self,
        account: &str,
        threads: &[(String, u64)],
    ) -> Result<(), String> {
        self.with(|c| {
            let tx = c.unchecked_transaction()?;
            for (t, h) in threads {
                tx.execute(
                    "INSERT OR REPLACE INTO gthreads(account, thread, history) VALUES (?1, ?2, ?3)",
                    rusqlite::params![account, t, *h as i64],
                )?;
            }
            tx.commit()
        })
    }

    pub fn trust(&self, email: &str) -> Result<(), String> {
        self.with(|c| {
            c.execute(
                "INSERT OR IGNORE INTO trusted(email) VALUES (?1)",
                [email.trim().to_lowercase()],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_cache_folder_and_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("ewe-mail-cache-mode-{}", std::process::id()));
        let dir = root.join("ewe-mail");
        // 0.1.0 left them open to everyone
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let file = dir.join("mail.sqlite");
        std::fs::write(&file, b"").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::remove_file(&file).unwrap();
        let c = Cache::open(&file).unwrap();
        drop(c);
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&file), 0o600);
        for side in ["mail.sqlite-wal", "mail.sqlite-shm"] {
            let f = dir.join(side);
            if f.exists() {
                assert_eq!(mode(&f), 0o600, "{side}");
            }
        }
        // an existing 0644 file is narrowed on the next open
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        drop(Cache::open(&file).unwrap());
        assert_eq!(mode(&file), 0o600);
        let _ = std::fs::remove_dir_all(&root);
    }

    use super::*;

    fn row(account: &str, folder: &str, thread: &str, date: i64) -> Row {
        Row {
            key: format!("{account}|{folder}|{thread}"),
            account: account.into(),
            folder: folder.into(),
            thread: thread.into(),
            subject: "s".into(),
            snippet: "".into(),
            people: vec![],
            count: 1,
            date,
            unread: false,
            starred: false,
            attachments: false,
            ids: vec!["1".into()],
        }
    }

    #[test]
    fn rows_page_newest_first_and_accounts_that_left_are_dropped() {
        let c = Cache::in_memory().unwrap();
        c.keep_accounts(&["a".into(), "b".into()]).unwrap();
        c.replace_rows(
            "a",
            "INBOX",
            &[
                row("a", "INBOX", "t1", 10),
                row("a", "INBOX", "t2", 30),
                row("a", "INBOX", "t3", 20),
            ],
        )
        .unwrap();
        c.replace_rows("b", "INBOX", &[row("b", "INBOX", "t1", 10)])
            .unwrap();
        let rows = c.rows("a", "INBOX", 0, 2).unwrap();
        assert_eq!(
            rows.iter().map(|r| r.thread.as_str()).collect::<Vec<_>>(),
            vec!["t2", "t3"]
        );
        assert_eq!(c.rows("a", "INBOX", 2, 2).unwrap()[0].thread, "t1");
        assert_eq!(c.row_count("a", "INBOX").unwrap(), 3);
        c.keep_accounts(&["a".into()]).unwrap();
        assert_eq!(c.row_count("b", "INBOX").unwrap(), 0);
        assert_eq!(c.row_count("a", "INBOX").unwrap(), 3);
    }

    #[test]
    fn a_first_page_merge_drops_what_left() {
        let c = Cache::in_memory().unwrap();
        c.merge_rows(
            "a",
            "INBOX",
            &[
                row("a", "INBOX", "old", 5),
                row("a", "INBOX", "x", 20),
                row("a", "INBOX", "y", 30),
            ],
            true,
        )
        .unwrap();
        // y was archived; a new z arrived; "old" is older than the page: kept
        c.merge_rows(
            "a",
            "INBOX",
            &[row("a", "INBOX", "z", 40), row("a", "INBOX", "x", 20)],
            true,
        )
        .unwrap();
        let threads: Vec<String> = c
            .rows("a", "INBOX", 0, 10)
            .unwrap()
            .into_iter()
            .map(|r| r.thread)
            .collect();
        assert_eq!(threads, vec!["z", "x", "old"]);
    }

    #[test]
    fn meta_people_trust_and_raw() {
        let c = Cache::in_memory().unwrap();
        let m = MetaRow {
            account: "a".into(),
            folder: "INBOX".into(),
            uid: 7,
            message_id: "<m@x>".into(),
            in_reply_to: "".into(),
            references: vec!["<r@x>".into(), "<q@x>".into()],
            subject: "Hi".into(),
            from: Person::new("Nino", "nino@x.y"),
            date: 1,
            unread: true,
            starred: false,
            has_attachment: true,
            snippet: "hello".into(),
        };
        c.upsert_meta(std::slice::from_ref(&m)).unwrap();
        c.set_meta_flags("a", "INBOX", 7, Some(false), Some(true))
            .unwrap();
        let back = c.meta("a", "INBOX").unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].references, m.references);
        assert!(!back[0].unread && back[0].starred);
        c.delete_meta("a", "INBOX", &[7]).unwrap();
        assert!(c.meta("a", "INBOX").unwrap().is_empty());

        c.saw_people(
            &[
                Person::new("Nino Berað", "nino@x.y"),
                Person::new("", "zed@x.y"),
            ],
            false,
        )
        .unwrap();
        c.saw_people(&[Person::new("", "zed@x.y")], true).unwrap();
        let s = c.suggest("n", 8).unwrap();
        assert_eq!(s, vec![Person::new("Nino Berað", "nino@x.y")]);
        // the one I wrote to ranks first
        let s = c.suggest("x.y", 8).unwrap();
        assert!(
            s.is_empty(),
            "prefix match on the address start, not inside"
        );
        let s = c.suggest("z", 8).unwrap();
        assert_eq!(s[0].email, "zed@x.y");
        assert!(c.suggest("", 8).unwrap().is_empty());

        assert!(!c.trusted("nino@x.y").unwrap());
        c.trust("Nino@x.y").unwrap();
        assert!(c.trusted("nino@x.y").unwrap());

        c.put_raw("a", "INBOX", "7", b"raw bytes").unwrap();
        assert_eq!(c.raw("a", "INBOX", "7").unwrap().unwrap(), b"raw bytes");
        assert!(c.raw("a", "INBOX", "8").unwrap().is_none());

        let st = FolderState {
            account: "a".into(),
            folder: "INBOX".into(),
            uidvalidity: 3,
            highest_uid: 9,
            lowest_uid: 1,
            complete: true,
            history_id: 0,
            page_token: "".into(),
        };
        c.set_state(&st).unwrap();
        assert_eq!(c.state("a", "INBOX").unwrap().unwrap(), st);
        c.clear_folder("a", "INBOX").unwrap();
        assert!(c.state("a", "INBOX").unwrap().is_none());
    }
}
