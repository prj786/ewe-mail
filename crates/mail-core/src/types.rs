//! The shapes the window sees (docs/PLAN.md §3.1), as Rust structs. They
//! serialise to exactly those JSON objects; the field names are the contract.
//!
//! What a message says — its people, subject, text, HTML, file names — never
//! shows in `{:?}` (a log line, a panic, a UI toolkit's message trace): the
//! `Debug` of these types prints sizes and flags only.

use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Person {
    pub name: String,
    pub email: String,
}

impl Person {
    pub fn new(name: &str, email: &str) -> Person {
        Person {
            name: name.trim().to_string(),
            email: email.trim().to_lowercase(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub kind: String,
    pub email: String,
    pub name: String,
    pub state: String,
    pub message: String,
    pub can_send: bool,
    pub unread: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub account: String,
    pub id: String,
    pub name: String,
    pub role: String,
    pub unread: i64,
    pub total: i64,
    pub depth: i64,
}

/// The order roles are shown in (§3.2 `folders`).
pub const ROLE_ORDER: [&str; 9] = [
    "inbox",
    "starred",
    "sent",
    "drafts",
    "archive",
    "all",
    "spam",
    "trash",
    "important",
];

pub fn role_rank(role: &str) -> usize {
    ROLE_ORDER
        .iter()
        .position(|r| *r == role)
        .unwrap_or(ROLE_ORDER.len())
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub key: String,
    pub account: String,
    pub folder: String,
    pub thread: String,
    pub subject: String,
    pub snippet: String,
    pub people: Vec<Person>,
    pub count: i64,
    pub date: i64,
    pub unread: bool,
    pub starred: bool,
    pub attachments: bool,
    pub ids: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentInfo {
    pub index: usize,
    pub name: String,
    pub mime: String,
    pub size: usize,
    pub inline: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub account: String,
    pub folder: String,
    pub id: String,
    pub thread: String,
    pub message_id: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub from: Person,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub bcc: Vec<Person>,
    pub reply_to: Vec<Person>,
    pub subject: String,
    pub date: i64,
    pub unread: bool,
    pub starred: bool,
    pub text: String,
    pub html: Option<String>,
    pub remote: bool,
    /// the sender is one `trust_sender` recorded: pictures load without
    /// asking (`remote` keeps its meaning)
    pub trusted: bool,
    pub attachments: Vec<AttachmentInfo>,
    pub unsubscribe: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyRef {
    pub account: String,
    pub folder: String,
    pub id: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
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
    /// The same message formatted (`rich::to_html`); empty: plain text only.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub html: String,
    #[serde(default)]
    pub reply: Option<ReplyRef>,
    #[serde(default)]
    pub forward: bool,
    #[serde(default)]
    pub attachments: Vec<String>,
}

// ── Debug: flags and sizes, never what the mail says ───────────────────

impl std::fmt::Debug for Person {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Person(..)")
    }
}

impl std::fmt::Debug for Row {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Row")
            .field("folder", &self.folder)
            .field("count", &self.count)
            .field("unread", &self.unread)
            .field("starred", &self.starred)
            .field("attachments", &self.attachments)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for AttachmentInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttachmentInfo")
            .field("index", &self.index)
            .field("size", &self.size)
            .field("inline", &self.inline)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Message")
            .field("folder", &self.folder)
            .field("id", &self.id)
            .field("unread", &self.unread)
            .field("starred", &self.starred)
            .field("text_len", &self.text.len())
            .field("html", &self.html.as_ref().map(String::len))
            .field("remote", &self.remote)
            .field("attachments", &self.attachments.len())
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Draft")
            .field("to", &self.to.len())
            .field("cc", &self.cc.len())
            .field("bcc", &self.bcc.len())
            .field("text_len", &self.text.len())
            .field("html_len", &self.html.len())
            .field("reply", &self.reply.is_some())
            .field("forward", &self.forward)
            .field("attachments", &self.attachments.len())
            .finish_non_exhaustive()
    }
}

/// A folder is named by the window either by its id or by a role.
pub fn is_role(s: &str) -> bool {
    ROLE_ORDER.contains(&s)
}

/// An IMAP UID as the window hands it back: digits only (§4.6).
pub fn imap_id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 10 && s.bytes().all(|b| b.is_ascii_digit())
}

/// A Gmail message or thread id: `[0-9a-f]{1,32}` (§4.6).
pub fn gmail_id_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// An IMAP mailbox name as the window hands it back: printable, no quotes
/// or control characters, so it can be quoted into a command.
pub fn imap_folder_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !s.chars().any(|c| c.is_control() || c == '"' || c == '\\')
}

/// A Gmail label id: letters, digits, `_`, `-`, `/` (`Label_12`, `INBOX`,
/// `CATEGORY_PROMOTIONS`).
pub fn gmail_label_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_checked_before_they_reach_a_server() {
        assert!(imap_id_ok("101"));
        assert!(!imap_id_ok(""));
        assert!(!imap_id_ok("1:*"));
        assert!(!imap_id_ok("10 FLAGS"));
        assert!(!imap_id_ok("12345678901"));
        assert!(gmail_id_ok("18c2f3a9b0e1d4f5"));
        assert!(!gmail_id_ok("18C2F3"));
        assert!(!gmail_id_ok("x"));
        assert!(!gmail_id_ok(&"a".repeat(33)));
        assert!(imap_folder_ok("INBOX"));
        assert!(imap_folder_ok("Lists/ewe"));
        assert!(!imap_folder_ok("INBOX\" (FLAGS)"));
        assert!(!imap_folder_ok("a\r\nb"));
        assert!(gmail_label_ok("Label_12"));
        assert!(gmail_label_ok("CATEGORY_UPDATES"));
        assert!(!gmail_label_ok("a b"));
    }

    #[test]
    fn roles_sort_in_the_contract_order() {
        assert!(role_rank("inbox") < role_rank("sent"));
        assert!(role_rank("trash") < role_rank("important"));
        assert_eq!(role_rank(""), ROLE_ORDER.len());
        assert!(is_role("archive") && !is_role("INBOX"));
    }
}

#[cfg(test)]
mod debug_tests {
    use super::*;

    #[test]
    fn debug_shows_no_people_subject_or_text() {
        let p = Person::new("Nino Abashidze", "nino@example.org");
        let m = Message {
            account: "imap:me@example.org".into(),
            folder: "INBOX".into(),
            id: "7".into(),
            thread: "<root@x>".into(),
            message_id: "<m@x>".into(),
            in_reply_to: String::new(),
            references: vec![],
            from: p.clone(),
            to: vec![p.clone()],
            cc: vec![],
            bcc: vec![],
            reply_to: vec![],
            subject: "Dinner on Friday".into(),
            date: 1,
            unread: true,
            starred: false,
            text: "the table by the window".into(),
            html: Some("<p>secret words</p>".into()),
            remote: true,
            trusted: false,
            attachments: vec![AttachmentInfo {
                index: 0,
                name: "invoice-48213.pdf".into(),
                mime: "application/pdf".into(),
                size: 9,
                inline: false,
            }],
            unsubscribe: "https://example.org/u?ana".into(),
        };
        let all = format!("{m:?} {p:?} {:?}", m.attachments);
        for secret in [
            "Nino", "nino@", "Dinner", "table", "secret", "invoice", "u?ana",
        ] {
            assert!(!all.contains(secret), "{secret} leaked: {all}");
        }
    }
}
