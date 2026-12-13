//! Threads for IMAP (docs/PLAN.md §4.4): a folder's messages grouped by
//! their Message-ID / In-Reply-To / References, with a subject fallback. A
//! simplified JWZ: every id a message names (its own and its ancestors) is
//! joined into one set, so two replies to a message that lives elsewhere
//! (the one I sent, in Sent) still meet in one thread. The thread key is the
//! root id of the chain — the first reference of the oldest message, or its
//! own id — so it stays the same as the thread grows. Pure functions.

use std::collections::HashMap;

/// What the list fetch knows about one message.
#[derive(Clone, PartialEq, Eq)]
pub struct Meta {
    pub uid: u32,
    pub message_id: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub subject: String,
    /// ms since the epoch
    pub date: i64,
}

impl std::fmt::Debug for Meta {
    // what the mail says (people, subject, text) stays out of `{:?}`
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Meta")
            .field("uid", &self.uid)
            .field("date", &self.date)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub key: String,
    /// oldest first
    pub uids: Vec<u32>,
}

const SUBJECT_WINDOW_MS: i64 = 30 * 24 * 3600 * 1000;

/// The id a message is known by in the folder.
fn own_id(m: &Meta) -> String {
    if m.message_id.is_empty() {
        format!("uid:{}", m.uid)
    } else {
        m.message_id.clone()
    }
}

