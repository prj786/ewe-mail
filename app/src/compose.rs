//! Writing mail — **phase 2** (docs/MAIL-LIBEWE.md, "Phase 2: the split"):
//! Compose.svelte + AddressField.svelte (From, To/Cc/Bcc chips with
//! `suggest`, Subject, the text, the signature once, attachments by the
//! picker and by drop, Send with Ctrl+Enter, Undo send for 5 s, drafts kept
//! across a closed window, reply/reply all/forward under the thread).
//!
//! Phase 1 holds the place: every way in (Compose, `c`, a `mailto:` launch or
//! link, `--compose`, Reply/Reply all/Forward, `r`/`a`/`f`) opens this
//! placeholder where the page opened its compose, so the flows around it
//! (what closes it, what it closes) are already the app's.

use ewe::iced::Length;
use ewe::iced::widget::{column, container, row, text};
use ewe::prelude::*;
use ewe::widget::{button, empty_state};
use mail_core::launch::Launch as Ask;

use crate::app::{Key, Message};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    New,
    Reply,
    ReplyAll,
    Forward,
}

impl Mode {
    pub fn from_key(k: Key) -> Mode {
        match k {
            Key::ReplyAll => Mode::ReplyAll,
            Key::Forward => Mode::Forward,
            _ => Mode::Reply,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Mode::New => "New message",
            Mode::Reply => "Reply",
            Mode::ReplyAll => "Reply all",
            Mode::Forward => "Forward",
        }
    }
}

/// What is being written (phase 2 fills it in).
#[derive(Clone, PartialEq)]
pub struct Draft {
    pub mode: Mode,
    /// Under the thread (a reply) rather than in the pane (a new message).
    pub inline: bool,
    /// The message replied to or forwarded.
    pub reply: Option<String>,
    /// A launch's addresses (`mailto:`), as typed.
    pub to: Vec<String>,
}

impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Draft")
            .field("mode", &self.mode)
            .field("inline", &self.inline)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
pub struct State {
    pub draft: Option<Draft>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    New,
    Launch(Ask),
    Reply(String, Mode),
    Close,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.draft.is_some()
    }
    /// A new message in the pane (the list's rows don't open over it).
    pub fn in_pane(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| !d.inline)
    }
    pub fn inline(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.inline)
    }

    pub fn update(&mut self, m: Msg) {
        match m {
            Msg::New => {
                self.draft = Some(Draft {
                    mode: Mode::New,
                    inline: false,
                    reply: None,
                    to: vec![],
                })
            }
            Msg::Launch(Ask::Compose { to, .. }) => {
                self.draft = Some(Draft {
                    mode: Mode::New,
                    inline: false,
                    reply: None,
                    to,
                })
            }
            Msg::Launch(Ask::Open { .. }) => {}
            Msg::Reply(id, mode) => {
                self.draft = Some(Draft {
                    mode,
                    inline: true,
                    reply: Some(id),
                    to: vec![],
                })
            }
            Msg::Close => self.draft = None,
        }
    }
}

/// The placeholder, in the pane (a new message) or under the thread.
pub fn view<'a>(d: &'a Draft) -> Element<'a, Message> {
    let s = ewe::theme::tokens().size;
    let close = button("Close").on_press(Message::Compose(Msg::Close));
    let note = empty_state("pencil-line", d.mode.title())
        .description("Writing mail comes in the next part of this port.")
        .action(close)
        .compact();
    if d.inline {
        return container(note)
            .padding(s.space_s)
            .width(Length::Fill)
            .class(crate::view::style::card(true))
            .into();
    }
    column![
        container(row![
            text(d.mode.title())
                .size(s.font_lg)
                .font(ewe::font::sans(ewe::iced::font::Weight::Semibold))
        ])
        .padding([s.space_xs, s.space_md])
        .height(s.control_2xl + s.space_s)
        .center_y(s.control_2xl + s.space_s),
        ewe::iced::widget::rule::horizontal(ewe::theme::tokens().shape.border_1),
        container(note).center(Length::Fill),
    ]
    .into()
}
