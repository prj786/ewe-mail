//! The page's pure helpers (`src/lib/mail.js`) in Rust: people, names, the
//! avatar's letters, sizes, search highlighting, links in text, `mailto:`,
//! and what writing a message needs — Re:/Fwd: subjects, the quote of a
//! reply or a forward, who a reply goes to, the signature once.
//! No toolkit, no locale (the dates the window shows are the app's: ICU, as
//! the page's `Intl` was; a quote's date is always the page's en-GB one).
//! `tests/mail.test.js`'s cases are the tests here.

use crate::types::{Message, Person};

// ── people ──────────────────────────────────────────────────────────────

/// Lower-cased, trimmed: what two spellings of one address share.
pub fn email_key(email: &str) -> String {
    email.trim().to_lowercase()
}

pub fn same_email(a: &str, b: &str) -> bool {
    let k = email_key(a);
    !k.is_empty() && k == email_key(b)
}

pub fn is_mine(email: &str, mine: &[String]) -> bool {
    mine.iter().any(|m| same_email(m, email))
}

/// The name, else the address.
pub fn full_name(p: &Person) -> String {
    let n = p.name.trim();
    if n.is_empty() {
        p.email.clone()
    } else {
        n.to_string()
    }
}

/// The word a person goes by: their first name, else the part before the @.
pub fn short_name(p: &Person) -> String {
    let n = p.name.trim();
    if let Some(first) = n.split_whitespace().next() {
        return first.to_string();
    }
    match p.email.split('@').next() {
        Some(local) if !local.is_empty() => local.to_string(),
        _ => p.email.clone(),
    }
}

/// "Name <email>" (the address alone without a name).
pub fn format_person(p: &Person) -> String {
    let name = p.name.trim();
    if name.is_empty() {
        return p.email.clone();
    }
    let safe = if name.chars().any(|c| ",;<>\"()".contains(c)) {
        format!("\"{}\"", name.replace('"', "\\\""))
    } else {
        name.to_string()
    };
    format!("{safe} <{}>", p.email)
}

/// The line of names on a list row: who wrote, newest first, "me" for my own
/// addresses, never twice: "Nino, Dato, me". Alone it is the full name.
pub fn people_line(people: &[Person], mine: &[String]) -> String {
    const MAX: usize = 3;
    if people.len() == 1 {
        let p = &people[0];
        return if is_mine(&p.email, mine) {
            "me".into()
        } else {
            full_name(p)
        };
    }
    let mut names: Vec<String> = Vec::new();
    for p in people {
        let n = if is_mine(&p.email, mine) {
            "me".to_string()
        } else {
            short_name(p)
        };
        if !names.contains(&n) {
            names.push(n);
        }
    }
    if names.len() <= MAX {
        return names.join(", ");
    }
    format!("{} +{}", names[..MAX].join(", "), names.len() - MAX)
}

fn georgian(c: char) -> bool {
    ('\u{10D0}'..='\u{10FF}').contains(&c) || ('\u{1C90}'..='\u{1CBF}').contains(&c)
}

fn upper(c: char) -> String {
    c.to_uppercase().collect()
}

/// The letters an avatar shows: the first letter of the first two words.
/// Never uppercased by force for Georgian (Mkhedruli would become Mtavruli).
/// An address has one letter.
pub fn initials(name: &str, email: &str) -> String {
    let n = name.trim();
    if n.is_empty() {
        return match email.trim().chars().next() {
            Some(c) if c.is_alphabetic() => upper(c),
            _ => String::new(),
        };
    }
    n.split_whitespace()
        .filter(|w| w.chars().any(char::is_alphabetic))
        .take(2)
        .filter_map(|w| w.chars().find(|c| c.is_alphabetic()))
        .map(|c| if georgian(c) { c.to_string() } else { upper(c) })
        .collect()
}

// ── sizes and files ─────────────────────────────────────────────────────

/// 123456 → "123 KB"; one decimal under 10: "2.1 MB" (the Writing guide).
pub fn file_size(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0usize;
    v /= 1000.0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    let s = if v < 10.0 {
        // toFixed(1) without a trailing ".0" (JavaScript rounds the exact value)
        let t = format!("{:.1}", v);
        t.strip_suffix(".0").map(str::to_string).unwrap_or(t)
    } else {
        format!("{}", v.round() as u64)
    };
    format!("{s} {}", UNITS[i])
}

/// Which Lucide glyph says this attachment: "image", "file-text" or "file".
pub fn file_icon(mime: &str, name: &str) -> &'static str {
    let m = mime.to_lowercase();
    let n = name.to_lowercase();
    if m.starts_with("image/") {
        "image"
    } else if m == "application/pdf" || n.ends_with(".pdf") || m.starts_with("text/") {
        "file-text"
    } else {
        "file"
    }
}

