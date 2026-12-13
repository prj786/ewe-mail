//! The page's pure helpers (`src/lib/mail.js`) in Rust: people, names, the
//! avatar's letters, sizes, search highlighting, links in text, `mailto:`.
//! No toolkit, no locale (the dates the window shows are the app's: ICU, as
//! the page's `Intl` was). `tests/mail.test.js`'s cases are the tests here.

use crate::types::Person;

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
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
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
    }
}
