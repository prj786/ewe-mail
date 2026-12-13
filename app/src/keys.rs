//! The keys (docs/PLAN.md §3.4, the page's `globalKey`): `c` compose, `/`
//! search, `j`/`k` (and ↓/↑) next/previous, Enter open, `e` archive, `#` or
//! Delete delete, `r` reply, `a` reply all, `f` forward, `s` star, `u`
//! unread, Escape back. They work where the page's did: not while a field
//! has the key (a widget that took it), not with Ctrl, Alt or Super held;
//! Escape always. Matched by the character the key types (`#` is Shift+3 on
//! one layout and not on another), so not through libewe's shortcut map.

use ewe::iced::keyboard::{self, Key as IcedKey, key::Named};
use ewe::iced::{Subscription, event};

use crate::app::Message;

/// What a key does (the page's `keyAction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Compose,
    Search,
    Next,
    Previous,
    Open,
    Archive,
    Delete,
    Reply,
    ReplyAll,
    Forward,
    Star,
    Unread,
    Back,
}

/// The key a press means, if any. `captured`: a widget took it.
pub fn key_for(key: &IcedKey, modifiers: keyboard::Modifiers, captured: bool) -> Option<Key> {
    if let IcedKey::Named(Named::Escape) = key {
        return (!captured).then_some(Key::Back);
    }
    if captured || modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    match key {
        IcedKey::Named(Named::ArrowDown) => Some(Key::Next),
        IcedKey::Named(Named::ArrowUp) => Some(Key::Previous),
        IcedKey::Named(Named::Enter) => Some(Key::Open),
        IcedKey::Named(Named::Delete) => Some(Key::Delete),
        IcedKey::Character(c) => match c.as_str() {
            "c" => Some(Key::Compose),
            "/" => Some(Key::Search),
            "j" => Some(Key::Next),
            "k" => Some(Key::Previous),
            "e" => Some(Key::Archive),
            "#" => Some(Key::Delete),
            "r" => Some(Key::Reply),
            "a" => Some(Key::ReplyAll),
            "f" => Some(Key::Forward),
            "s" => Some(Key::Star),
            "u" => Some(Key::Unread),
            _ => None,
        },
        _ => None,
    }
}

/// Key presses as [`Message::Key`].
pub fn subscription() -> Subscription<Message> {
    event::listen_with(|e, status, _| match e {
        ewe::iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            key_for(&key, modifiers, status == event::Status::Captured).map(Message::Key)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ewe::iced::keyboard::Modifiers;

    fn ch(c: &str) -> IcedKey {
        IcedKey::Character(c.into())
    }

    #[test]
    fn the_page_keys() {
        assert_eq!(
            key_for(&ch("j"), Modifiers::empty(), false),
            Some(Key::Next)
        );
        assert_eq!(
            key_for(&ch("#"), Modifiers::SHIFT, false),
            Some(Key::Delete),
            "# whatever the layout needs"
        );
        assert_eq!(
            key_for(&ch("e"), Modifiers::CTRL, false),
            None,
            "Ctrl+E is not archive"
        );
        assert_eq!(
            key_for(&ch("e"), Modifiers::empty(), true),
            None,
            "typing e in the search"
        );
        assert_eq!(
            key_for(&IcedKey::Named(Named::Escape), Modifiers::empty(), false),
            Some(Key::Back)
        );
        assert_eq!(
            key_for(&IcedKey::Named(Named::Escape), Modifiers::empty(), true),
            None,
            "the field's own Esc"
        );
    }
}
