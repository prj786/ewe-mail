//! `--shot=<scene>`: a scene of `scripts/scenes.md` on the demo back end —
//! the same data and the same steps the reference shooter used on the page
//! (`scripts/mock-shots.sh`), so the two shots can be put side by side.
//! `<scene>-w<W>` is the same scene in a narrower window (the script passes
//! `--shot-width=<W>`).

use ewe::app::Core;
use ewe::iced::Task;

use crate::app::{MailApp, Mark, MenuOpen, Message};
use crate::compose;
use crate::demo::{G, Params, W};

/// What a scene does once the list is there.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Select(Option<String>, String),
    Query(String),
    /// Open a conversation, then (once it is open) the next step.
    Open(String, Option<Box<Step>>),
    Expand(String),
    Details(String),
    Menu(MenuOpen),
    Show(String),
    Archive(String),
    ScrollEnd,
    Hover(String),
    Compose,
    /// A new, empty message with this typed in To (compose-suggest).
    ComposeTyped(String),
    /// The page's `view=compose`: a message to Nino being written.
    ComposeNino,
    /// A formatted message, and whether its link is being asked for.
    ComposeRich(bool),
    /// Two unsent drafts kept from before (`drafts`, `keepdrafts`).
    Drafts,
    Reply(String, compose::Mode),
    Settings,
    Mark(String, Mark),
    /// Ctrl+F, this text typed (the find slice).
    Find(String),
    /// Select in the newest message from the start of one text to the end
    /// of another (their first matches).
    SelectText(String, String),
    /// The pointer on the body's first link, or that link pressed as if its
    /// text named another host (review finding 5).
    Link(LinkShot),
    /// The newest message's body is too big to lay out (a scene can't send
    /// 25 000 elements through the demo cheaply: the state is set).
    TooBig,
}

/// What a link scene does to the body's first link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkShot {
    /// Its address at the reader's bottom left.
    Hover,
    /// The same with a long phishing host: the host whole, the path cut
    /// (re-review 6).
    HoverLong,
    /// "Open this link?" — as if its text said `paypal.com`.
    Ask,
}

/// Do `k` to the first link of body `id` (once it is on screen).
pub fn link(app: &mut MailApp, id: &str, k: LinkShot) {
    let Some(b) = app.bodies.get_mut(id) else {
        return;
    };
    let Some(l) = b.links.iter().min_by(|a, b| a.y.total_cmp(&b.y)).cloned() else {
        return;
    };
    match k {
        LinkShot::Hover => {
            b.hover = Some(l.href.clone());
            b.hover_text = Some(l.text.clone());
        }
        LinkShot::HoverLong => {
            b.hover = Some(
                "https://woolweekly.example.secure-login.account-verify.billing-update.evil.example/issue-42/read?utm_source=newsletter&utm_medium=email&utm_campaign=december".into(),
            );
            b.hover_text = Some(l.text.clone());
        }
        LinkShot::Ask => {
            let goes = url::Url::parse(&l.href)
                .ok()
                .and_then(|u| {
                    u.host_str()
                        .map(|h| h.trim_start_matches("www.").to_string())
                })
                .unwrap_or_default();
            app.link_ask = Some(crate::app::LinkAsk {
                href: l.href,
                said: "paypal.com".into(),
                goes,
            });
        }
    }
}

/// The scene's name without its `-w<W>` size.
pub fn base(scene: &str) -> &str {
    if let Some((b, w)) = scene.rsplit_once("-w")
        && !w.is_empty()
        && w.chars().all(|c| c.is_ascii_digit())
    {
        return b;
    }
    scene
}

fn key(account: &str, folder: &str, thread: &str) -> String {
    format!("{account}|{folder}|{thread}")
}

fn gmail(thread: &str) -> String {
    key(G, "INBOX", thread)
}

