//! Settings — **phase 2** (docs/MAIL-LIBEWE.md, "Phase 2: the split"):
//! Settings.svelte's page (Pictures from the web: ask/always and the trusted
//! senders; Mark as read when opened; a signature per account; the accounts
//! with "Open ewe Sync"; the keys). Phase 1 holds its place in the route
//! (the rail's Settings, Escape back to the mail).

use ewe::iced::Length;
use ewe::iced::widget::container;
use ewe::prelude::*;
use ewe::widget::{button, empty_state};

use crate::app::Message;

pub fn view<'a>() -> Element<'a, Message> {
    container(
        empty_state("settings", "Settings")
            .description("Mail's settings come in the next part of this port.")
            .action(button("Back to mail").on_press(Message::ToggleSettings)),
    )
    .center(Length::Fill)
    .into()
}
