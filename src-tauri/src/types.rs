//! The shapes the window sees (docs/PLAN.md §3.1), as Rust structs. They
//! serialise to exactly those JSON objects; the field names are the contract.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentInfo {
    pub index: usize,
    pub name: String,
    pub mime: String,
    pub size: usize,
    pub inline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default)]
    pub reply: Option<ReplyRef>,
    #[serde(default)]
    pub forward: bool,
    #[serde(default)]
    pub attachments: Vec<String>,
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