/// The ids a message names as its ancestors, nearest last, deduplicated.
fn ancestors(m: &Meta) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for r in m.references.iter().chain(std::iter::once(&m.in_reply_to)) {
        let r = r.trim();
        if !r.is_empty() && r != m.message_id && !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// "Re: Fwd: AW: [list] Hello" → "hello". Also tells whether a reply or
/// forward prefix was there, which is what makes a subject join safe.
pub fn normalise_subject(s: &str) -> (String, bool) {
    let mut t = s.trim();
    let mut was_reply = false;
    loop {
        let lower = t.to_ascii_lowercase();
        let mut stripped = false;
        for p in [
            "re:", "fwd:", "fw:", "aw:", "wg:", "sv:", "vs:", "antw:", "tr:",
        ] {
            if lower.starts_with(p) {
                t = t[p.len()..].trim_start();
                was_reply = true;
                stripped = true;
                break;
            }
        }
        if !stripped && t.starts_with('[') {
            if let Some(end) = t.find(']') {
                t = t[end + 1..].trim_start();
                stripped = true;
            }
        }
        if !stripped {
            // "Re[2]:" and "RE (2):" style counters
            if lower.starts_with("re[") || lower.starts_with("re (") {
                if let Some(end) = t.find(':') {
                    t = t[end + 1..].trim_start();
                    was_reply = true;
                    continue;
                }
            }
            break;
        }
    }
    let norm: String = t
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    (norm, was_reply)
}

struct Sets {
    parent: Vec<usize>,
}

impl Sets {
    fn new(n: usize) -> Sets {
        Sets {
            parent: (0..n).collect(),
        }
    }
    fn find(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }
    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

/// Group a folder's messages into threads, newest thread first.
pub fn thread(metas: &[Meta]) -> Vec<Thread> {
    // every id (present or only referenced) gets a slot in the union-find
    let mut slot: HashMap<String, usize> = HashMap::new();
    let mut ids_of: Vec<Vec<usize>> = Vec::with_capacity(metas.len());
    let mut next = 0usize;
    let mut slot_for = |id: &str, next: &mut usize| -> usize {
        *slot.entry(id.to_string()).or_insert_with(|| {
            let s = *next;
            *next += 1;
            s
        })
    };
    for m in metas {
        let mut mine = vec![slot_for(&own_id(m), &mut next)];
        for a in ancestors(m) {
            mine.push(slot_for(a, &mut next));
        }
        ids_of.push(mine);
    }
    let mut sets = Sets::new(next);
    for mine in &ids_of {
        for s in &mine[1..] {
            sets.union(mine[0], *s);
        }
    }

    // the subject fallback: an orphan (no ancestors) joins a group with the
    // same normalised subject when one side was a reply and they are within
    // 30 days — JWZ's rule, so two unrelated "Weekly digest" mails stay apart
    let subjects: Vec<(String, bool)> = metas
        .iter()
        .map(|m| normalise_subject(&m.subject))
        .collect();
    for (i, m) in metas.iter().enumerate() {
        if ids_of[i].len() > 1 || subjects[i].0.is_empty() {
            continue;
        }
        let mut best: Option<(usize, i64)> = None;
        for (j, other) in metas.iter().enumerate() {
            if i == j || subjects[j].0 != subjects[i].0 {
                continue;
            }
            if !(subjects[i].1 || subjects[j].1) {
                continue;
            }
            let gap = (m.date - other.date).abs();
            if gap <= SUBJECT_WINDOW_MS && best.is_none_or(|(_, g)| gap < g) {
                best = Some((j, gap));
            }
        }
        if let Some((j, _)) = best {
            sets.union(ids_of[j][0], ids_of[i][0]);
        }
    }

    // collect, oldest first inside a thread, the key from the oldest member
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, mine) in ids_of.iter().enumerate() {
        groups.entry(sets.find(mine[0])).or_default().push(i);
    }
    let mut out: Vec<Thread> = groups
        .into_values()
        .map(|mut members| {
            members.sort_by_key(|&i| (metas[i].date, metas[i].uid));
            let oldest = &metas[members[0]];
            let key = oldest
                .references
                .iter()
                .map(|r| r.trim())
                .find(|r| !r.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if oldest.in_reply_to.trim().is_empty() {
                        own_id(oldest)
                    } else {
                        oldest.in_reply_to.trim().to_string()
                    }
                });
            Thread {
                key,
                uids: members.iter().map(|&i| metas[i].uid).collect(),
            }
        })
        .collect();
    out.sort_by_key(|t| {
        let newest = t
            .uids
            .iter()
            .filter_map(|u| metas.iter().find(|m| m.uid == *u))
            .map(|m| m.date)
            .max()
            .unwrap_or(0);
        std::cmp::Reverse((newest, *t.uids.last().unwrap_or(&0)))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(uid: u32, id: &str, refs: &[&str], subject: &str, day: i64) -> Meta {
        Meta {
            uid,
            message_id: id.to_string(),
            in_reply_to: refs.last().map(|s| s.to_string()).unwrap_or_default(),
            references: refs.iter().map(|s| s.to_string()).collect(),
            subject: subject.to_string(),
            date: day * 24 * 3600 * 1000,
        }
    }

    #[test]
    fn replies_join_their_root_and_the_key_is_the_root() {
        let t = thread(&[
            m(1, "<a@x>", &[], "Dinner", 1),
            m(2, "<b@x>", &["<a@x>"], "Re: Dinner", 2),
            m(3, "<c@x>", &["<a@x>", "<b@x>"], "Re: Dinner", 3),
            m(4, "<d@x>", &[], "Unrelated", 2),
        ]);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].key, "<a@x>");
        assert_eq!(t[0].uids, vec![1, 2, 3]);
        assert_eq!(t[1].key, "<d@x>");
    }

    #[test]
    fn two_replies_to_a_message_that_lives_elsewhere_meet() {
        // I wrote <root> (it is in Sent); two people answered
        let t = thread(&[
            m(10, "<p@x>", &["<root@me>"], "Re: Plan", 5),
            m(11, "<q@x>", &["<root@me>"], "Re: Plan", 6),
        ]);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].key, "<root@me>");
        assert_eq!(t[0].uids, vec![10, 11]);
    }

    #[test]
    fn a_message_without_an_id_is_keyed_by_uid() {
        let t = thread(&[m(7, "", &[], "Hello", 1)]);
        assert_eq!(t[0].key, "uid:7");
    }

    #[test]
    fn subject_join_needs_a_reply_prefix_and_thirty_days() {
        let t = thread(&[
            m(1, "<a@x>", &[], "Invoice", 1),
            m(2, "<b@y>", &[], "RE: invoice", 3), // lost its References
            m(3, "<c@z>", &[], "Re: Invoice", 60), // too late
            m(4, "<d@w>", &[], "Weekly digest", 1),
            m(5, "<e@w>", &[], "Weekly digest", 8), // no reply prefix: stays apart
        ]);
        let find = |uid: u32| t.iter().find(|t| t.uids.contains(&uid)).unwrap();
        assert_eq!(find(1).uids, vec![1, 2]);
        assert_eq!(find(3).uids, vec![3]);
        assert_ne!(find(4).key, find(5).key);
    }

    #[test]
    fn newest_thread_first() {
        let t = thread(&[
            m(1, "<a@x>", &[], "Old", 1),
            m(2, "<b@x>", &[], "New", 9),
            m(3, "<c@x>", &["<a@x>"], "Re: Old", 10),
        ]);
        assert_eq!(t[0].key, "<a@x>");
        assert_eq!(t[1].key, "<b@x>");
    }

    #[test]
    fn subjects_normalise() {
        assert_eq!(
            normalise_subject("Re: Fwd:  Hello   world"),
            ("hello world".into(), true)
        );
        assert_eq!(
            normalise_subject("[ewe-dev] AW: Patch"),
            ("patch".into(), true)
        );
        assert_eq!(normalise_subject("Re[2]: Patch"), ("patch".into(), true));
        assert_eq!(normalise_subject("Plain"), ("plain".into(), false));
    }
}