/// A message's text as one line, at most `max` characters (a collapsed
/// message's glance, a row's snippet).
pub fn glance(text: &str, max: usize) -> String {
    // word by word, stopping at `max`: a folded message's line is drawn on
    // every frame, and its text may be megabytes
    let mut out = String::new();
    let mut n = 0;
    for (i, word) in text.split_whitespace().enumerate() {
        for c in (i > 0).then_some(' ').into_iter().chain(word.chars()) {
            if n == max {
                return out;
            }
            out.push(c);
            n += 1;
        }
    }
    out
}

// ── search ──────────────────────────────────────────────────────────────

/// One piece of a highlighted text.
#[derive(Clone, PartialEq, Eq)]
pub struct Lit {
    pub text: String,
    pub hit: bool,
}

impl std::fmt::Debug for Lit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Lit({}, {})", self.text.chars().count(), self.hit)
    }
}

fn eq_ci(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// The length in bytes of `word` matched case-insensitively at the start of
/// `s`, if it is there.
fn match_at(s: &str, word: &str) -> Option<usize> {
    let mut it = s.char_indices();
    let mut end = 0;
    for w in word.chars() {
        let (i, c) = it.next()?;
        if !eq_ci(c, w) {
            return None;
        }
        end = i + c.len_utf8();
    }
    Some(end)
}

/// The query's words lit in `text`, case-insensitively (the first word
/// that matches at a place wins, as the page's alternation did).
pub fn highlight(text: &str, query: &str) -> Vec<Lit> {
    let words: Vec<&str> = query.split_whitespace().collect();
    if text.is_empty() {
        return Vec::new();
    }
    if words.is_empty() {
        return vec![Lit {
            text: text.to_string(),
            hit: false,
        }];
    }
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if let Some(n) = words.iter().find_map(|w| match_at(rest, w)) {
            if !plain.is_empty() {
                out.push(Lit {
                    text: std::mem::take(&mut plain),
                    hit: false,
                });
            }
            out.push(Lit {
                text: rest[..n].to_string(),
                hit: true,
            });
            i += n;
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        plain.push(c);
        i += c.len_utf8();
    }
    if !plain.is_empty() {
        out.push(Lit {
            text: plain,
            hit: false,
        });
    }
    out
}

// ── links ───────────────────────────────────────────────────────────────

/// One piece of a text: words, or a web link in it.
#[derive(Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub url: Option<String>,
}

impl std::fmt::Debug for Piece {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Piece({}, link: {})",
            self.text.chars().count(),
            self.url.is_some()
        )
    }
}

/// Web links in plain text become links, nothing else does. A link's
/// trailing punctuation stays text ("see https://x.org/a." → the link
/// without the full stop).
pub fn linkify(text: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut last = 0;
    let mut i = 0;
    let lower = text.to_ascii_lowercase();
    while i < text.len() {
        let at = &lower[i..];
        let scheme = if at.starts_with("https://") {
            8
        } else if at.starts_with("http://") {
            7
        } else {
            let c = text[i..].chars().next().map_or(1, char::len_utf8);
            i += c;
            continue;
        };
        let body_end = text[i + scheme..]
            .find(|c: char| c.is_whitespace() || "<>\"'".contains(c))
            .map_or(text.len(), |n| i + scheme + n);
        if body_end == i + scheme {
            i += scheme;
            continue;
        }
        let mut url = &text[i..body_end];
        url = url.trim_end_matches(|c: char| ".,;:!?)]}".contains(c));
        if url.len() <= scheme {
            i = body_end;
            continue;
        }
        if i > last {
            out.push(Piece {
                text: text[last..i].to_string(),
                url: None,
            });
        }
        out.push(Piece {
            text: url.to_string(),
            url: Some(url.to_string()),
        });
        last = i + url.len();
        i = last;
    }
    if last < text.len() {
        out.push(Piece {
            text: text[last..].to_string(),
            url: None,
        });
    }
    out
}

/// A link the window may open in the browser: http(s), one line, no spaces,
/// at most 2048 bytes (the engine's `open_link` rule).
pub fn web_link_ok(url: &str) -> bool {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    u.len() <= 2048
        && !u.chars().any(|c| c.is_control() || c.is_whitespace())
        && (lower.starts_with("http://") || lower.starts_with("https://"))
}

// ── subjects ────────────────────────────────────────────────────────────

