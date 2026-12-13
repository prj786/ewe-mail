//! A launch, as the window acts on it. The flags are 0.1.0's contract
//! (docs/MAIL-LIBEWE.md, "The contract inventory"):
//!
//! - `mailto:…` (any argument) or `--compose [mailto:…]`: a new message;
//! - `--open <account> <folder> <id>`: that message's conversation (the Mail
//!   plugin's rows and notifications);
//! - `--inbox [--limit N]`, `--status`, `--version`: one JSON line, no window
//!   (`main` answers them before the runtime starts, so a running window
//!   never swallows them);
//!
//! plus the shot flags: `--shot=<scene>` (a scene of `scripts/scenes.md` on
//! the demo back end), `--shot-width=` / `--shot-height=` (the root laid out
//! at that size inside cage's output), and `--demo[=<query>]` (UI work on the
//! dev mock's mail: devmock.js' query, `live` for mail that arrives).

use ewe::app::Args;
use ewe::iced::Size;
use mail_core::launch::Launch as Ask;

/// What a launch asks for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Launch {
    /// A new message or a message to open (mail_core's parse, as 0.1.0).
    pub ask: Option<Ask>,
    /// `--shot=<scene>`.
    pub shot: Option<String>,
    /// `--demo` / `--demo=<query>`: the dev mock's answers.
    pub demo: Option<String>,
    /// The root's size for a shot.
    pub shot_size: Option<Size>,
}

impl Launch {
    pub fn parse(args: &Args) -> Launch {
        let num = |f: &str| {
            args.value(f)
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| *v > 0.0)
        };
        let shot_size = match (num("--shot-width"), num("--shot-height")) {
            (None, None) => None,
            (w, h) => Some(Size::new(
                w.unwrap_or(f32::INFINITY),
                h.unwrap_or(f32::INFINITY),
            )),
        };
        // `--demo` alone takes no value (a `mailto:` after it is a launch's)
        let demo = args
            .raw
            .iter()
            .find_map(|a| a.strip_prefix("--demo=").map(str::to_string))
            .or_else(|| args.has("--demo").then(String::new));
        // the window's own flags are not a launch's arguments
        let raw: Vec<String> = args
            .raw
            .iter()
            .filter(|a| !a.starts_with("--shot") && !a.starts_with("--demo"))
            .cloned()
            .collect();
        Launch {
            ask: mail_core::launch::parse(&raw),
            shot: args.value("--shot").map(String::from),
            demo,
            shot_size,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn launch(raw: &[&str]) -> Launch {
        Launch::parse(&Args::parse(
            raw.iter().map(|s| s.to_string()).collect(),
            PathBuf::from("/home/a"),
        ))
    }

    #[test]
    fn the_flags_of_0_1_0_and_the_shot_flags() {
        assert_eq!(
            launch(&["--open", "imap:me@example.org", "INBOX", "103"]).ask,
            Some(Ask::Open {
                account: "imap:me@example.org".into(),
                folder: "INBOX".into(),
                id: "103".into()
            })
        );
        assert!(matches!(
            launch(&["mailto:nino@example.org?subject=Hi"]).ask,
            Some(Ask::Compose { .. })
        ));
        assert!(matches!(
            launch(&["--compose"]).ask,
            Some(Ask::Compose { .. })
        ));
        assert_eq!(launch(&[]).ask, None);
        let l = launch(&["--shot=thread", "--shot-width=900"]);
        assert_eq!(l.shot.as_deref(), Some("thread"));
        assert_eq!(l.shot_size, Some(Size::new(900.0, f32::INFINITY)));
        assert_eq!(launch(&["--demo"]).demo.as_deref(), Some(""));
        assert_eq!(
            launch(&["--demo=scene=one"]).demo.as_deref(),
            Some("scene=one")
        );
    }
}