/// The mock's switches for a scene (scenes.md's "mock" column).
pub fn params(scene: &str) -> Params {
    let mut p = Params::default();
    match base(scene) {
        "starting" => p.slow = Some("accounts".into()),
        "failed" => p.accounts_fail = Some("The mail tools didn’t answer.".into()),
        "empty" => p.scene = "empty".into(),
        "empty-nosync" => {
            p.scene = "empty".into();
            p.no_sync = true;
        }
        "one" => p.scene = "one".into(),
        "scope" => p.scene = "scope".into(),
        "offline" | "thread-error" => p.scene = "offline".into(),
        "auth" => p.work_state = Some(("auth".into(), String::new())),
        "error-account" => {
            p.work_state = Some((
                "error".into(),
                "imap.lomidze.studio isn’t answering.".into(),
            ))
        }
        "list-loading" => p.slow = Some("conversations".into()),
        "folders-loading" => p.slow = Some("folders".into()),
        "inbox-empty" => p.no_rows = true,
        "thread-loading" => p.slow = Some("thread".into()),
        // Settings' account states (no 0.1.0 reference: looked at by hand)
        "settings-scope" => p.scene = "scope".into(),
        "settings-auth" => p.work_state = Some(("auth".into(), String::new())),
        "settings-nosync" => p.no_sync = true,
        _ => {}
    }
    p
}

/// The scene's steps (none: the start as it is).
pub fn step(scene: &str) -> Option<Step> {
    let open = |t: &str, then: Option<Step>| Some(Step::Open(gmail(t), then.map(Box::new)));
    match base(scene) {
        "folder" => Some(Step::Select(Some(W.into()), "INBOX".into())),
        "folder-labels" => Some(Step::Select(Some(G.into()), "Label_12".into())),
        "folder-empty" => Some(Step::Select(Some(G.into()), "DRAFT".into())),
        "search" => Some(Step::Query("dinner".into())),
        "search-none" => Some(Step::Query("zzzz".into())),
        "more" => Some(Step::ScrollEnd),
        "row-hover" => Some(Step::Hover(key(W, "INBOX", "w-invoice"))),
        "thread" | "thread-loading" => open("t-dinner", None),
        "thread-expanded" => open("t-dinner", Some(Step::Expand("101".into()))),
        "thread-details" => open("t-dinner", Some(Step::Details("103".into()))),
        "thread-menu" => open("t-dinner", Some(Step::Menu(MenuOpen::Thread))),
        "message-menu" => open(
            "t-dinner",
            Some(Step::Menu(MenuOpen::Message("103".into()))),
        ),
        "html" | "thread-error" => open("t-wool", None),
        "html-pictures" => open("t-wool", Some(Step::Show("104".into()))),
        "html-receipt" => open("t-order", None),
        "html-flight" => open("t-flight", None),
        "plain-long" => open("t-long", None),
        "attachments" => open("t-lake", None),
        "georgian" => open("t-mariam", None),
        "link-plain" => open("t-gh", None),
        "toast-archived" => Some(Step::Archive(gmail("t-dinner"))),
        "compose" => Some(Step::ComposeNino),
        "compose-rich" => Some(Step::ComposeRich(false)),
        "compose-link" => Some(Step::ComposeRich(true)),
        "compose-suggest" => Some(Step::ComposeTyped("ni".into())),
        "drafts" => Some(Step::Drafts),
        "reply" => open(
            "t-dinner",
            Some(Step::Reply("103".into(), compose::Mode::Reply)),
        ),
        "replyall" => open(
            "t-dinner",
            Some(Step::Reply("103".into(), compose::Mode::ReplyAll)),
        ),
        "forward" => open(
            "t-dinner",
            Some(Step::Reply("103".into(), compose::Mode::Forward)),
        ),
        "settings" | "settings-scope" | "settings-auth" | "settings-nosync" => Some(Step::Settings),
        // the find slice (new: 0.1.0 had no find bar; its selection was WebKit's)
        "find-html" => open("t-wool", Some(Step::Find("omalo".into()))),
        "find-none" => open("t-wool", Some(Step::Find("zzzz".into()))),
        "find-plain" => open("t-long", Some(Step::Find("corner".into()))),
        // the first match below the fold: scrolled to, its tiles painted
        "find-scroll" => open("t-wool", Some(Step::Find("unsubscribe".into()))),
        "select-html" => open(
            "t-order",
            Some(Step::SelectText("Chikhirtma".into(), "6.50".into())),
        ),
        "select-plain" => open(
            "t-long",
            Some(Step::SelectText("Yes — thyme".into(), "takes over.".into())),
        ),
        // the review's finding 5 (new: 0.1.0 showed no address, asked nothing)
        "link-hover" => open("t-wool", Some(Step::Link(LinkShot::Hover))),
        "link-ask" => open("t-wool", Some(Step::Link(LinkShot::Ask))),
        // re-review 6: a long host is never cut, only its path
        "link-hover-long" => open("t-wool", Some(Step::Link(LinkShot::HoverLong))),
        // a body too big to lay out: its text and a note
        "html-too-big" => Some(Step::Open(
            key(W, "Newsletters", "w-heavy"),
            Some(Box::new(Step::TooBig)),
        )),
        // measuring: a heavy newsletter (not in the reference set)
        "heavy" => Some(Step::Open(key(W, "Newsletters", "w-heavy"), None)),
        "heavy-pictures" => Some(Step::Open(
            key(W, "Newsletters", "w-heavy"),
            Some(Box::new(Step::Show("177".into()))),
        )),
        _ => None,
    }
}