/// `^\s*((re|aw|sv|antw|ref|fwd?|fw|wg|tr|vs)\s*(\[\d+\])?\s*:\s*)+`, case
/// insensitive: the length of one such prefix at the start of `s`.
fn prefix_len(s: &str) -> Option<usize> {
    const WORDS: [&str; 10] = [
        "re", "aw", "sv", "antw", "ref", "fwd", "fw", "wg", "tr", "vs",
    ];
    let b = s.as_bytes();
    for w in WORDS {
        let n = w.len();
        if b.len() < n || !b[..n].eq_ignore_ascii_case(w.as_bytes()) {
            continue;
        }
        let mut i = n;
        let skip_ws = |mut i: usize| {
            while i < b.len() && (b[i] as char).is_ascii_whitespace() {
                i += 1;
            }
            i
        };
        i = skip_ws(i);
        if i < b.len() && b[i] == b'[' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < b.len() && b[j] == b']' {
                i = j + 1;
            }
        }
        i = skip_ws(i);
        if i < b.len() && b[i] == b':' {
            return Some(skip_ws(i + 1));
        }
    }
    None
}

/// "Re: Re: Fwd: Dinner" → "Dinner".
pub fn strip_prefixes(subject: &str) -> String {
    let lead = subject.len() - subject.trim_start().len();
    let mut rest = &subject[lead..];
    let mut any = false;
    while let Some(n) = prefix_len(rest) {
        rest = &rest[n..];
        any = true;
    }
    if any {
        rest.trim().to_string()
    } else {
        subject.trim().to_string()
    }
}

/// A subject that never piles up: "Re: Dinner", whatever it was before.
pub fn reply_subject(subject: &str) -> String {
    let base = strip_prefixes(subject);
    if base.is_empty() {
        "Re:".into()
    } else {
        format!("Re: {base}")
    }
}

/// "Fwd: Dinner", whatever it was before.
pub fn forward_subject(subject: &str) -> String {
    let base = strip_prefixes(subject);
    if base.is_empty() {
        "Fwd:".into()
    } else {
        format!("Fwd: {base}")
    }
}

// ── quoting ─────────────────────────────────────────────────────────────

/// (year, month 1–12, day) of a day counted from 1970-01-01.
fn civil(days: i64) -> (i64, usize, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m as usize, d)
}

/// "Thu, 27 Nov 2026 at 14:20" — the date in a quote's header, as the page's
/// `quoteDate` wrote it (always en-GB: the page never passed a locale), at
/// `offset_secs` from UTC (the person's zone at that moment).
pub fn quote_date(ms: i64, offset_secs: i32) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sept", "Oct", "Nov", "Dec",
    ];
    let secs = ms.div_euclid(1000) + i64::from(offset_secs);
    let days = secs.div_euclid(86_400);
    let of_day = secs.rem_euclid(86_400);
    let (y, m, d) = civil(days);
    // 1970-01-01 was a Thursday
    let wd = (days + 4).rem_euclid(7) as usize;
    format!(
        "{}, {d} {} {y} at {:02}:{:02}",
        DAYS[wd],
        MONTHS[m - 1],
        of_day / 3600,
        of_day % 3600 / 60
    )
}

