//! What a launch asks for: a new message (`mailto:` or `--compose`) or one
//! message to open (`--open <account> <folder> <id>`, the plugin's rows).
//! The window takes it with `take_launch` (docs/PLAN.md §3, "Launch").

use serde::Serialize;

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Launch {
    Compose {
        to: Vec<String>,
        cc: Vec<String>,
        bcc: Vec<String>,
        subject: String,
        body: String,
    },
    Open {
        account: String,
        folder: String,
        id: String,
    },
}

impl std::fmt::Debug for Launch {
    // a mailto: link's addresses, subject and body stay out of `{:?}`
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Launch::Compose { to, cc, bcc, .. } => {
                write!(f, "Compose({} + {} + {})", to.len(), cc.len(), bcc.len())
            }
            Launch::Open { folder, id, .. } => write!(f, "Open({folder}, {id})"),
        }
    }
}

/// The longest value a launch may carry: a mailto: link is someone else's
/// text (a web page's link), so nothing in it is taken without a limit.
const MAX_FIELD: usize = 16 * 1024;
const MAX_ADDRESSES: usize = 100;

pub fn parse(args: &[String]) -> Option<Launch> {
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        if a == "--open" {
            let account = it.next()?.clone();
            let folder = it.next()?.clone();
            let id = it.next()?.clone();
            if [&account, &folder, &id]
                .iter()
                .any(|s| s.is_empty() || s.len() > 1024 || s.chars().any(char::is_control))
            {
                return None;
            }
            return Some(Launch::Open {
                account,
                folder,
                id,
            });
        }
        if a == "--compose" {
            if let Some(next) = it.peek() {
                if next.to_ascii_lowercase().starts_with("mailto:") {
                    return Some(mailto(next));
                }
            }
            return Some(empty_compose());
        }
        if a.to_ascii_lowercase().starts_with("mailto:") {
            return Some(mailto(a));
        }
    }
    None
}

fn empty_compose() -> Launch {
    Launch::Compose {
        to: vec![],
        cc: vec![],
        bcc: vec![],
        subject: String::new(),
        body: String::new(),
    }
}

/// RFC 6068: `mailto:a@x,b@y?subject=…&cc=…&bcc=…&body=…` (also `to=`).
pub fn mailto(url: &str) -> Launch {
    let rest = &url["mailto:".len()..];
    let (path, query) = match rest.split_once('?') {
        Some((p, q)) => (p, q),
        None => (rest, ""),
    };
    let mut to = addresses(&decode(path));
    let (mut cc, mut bcc) = (vec![], vec![]);
    let (mut subject, mut body) = (String::new(), String::new());
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let v = decode(v);
        match k.to_ascii_lowercase().as_str() {
            "to" => to.extend(addresses(&v)),
            "cc" => cc.extend(addresses(&v)),
            "bcc" => bcc.extend(addresses(&v)),
            "subject" => subject = one_line(&v),
            "body" => body = clip(&v.replace("\r\n", "\n")),
            _ => {}
        }
    }
    to.truncate(MAX_ADDRESSES);
    cc.truncate(MAX_ADDRESSES);
    bcc.truncate(MAX_ADDRESSES);
    Launch::Compose {
        to,
        cc,
        bcc,
        subject,
        body,
    }
}

fn addresses(s: &str) -> Vec<String> {
    s.split(',')
        .map(|a| one_line(a.trim()))
        .filter(|a| !a.is_empty() && a.contains('@'))
        .collect()
}

fn one_line(s: &str) -> String {
    clip(&s.replace(['\r', '\n'], " ")).trim().to_string()
}

fn clip(s: &str) -> String {
    let s: String = s
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    if s.len() <= MAX_FIELD {
        return s;
    }
    let mut end = MAX_FIELD;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// Percent-decoding (a `+` stays a `+`: mailto is not a form).
fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(h) = bytes
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(h);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_mailto_link_becomes_a_new_message() {
        let l = parse(&args(&[
            "mailto:nino@example.org,gio@example.org?subject=Hello%20there&cc=a@b.c&body=Line%201%0D%0ALine%202",
        ]));
        assert_eq!(
            l,
            Some(Launch::Compose {
                to: vec!["nino@example.org".into(), "gio@example.org".into()],
                cc: vec!["a@b.c".into()],
                bcc: vec![],
                subject: "Hello there".into(),
                body: "Line 1\nLine 2".into(),
            })
        );
    }

    #[test]
    fn compose_with_and_without_a_link() {
        assert_eq!(parse(&args(&["--compose"])), Some(empty_compose()));
        match parse(&args(&["--compose", "MAILTO:x@y.z"])) {
            Some(Launch::Compose { to, .. }) => assert_eq!(to, vec!["x@y.z".to_string()]),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_subject_is_one_line_and_junk_is_dropped() {
        match mailto("mailto:?to=not-an-address,ok@x.y&subject=a%0Ab&x-evil=1") {
            Launch::Compose { to, subject, .. } => {
                assert_eq!(to, vec!["ok@x.y".to_string()]);
                assert_eq!(subject, "a b");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn open_takes_three_clean_arguments() {
        assert_eq!(
            parse(&args(&["--open", "imap:me@example.org", "INBOX", "103"])),
            Some(Launch::Open {
                account: "imap:me@example.org".into(),
                folder: "INBOX".into(),
                id: "103".into()
            })
        );
        assert_eq!(parse(&args(&["--open", "a", "b"])), None);
        assert_eq!(parse(&args(&["--open", "a", "b\n", "c"])), None);
        assert_eq!(parse(&args(&[])), None);
    }
}