/// Take a step.
pub fn run(app: &mut MailApp, core: &Core, step: Step) -> Task<Message> {
    let _ = core;
    match step {
        Step::Select(a, f) => app.select(a, f),
        Step::Query(q) => {
            app.query = q;
            app.load_rows(false)
        }
        Step::Open(key, then) => {
            app.pending_shot = then.map(|b| *b);
            app.open_row(&key)
        }
        Step::Expand(id) => Task::done(Message::Expand(id)),
        Step::Details(id) => Task::done(Message::Details(id)),
        Step::Menu(m) => Task::done(Message::Menu(Some(m))),
        Step::Show(id) => Task::done(Message::Show(id)),
        Step::Archive(key) => Task::done(Message::Move(key, "archive".into(), String::new())),
        Step::ScrollEnd => {
            let last = app.rows.len();
            ewe::widget::virtual_list::scroll_to(crate::view::list::LIST, last)
        }
        Step::Hover(key) => {
            app.shot_hover = Some(key);
            Task::none()
        }
        Step::Compose => Task::done(Message::Compose(compose::Msg::New)),
        Step::ComposeNino => {
            // devmock.js: startCompose({ to: [NINO], subject: "Saturday", text })
            let ask = mail_core::launch::Launch::Compose {
                to: vec!["Nino Abashidze <nino@example.org>".into()],
                cc: vec![],
                bcc: vec![],
                subject: "Saturday".into(),
                body: "Nino,\n\nAre you around on Saturday? Dato has the boat from nine.\n\n"
                    .into(),
            };
            Task::done(Message::Compose(compose::Msg::Launch(ask)))
        }
        Step::ComposeRich(asking) => {
            let text = "Nino, the plan for Saturday, all of it in one place:\n\n\
                        • the boat from nine, Dato has the keys\n\
                        • bread, cheese and the good Saperavi\n\
                        • something warm, it gets cold on the water\n\n\
                        1. Meet at the pier\n2. Coffee\n\nსად შევხვდეთ?\n";
            let mut marks = mail_core::rich::Marks::default();
            let mut on = |words: &str, f: &dyn Fn(&mut mail_core::rich::Style)| {
                if let Some(at) = text.find(words) {
                    marks.set(at..at + words.len(), f);
                }
            };
            on("Saturday", &|s| s.bold = true);
            on("the good Saperavi", &|s| s.italic = true);
            on("something warm", &|s| (s.bold, s.italic) = (true, true));
            on("the pier", &|s| {
                s.link = Some("https://example.org/pier".into())
            });
            on("შევხვდეთ", &|s| s.bold = true);
            app.compose.drafts = vec![compose::Saved {
                id: "d-shot-rich".into(),
                mode: compose::Mode::New,
                account: G.into(),
                to: vec![mail_core::types::Person {
                    name: "Nino Abashidze".into(),
                    email: "nino@example.org".into(),
                }],
                cc: vec![],
                bcc: vec![],
                subject: "Saturday".into(),
                text: text.into(),
                marks,
                reply: None,
                forward: false,
                attachments: vec![],
                saved: crate::demo::NOW,
            }];
            let m = |m| Task::done(Message::Compose(m));
            let open = m(compose::Msg::Continue("d-shot-rich".into()));
            if asking {
                open.chain(m(compose::Msg::Link(compose::LinkMsg::Ask)))
            } else {
                open
            }
        }
        Step::ComposeTyped(q) => {
            let new = Task::done(Message::Compose(compose::Msg::New));
            let typed = Task::done(Message::Compose(compose::Msg::Field(
                compose::Which::To,
                compose::FieldMsg::Input(q.as_str().into()),
            )));
            new.chain(typed)
        }
        Step::Drafts => {
            // scenes.md: d-shot-1 (10:05 today) and d-shot-2 (18:40 yesterday)
            let person = |n: &str, e: &str| mail_core::types::Person {
                name: n.into(),
                email: e.into(),
            };
            let draft =
                |id: &str, account: &str, to, subject: &str, text: &str, saved| compose::Saved {
                    id: id.into(),
                    mode: compose::Mode::New,
                    account: account.into(),
                    to: vec![to],
                    cc: vec![],
                    bcc: vec![],
                    subject: subject.into(),
                    text: text.into(),
                    marks: Default::default(),
                    reply: None,
                    forward: false,
                    attachments: vec![],
                    saved,
                };
            const MIN: i64 = 60_000;
            app.compose.drafts = vec![
                draft(
                    "d-shot-1",
                    G,
                    person("Nino Abashidze", "nino@example.org"),
                    "Saturday",
                    "Nino,\n\nAre you around on Saturday? Dato has the boat from nine.\n\n",
                    crate::demo::NOW - 25 * MIN,
                ),
                draft(
                    "d-shot-2",
                    W,
                    person("Salome Kiknadze", "salome@lomidze.studio"),
                    "Studio key",
                    "Salome, I left the key with Giorgi.\n\nAna",
                    crate::demo::NOW - (15 * 60 + 50) * MIN,
                ),
            ];
            Task::none()
        }
        Step::Reply(id, mode) => Task::done(Message::Compose(compose::Msg::Reply(id, mode))),
        Step::Settings => Task::done(Message::ToggleSettings),
        Step::Mark(key, m) => Task::done(Message::MarkRow(key, m)),
        Step::Find(q) => Task::batch([
            Task::done(Message::Find(crate::find::Msg::Open)),
            Task::done(Message::Find(crate::find::Msg::Query(q.into()))),
        ]),
        Step::Link(k) => {
            app.shot_link = Some(k);
            Task::none()
        }
        Step::TooBig => {
            if let Some(id) = app
                .open
                .as_ref()
                .and_then(|o| o.messages.last())
                .map(|m| m.id.clone())
            {
                app.bodies
                    .entry(id)
                    .or_default()
                    .fail(crate::body::Why::TooBig);
            }
            Task::none()
        }
        Step::SelectText(from, to) => {
            let Some(id) = app
                .open
                .as_ref()
                .and_then(|o| o.messages.last())
                .map(|m| m.id.clone())
            else {
                return Task::none();
            };
            Task::done(Message::Find(crate::find::Msg::SelectText(
                id,
                (from.into(), 0),
                (to.into(), 0),
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_scenes_are_their_base_scene() {
        assert_eq!(base("thread-w900"), "thread");
        assert_eq!(base("html-w700"), "html");
        assert_eq!(base("row-hover"), "row-hover");
        assert_eq!(base("thread-w"), "thread-w");
        assert_eq!(params("thread-error-w560").scene, "offline");
        assert!(matches!(
            step("thread-details"),
            Some(Step::Open(_, Some(_)))
        ));
    }
}