fn unix_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Every line of the text behind "> " (">" again in front of a quoted one).
pub fn quote_lines(text: &str) -> String {
    unix_lines(text)
        .trim_end()
        .split('\n')
        .map(|l| {
            if l.starts_with('>') {
                format!(">{l}")
            } else {
                format!("> {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The body of a reply: two empty lines to write in, then the quote.
pub fn reply_body(m: &Message, offset_secs: i32) -> String {
    let mut who = full_name(&m.from);
    if who.is_empty() {
        who = "they".into();
    }
    format!(
        "\n\nOn {}, {who} wrote:\n{}",
        quote_date(m.date, offset_secs),
        quote_lines(&m.text)
    )
}

/// The body of a forward: a header block over the message as it was.
pub fn forward_body(m: &Message, offset_secs: i32) -> String {
    let line = |k: &str, v: String| {
        if v.is_empty() {
            String::new()
        } else {
            format!("{k}: {v}\n")
        }
    };
    let list = |people: &[Person]| {
        people
            .iter()
            .map(format_person)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let head = format!(
        "---------- Forwarded message ----------\n{}{}{}{}{}",
        line("From", format_person(&m.from)),
        line("Date", quote_date(m.date, offset_secs)),
        line("Subject", m.subject.clone()),
        line("To", list(&m.to)),
        line("Cc", list(&m.cc)),
    );
    format!("\n\n{head}\n{}\n", unix_lines(&m.text).trim_end())
}

// ── who a reply goes to ─────────────────────────────────────────────────

/// People without duplicates (by address) and without my own addresses.
pub fn dedupe(people: &[Person], mine: &[String]) -> Vec<Person> {
    let mut out: Vec<Person> = Vec::new();
    for p in people {
        if p.email.is_empty()
            || is_mine(&p.email, mine)
            || out.iter().any(|q| same_email(&q.email, &p.email))
        {
            continue;
        }
        out.push(Person {
            name: p.name.clone(),
            email: p.email.clone(),
        });
    }
    out
}

/// Reply: to Reply-To, else From; a message I sent myself goes back to its
/// To. (To, Cc.)
pub fn reply_recipients(m: &Message, mine: &[String]) -> (Vec<Person>, Vec<Person>) {
    if !m.from.email.is_empty() && is_mine(&m.from.email, mine) {
        return (dedupe(&m.to, mine), vec![]);
    }
    let target = if m.reply_to.is_empty() {
        std::slice::from_ref(&m.from)
    } else {
        &m.reply_to[..]
    };
    (dedupe(target, mine), vec![])
}

/// Reply all: the sender (or Reply-To) plus everyone in To, minus my own
/// addresses, no duplicates; Cc keeps its people, minus mine and anyone in
/// To. A note to myself still goes to me. (To, Cc.)
pub fn reply_all_recipients(m: &Message, mine: &[String]) -> (Vec<Person>, Vec<Person>) {
    let mut all: Vec<Person> = if m.reply_to.is_empty() {
        vec![m.from.clone()]
    } else {
        m.reply_to.clone()
    };
    all.extend(m.to.iter().cloned());
    let mut to = dedupe(&all, mine);
    if to.is_empty() {
        to = dedupe(&m.to, &[]);
    }
    let cc = dedupe(&m.cc, mine)
        .into_iter()
        .filter(|p| !to.iter().any(|q| same_email(&q.email, &p.email)))
        .collect();
    (to, cc)
}

// ── the signature ───────────────────────────────────────────────────────

const SIG_SEP: &str = "\n\n-- \n";

/// Where `\n\nOn … wrote:\n` starts (the `…` one line, not empty).
fn reply_quote_at(text: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = text[from..].find("\n\nOn ").map(|i| i + from) {
        let rest = &text[i + 5..];
        if let Some(nl) = rest.find('\n') {
            let line = &rest[..nl];
            if line.len() > " wrote:".len() && line.ends_with(" wrote:") {
                return Some(i);
            }
        }
        from = i + 1;
    }
    None
}

/// Where `\n\n-----… <words> -----…\n` starts: five dashes or more, then
/// ` Forwarded message ` and five dashes or more (`words` `None`: any line of
/// five dashes or more, the page's looser test in Compose.svelte).
fn forward_quote_at(text: &str, words: Option<&str>) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = text[from..].find("\n\n-----").map(|i| i + from) {
        let rest = &text[i + 2..];
        let dashes = rest.len() - rest.trim_start_matches('-').len();
        let after = &rest[dashes..];
        match words {
            None => return Some(i),
            Some(w) => {
                if let Some(tail) = after.strip_prefix(w) {
                    let more = tail.len() - tail.trim_start_matches('-').len();
                    if more >= 5 && tail[more..].starts_with('\n') {
                        return Some(i);
                    }
                }
            }
        }
        from = i + 1;
    }
    None
}

/// Where the quote of a reply or a forward starts in a text, if it has one.
fn quote_at(text: &str) -> Option<usize> {
    match (
        reply_quote_at(text),
        forward_quote_at(text, Some(" Forwarded message ")),
    ) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The signature under the text, once: a text that already carries it is
/// left; a reply puts it between what I write and the quote.
pub fn with_signature(text: &str, signature: &str) -> String {
    let sig = signature.trim_end();
    if sig.is_empty() {
        return text.to_string();
    }
    let block = format!("{SIG_SEP}{sig}");
    if text.contains(&block) {
        return text.to_string();
    }
    if let Some(q) = quote_at(text) {
        return format!("{}{block}{}", &text[..q], &text[q..]);
    }
    format!("{}{block}", text.trim_end())
}

/// The From account changed: its signature replaces the old one (or is
/// added); an unknown old signature is left alone.
pub fn swap_signature(text: &str, old: &str, new: &str) -> String {
    let (old, new) = (old.trim_end(), new.trim_end());
    let block = format!("{SIG_SEP}{old}");
    if !old.is_empty() && text.contains(&block) {
        let to = if new.is_empty() {
            String::new()
        } else {
            format!("{SIG_SEP}{new}")
        };
        return text.replacen(&block, &to, 1);
    }
    with_signature(text, new)
}

/// What the person typed: the text without the signature and the quoted
/// message (the page's `typed`: is this reply worth keeping as a draft?).
pub fn typed_part(text: &str) -> String {
    let mut t = text;
    if let Some(i) = t.find(SIG_SEP) {
        t = &t[..i];
    }
    if let Some(i) = reply_quote_at(t) {
        t = &t[..i];
    }
    if let Some(i) = forward_quote_at(t, Some(" Forwarded message ")) {
        t = &t[..i];
    }
    t.trim().to_string()
}

/// Did the person write anything (Compose.svelte's `saidSomething`: as
/// [`typed_part`], but any line of five dashes ends it)?
pub fn said_something(text: &str) -> bool {
    let mut t = text;
    if let Some(i) = t.find(SIG_SEP) {
        t = &t[..i];
    }
    if let Some(i) = reply_quote_at(t) {
        t = &t[..i];
    }
    if let Some(i) = forward_quote_at(t, None) {
        t = &t[..i];
    }
    !t.trim().is_empty()
}

// ── addresses ───────────────────────────────────────────────────────────

fn email_like(s: &str) -> Option<(usize, usize)> {
    // [^\s<>,;"()]+@[^\s<>,;"()]+\.[^\s<>,;"()]+ — the first such run
    let stop = |c: char| c.is_whitespace() || "<>,;\"()".contains(c);
    let mut start = 0;
    for (i, c) in s.char_indices() {
        if stop(c) {
            start = i + c.len_utf8();
            continue;
        }
        if c == '@' {
            let end = s[i..].find(stop).map_or(s.len(), |n| i + n);
            let local = &s[start..i];
            let domain = &s[i + 1..end];
            if !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
            {
                return Some((start, end));
            }
        }
    }
    None
}

/// "Nino Abashidze <nino@example.org>" · "nino@example.org" ·
/// "\"Abashidze, Nino\" <nino@example.org>" → a person; `None` when there is
/// no address in it.
pub fn parse_address(s: &str) -> Option<Person> {
    let raw = s.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.ends_with('>') {
        if let Some(open) = raw.rfind('<') {
            let email = raw[open + 1..raw.len() - 1].trim();
            let (a, b) = email_like(email)?;
            if a != 0 || b != email.len() {
                return None;
            }
            let mut name = raw[..open].trim().to_string();
            if name.len() >= 2
                && ((name.starts_with('"') && name.ends_with('"'))
                    || (name.starts_with('\'') && name.ends_with('\'')))
            {
                name = name[1..name.len() - 1].trim().to_string();
            }
            return Some(Person {
                name: name.replace("\\\"", "\""),
                email: email.to_string(),
            });
        }
    }
    let (a, b) = email_like(raw)?;
    let email = raw[a..b].to_string();
    let name = raw
        .find('(')
        .and_then(|o| {
            raw[o + 1..]
                .find(')')
                .map(|c| raw[o + 1..o + 1 + c].trim().to_string())
        })
        .unwrap_or_default();
    Some(Person { name, email })
}

/// A typed line of recipients → people. Commas and semicolons separate
/// (except inside quotes); a run of bare addresses separated by spaces too.
pub fn parse_addresses(s: &str) -> Vec<Person> {
    let mut out: Vec<Person> = Vec::new();
    let mut buf = String::new();
    let mut quoted = false;
    let flush = |buf: &mut String, out: &mut Vec<Person>| {
        if let Some(p) = parse_address(buf) {
            if !out.iter().any(|q| same_email(&q.email, &p.email)) {
                out.push(p);
            }
        }
        buf.clear();
    };
    let complete = |b: &str| {
        let t = b.trim_end();
        (t.ends_with('>') && t.rfind('<').is_some_and(|o| t[o..].contains('@')))
            || (email_like(b).is_some() && !b.contains('<'))
    };
    for ch in s.chars() {
        if ch == '"' {
            quoted = !quoted;
        }
        let separates =
            ch == ',' || ch == ';' || ch == '\n' || (ch.is_whitespace() && complete(&buf));
        if !quoted && separates {
            flush(&mut buf, &mut out);
        } else {
            buf.push(ch);
        }
    }
    flush(&mut buf, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, email: &str) -> Person {
        Person {
            name: name.into(),
            email: email.into(),
        }
    }

    #[test]
    fn people_lines_as_the_page_wrote_them() {
        let me = vec!["ana@example.org".to_string()];
        let nino = p("Nino Abashidze", "nino@example.org");
        let dato = p("Dato Gelashvili", "dato@example.org");
        let ana = p("Ana", "ANA@example.org");
        let list = p("The List", "list@example.org");
        assert_eq!(
            people_line(std::slice::from_ref(&nino), &me),
            "Nino Abashidze"
        );
        assert_eq!(people_line(std::slice::from_ref(&ana), &me), "me");
        assert_eq!(
            people_line(&[nino.clone(), dato.clone(), ana.clone()], &me),
            "Nino, Dato, me"
        );
        assert_eq!(
            people_line(&[nino.clone(), p("", "x@y.org")], &me),
            "Nino, x"
        );
        assert_eq!(
            people_line(&[nino, dato, list, ana, p("Luka", "l@e.org")], &me),
            "Nino, Dato, The +2"
        );
        assert_eq!(short_name(&p("", "salome@l.studio")), "salome");
    }

    #[test]
    fn initials_never_uppercase_georgian() {
        assert_eq!(initials("nino abashidze", ""), "NA");
        assert_eq!(initials("Giorgi", ""), "G");
        assert_eq!(initials("მარიამ კაპანაძე", ""), "მკ");
        assert_eq!(initials("", "dato@example.org"), "D");
        assert_eq!(initials("", ""), "");
        assert_eq!(initials("The Wool Weekly", ""), "TW");
    }

    #[test]
    fn file_sizes_read_like_the_writing_guide() {
        assert_eq!(file_size(512), "512 B");
        assert_eq!(file_size(84213), "84 KB");
        assert_eq!(file_size(2_100_000), "2.1 MB");
        assert_eq!(file_size(3_412_000), "3.4 MB");
        assert_eq!(file_size(412_000_000_000), "412 GB");
        assert_eq!(file_size(5_210_000), "5.2 MB");
        assert_eq!(file_icon("image/jpeg", ""), "image");
        assert_eq!(file_icon("", "a.pdf"), "file-text");
        assert_eq!(file_icon("application/zip", "a.zip"), "file");
    }

    #[test]
    fn search_highlighting_lights_every_word_case_insensitively() {
        let h = highlight("Dinner on Friday", "fri");
        assert_eq!(
            h,
            vec![
                Lit {
                    text: "Dinner on ".into(),
                    hit: false
                },
                Lit {
                    text: "Fri".into(),
                    hit: true
                },
                Lit {
                    text: "day".into(),
                    hit: false
                }
            ]
        );
        let h = highlight("a b a", "a");
        assert_eq!(h.iter().filter(|l| l.hit).count(), 2);
        assert_eq!(
            highlight("Dinner", ""),
            vec![Lit {
                text: "Dinner".into(),
                hit: false
            }]
        );
        assert!(highlight("", "x").is_empty());
        assert_eq!(
            highlight("a.b", "."),
            vec![
                Lit {
                    text: "a".into(),
                    hit: false
                },
                Lit {
                    text: ".".into(),
                    hit: true
                },
                Lit {
                    text: "b".into(),
                    hit: false
                }
            ]
        );
        assert_eq!(
            highlight("ნინო და დათო", "და")[1],
            Lit {
                text: "და".into(),
                hit: true
            }
        );
    }

    #[test]
    fn links_in_text_and_nothing_else() {
        assert_eq!(
            linkify("see https://example.org/a. ok"),
            vec![
                Piece {
                    text: "see ".into(),
                    url: None
                },
                Piece {
                    text: "https://example.org/a".into(),
                    url: Some("https://example.org/a".into())
                },
                Piece {
                    text: ". ok".into(),
                    url: None
                }
            ]
        );
        assert_eq!(
            linkify("plain"),
            vec![Piece {
                text: "plain".into(),
                url: None
            }]
        );
        assert_eq!(
            linkify("ftp://x.org javascript:alert(1)")
                .iter()
                .filter(|p| p.url.is_some())
                .count(),
            0
        );
        assert!(web_link_ok("https://woolweekly.example/issue/42"));
        assert!(!web_link_ok("javascript:alert(1)"));
        assert!(!web_link_ok("https://x.org/a b"));
        assert!(!web_link_ok("file:///etc/passwd"));
    }

    #[test]
    fn addresses_as_typed() {
        assert_eq!(
            parse_address("Nino Abashidze <nino@example.org>"),
            Some(p("Nino Abashidze", "nino@example.org"))
        );
        assert_eq!(
            parse_address("\"Abashidze, Nino\" <nino@example.org>"),
            Some(p("Abashidze, Nino", "nino@example.org"))
        );
        assert_eq!(
            parse_address("nino@example.org (Nino)"),
            Some(p("Nino", "nino@example.org"))
        );
        assert_eq!(parse_address("not an address"), None);
        let list = parse_addresses("nino@example.org, Dato <dato@example.org>; nino@EXAMPLE.org");
        assert_eq!(list.len(), 2);
        assert_eq!(
            format_person(&p("Abashidze, Nino", "n@e.org")),
            "\"Abashidze, Nino\" <n@e.org>"
        );
        assert_eq!(glance("  a\n\n b  c ", 4), "a b ");
        assert_eq!(glance("  a\n\n b  c ", 5), "a b c");
        assert_eq!(glance("  a\n\n b  c ", 9), "a b c");
        assert_eq!(glance("ქართული ენა", 9), "ქართული ე");
        assert_eq!(glance("", 3), "");
        assert_eq!(glance("word", 0), "");
        // megabytes in, only the first words read
        let big = "word ".repeat(2_000_000);
        assert_eq!(glance(&big, 9), "word word");
    }

    // ── writing (tests/mail.test.js) ────────────────────────────────────

    #[test]
    fn re_and_fwd_never_pile_up() {
        assert_eq!(strip_prefixes("Re: Re: RE: Dinner"), "Dinner");
        assert_eq!(strip_prefixes("Fwd: FW: Fw: AW: Dinner"), "Dinner");
        assert_eq!(strip_prefixes("Re[2]: Dinner"), "Dinner");
        assert_eq!(reply_subject("Dinner on Friday"), "Re: Dinner on Friday");
        assert_eq!(
            reply_subject("Re: Dinner on Friday"),
            "Re: Dinner on Friday"
        );
        assert_eq!(reply_subject("Fwd: Dinner"), "Re: Dinner");
        assert_eq!(forward_subject("Re: Dinner"), "Fwd: Dinner");
        assert_eq!(forward_subject("Fwd: Dinner"), "Fwd: Dinner");
        assert_eq!(reply_subject(""), "Re:");
        assert_eq!(forward_subject("  "), "Fwd:");
        assert_eq!(strip_prefixes("Reply to this"), "Reply to this");
        assert_eq!(strip_prefixes("Resume"), "Resume");
        assert_eq!(strip_prefixes("  Re :  Dinner "), "Dinner");
        assert_eq!(strip_prefixes("Re: ბათუმიდან"), "ბათუმიდან");
    }

    fn me() -> Person {
        p("Ana Beridze", "ana@example.org")
    }
    fn nino() -> Person {
        p("Nino Abashidze", "nino@example.org")
    }
    fn dato() -> Person {
        p("Dato Gelashvili", "dato@example.org")
    }
    fn the_list() -> Person {
        p("The List", "list@example.org")
    }
    fn mine() -> Vec<String> {
        vec!["ana@example.org".into(), "Ana.Beridze@gmail.com".into()]
    }

    /// The test's message: Thu 26 Nov 2026 14:20 (UTC here; the zone is the
    /// caller's offset).
    fn msg() -> Message {
        Message {
            account: "imap:ana@example.org".into(),
            folder: "INBOX".into(),
            id: "1".into(),
            thread: "t".into(),
            message_id: String::new(),
            in_reply_to: String::new(),
            references: vec![],
            from: nino(),
            to: vec![me(), dato()],
            cc: vec![the_list(), p("Dato again", "DATO@example.org")],
            bcc: vec![],
            reply_to: vec![],
            subject: "Dinner on Friday".into(),
            date: 1_795_702_800_000,
            unread: false,
            starred: false,
            text: "Are we still on?\n> an old quote\nSee you.\n\n".into(),
            html: None,
            remote: false,
            trusted: false,
            attachments: vec![],
            unsubscribe: String::new(),
        }
    }

    #[test]
    fn a_quote_dates_as_the_page_did() {
        assert_eq!(
            quote_date(1_795_702_800_000, 0),
            "Thu, 26 Nov 2026 at 14:20"
        );
        // Tbilisi: four hours on, past midnight
        assert_eq!(
            quote_date(1_795_702_800_000 + 10 * 3_600_000, 4 * 3600),
            "Fri, 27 Nov 2026 at 04:20"
        );
        // en-GB says "Sept"; hours and minutes always two digits
        assert_eq!(
            quote_date(1_788_426_300_000, 0),
            "Thu, 3 Sept 2026 at 09:05"
        );
        assert_eq!(quote_date(0, 0), "Thu, 1 Jan 1970 at 00:00");
    }

    #[test]
    fn a_reply_quotes_with_the_header_and_lines() {
        let body = reply_body(&msg(), 0);
        assert!(
            body.starts_with("\n\nOn Thu, 26 Nov 2026 at 14:20, Nino Abashidze wrote:\n"),
            "{body:?}"
        );
        assert!(body.ends_with("> Are we still on?\n>> an old quote\n> See you."));
        assert_eq!(quote_lines("a\r\nb"), "> a\n> b");
        assert_eq!(quote_lines(""), "> ");
        let mut nobody = msg();
        nobody.from = Person::default();
        assert!(reply_body(&nobody, 0).contains(", they wrote:\n"));
    }

    #[test]
    fn a_forward_carries_a_header_block() {
        let body = forward_body(&msg(), 0);
        assert!(body.starts_with("\n\n---------- Forwarded message ----------\n"));
        assert!(body.contains("From: Nino Abashidze <nino@example.org>\n"));
        assert!(body.contains("Date: Thu, 26 Nov 2026 at 14:20\n"));
        assert!(body.contains("Subject: Dinner on Friday\n"));
        assert!(body
            .contains("To: Ana Beridze <ana@example.org>, Dato Gelashvili <dato@example.org>\n"));
        assert!(body.contains("Cc: The List <list@example.org>, Dato again <DATO@example.org>\n"));
        assert!(body.ends_with("\nAre we still on?\n> an old quote\nSee you.\n"));
        let mut bare = msg();
        bare.cc.clear();
        assert!(
            !forward_body(&bare, 0).contains("Cc:"),
            "an empty line is left out"
        );
    }

    #[test]
    fn reply_goes_to_the_sender_or_reply_to_and_my_own_mail_to_its_to() {
        assert_eq!(reply_recipients(&msg(), &mine()), (vec![nino()], vec![]));
        let mut list = msg();
        list.reply_to = vec![the_list()];
        assert_eq!(reply_recipients(&list, &mine()), (vec![the_list()], vec![]));
        let mut own = msg();
        own.from = me();
        own.to = vec![nino(), dato()];
        assert_eq!(
            reply_recipients(&own, &mine()),
            (vec![nino(), dato()], vec![])
        );
    }

    #[test]
    fn reply_all_has_no_me_no_duplicates_and_cc_minus_to() {
        let emails = |l: &[Person]| l.iter().map(|x| x.email.clone()).collect::<Vec<_>>();
        let (to, cc) = reply_all_recipients(&msg(), &mine());
        assert_eq!(emails(&to), ["nino@example.org", "dato@example.org"]);
        assert_eq!(emails(&cc), ["list@example.org"]);
        let mut list = msg();
        list.reply_to = vec![the_list()];
        let (to, cc) = reply_all_recipients(&list, &mine());
        assert_eq!(emails(&to), ["list@example.org", "dato@example.org"]);
        assert!(cc.is_empty());
        // a note to myself still has someone to go to
        let mut note = msg();
        note.from = me();
        note.to = vec![me()];
        note.cc.clear();
        let (to, _) = reply_all_recipients(&note, &mine());
        assert_eq!(emails(&to), ["ana@example.org"]);
        assert_eq!(
            dedupe(&[nino(), p("N", "NINO@example.org"), me()], &mine()),
            vec![nino()]
        );
    }

    #[test]
    fn the_signature_is_added_once_above_the_quote() {
        assert_eq!(
            with_signature("Hello", "Ana\nStudio"),
            "Hello\n\n-- \nAna\nStudio"
        );
        assert_eq!(
            with_signature("Hello\n\n-- \nAna\nStudio", "Ana\nStudio"),
            "Hello\n\n-- \nAna\nStudio"
        );
        assert_eq!(with_signature("Hello", ""), "Hello");
        let reply = with_signature("\n\nOn Thu, Nino wrote:\n> hi", "Ana");
        assert_eq!(reply, "\n\n-- \nAna\n\nOn Thu, Nino wrote:\n> hi");
        assert_eq!(with_signature(&reply, "Ana"), reply);
        let fwd = with_signature(
            "\n\n---------- Forwarded message ----------\nFrom: x\n\nbody\n",
            "Ana",
        );
        assert!(fwd.starts_with("\n\n-- \nAna\n\n---------- Forwarded"));
        // trailing space of a signature goes; the text's own trailing space too
        assert_eq!(with_signature("Hi \n\n", "Ana\n"), "Hi\n\n-- \nAna");
    }

    #[test]
    fn changing_the_account_swaps_the_signature() {
        assert_eq!(
            swap_signature("Hi\n\n-- \nWork", "Work", "Home"),
            "Hi\n\n-- \nHome"
        );
        assert_eq!(swap_signature("Hi\n\n-- \nWork", "Work", ""), "Hi");
        assert_eq!(swap_signature("Hi", "", "Home"), "Hi\n\n-- \nHome");
        // an unknown old signature is left alone; the new one is added
        assert_eq!(
            swap_signature("Hi\n\n-- \nMine", "Other", "Home"),
            "Hi\n\n-- \nMine\n\n-- \nHome"
        );
    }

    #[test]
    fn what_was_typed_is_the_text_without_signature_and_quote() {
        let reply = format!("Yes!{}", reply_body(&msg(), 0));
        assert_eq!(typed_part(&reply), "Yes!");
        assert_eq!(typed_part(&reply_body(&msg(), 0)), "");
        assert_eq!(
            typed_part(&with_signature(&reply_body(&msg(), 0), "Ana")),
            ""
        );
        assert_eq!(typed_part(&forward_body(&msg(), 0)), "");
        assert_eq!(typed_part("  Hi\n\n-- \nAna"), "Hi");
        assert!(!said_something(&forward_body(&msg(), 0)));
        assert!(!said_something("\n\n-------- anything"));
        assert!(said_something(&reply));
    }
}
