//! The looks of ewe Mail's stylesheet (`src/app.css`, "ewe Mail") no
//! design-system card has, from tokens only: each a `Button::custom` /
//! `Container::custom` over the theme's colours and shapes.

use ewe::iced::widget::{button, container};
use ewe::iced::{Border, Shadow};
use ewe::theme::{Button, Container, Theme, Tone, bg, color, outline, rounded, shadow};

/// `.row`: a conversation in the list — `accent-subtle` when open,
/// `surface-hover` when the keys point at it or the pointer is over it,
/// `surface-pressed` while pressed; `primary` corners. (The virtual list
/// draws the hover itself; this is the row's own state.)
pub fn row(selected: bool, hilite: bool) -> Container<'static> {
    Container::custom(move |t: &Theme| {
        let tk = t.tokens();
        let c = &tk.color;
        let fill = if selected {
            Some(c.accent_subtle)
        } else if hilite {
            Some(c.surface_hover)
        } else {
            None
        };
        container::Style {
            background: fill.map(bg),
            text_color: Some(color(c.text_primary)),
            border: rounded(tk.shape.primary),
            ..Default::default()
        }
    })
}

/// `.row__actions`: the hover actions' box — `surface-raised` (on an open
/// row `surface-overlay`), `secondary` corners, `shadow-sm`.
pub fn row_actions(selected: bool) -> Container<'static> {
    Container::custom(move |t: &Theme| {
        let tk = t.tokens();
        let c = &tk.color;
        container::Style {
            background: Some(bg(if selected {
                c.surface_overlay
            } else {
                c.surface_raised
            })),
            border: rounded(tk.shape.secondary),
            shadow: shadow(tk.shadow.sm),
            ..Default::default()
        }
    })
}

/// `.message`: one message — 1px `border-subtle`, `rounded`; open on
/// `surface-overlay`, folded transparent.
pub fn card(open: bool) -> Container<'static> {
    Container::custom(move |t: &Theme| {
        let tk = t.tokens();
        let c = &tk.color;
        container::Style {
            background: open.then(|| bg(c.surface_overlay)),
            text_color: Some(color(c.text_primary)),
            border: outline(c.border_subtle, tk.shape.border_1, tk.shape.rounded),
            ..Default::default()
        }
    })
}

/// A folded message's head is the whole card: transparent, `surface-hover`
/// under the pointer, the card's outline and corners.
pub fn folded() -> Button<'static> {
    Button::custom(|t: &Theme, status| {
        let tk = t.tokens();
        let c = &tk.color;
        let fill = match status {
            button::Status::Hovered | button::Status::Pressed => Some(bg(c.surface_hover)),
            _ => None,
        };
        button::Style {
            background: fill,
            text_color: color(c.text_primary),
            border: outline(c.border_subtle, tk.shape.border_1, tk.shape.rounded),
            shadow: Shadow::default(),
            snap: true,
        }
    })
}

/// No chrome: a part of a text that is a button ("to me, cc …").
pub fn bare(hover_text: bool) -> Button<'static> {
    Button::custom(move |t: &Theme, status| {
        let c = &t.tokens().color;
        let text = match status {
            button::Status::Hovered | button::Status::Pressed if hover_text => c.text_secondary,
            _ => c.text_muted,
        };
        button::Style {
            background: None,
            text_color: color(text),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
    })
}

/// `.paper`: HTML mail's paper — `neutral-0` in both schemes, 1px
/// `border-subtle`, `secondary` corners.
pub fn paper() -> Container<'static> {
    Container::custom(|t: &Theme| {
        let tk = t.tokens();
        let c = &tk.color;
        container::Style {
            background: Some(bg(c.neutral_0)),
            border: outline(c.border_subtle, tk.shape.border_1, tk.shape.secondary),
            ..Default::default()
        }
    })
}

/// `.message__details`: `surface-sunken`, `secondary` corners.
pub fn sunken() -> Container<'static> {
    Container::custom(|t: &Theme| {
        let tk = t.tokens();
        container::Style {
            background: Some(bg(tk.color.surface_sunken)),
            text_color: Some(color(tk.color.text_primary)),
            border: rounded(tk.shape.secondary),
            ..Default::default()
        }
    })
}

/// `.listnote--state`: the offline line over the list — `surface-raised`,
/// `secondary` corners, `text-muted`.
pub fn note() -> Container<'static> {
    Container::custom(|t: &Theme| {
        let tk = t.tokens();
        container::Style {
            background: Some(bg(tk.color.surface_raised)),
            text_color: Some(color(tk.color.text_muted)),
            border: rounded(tk.shape.secondary),
            ..Default::default()
        }
    })
}

/// `.ewe-file`: an attachment chip — `surface-raised`, 1px `border-subtle`,
/// `primary` corners.
pub fn file() -> Container<'static> {
    Container::custom(|t: &Theme| {
        let tk = t.tokens();
        let c = &tk.color;
        container::Style {
            background: Some(bg(c.surface_raised)),
            text_color: Some(color(c.text_primary)),
            border: outline(c.border_subtle, tk.shape.border_1, tk.shape.primary),
            ..Default::default()
        }
    })
}

/// `.ewe-alert--banner`: the tone's wash edge to edge, no corners (neutral:
/// `surface-raised`).
pub fn banner(tone: Tone) -> Container<'static> {
    Container::custom(move |t: &Theme| {
        let c = &t.tokens().color;
        container::Style {
            background: Some(bg(if tone == Tone::Neutral {
                c.surface_raised
            } else {
                tone.subtle(c)
            })),
            text_color: Some(color(c.text_primary)),
            ..Default::default()
        }
    })
}

/// A 1px line in `border-subtle` (the list's right edge, a head's bottom).
pub fn line() -> Container<'static> {
    Container::custom(|t: &Theme| container::Style {
        background: Some(bg(t.tokens().color.border_subtle)),
        ..Default::default()
    })
}

/// The ghost icon button's states with the page's extras: `.is-danger`
/// (`danger` on `danger-subtle` under the pointer) and `.is-starred` (the
/// glyph's own `warning` tint, set on the glyph).
pub fn icon_look(look: super::Look) -> Button<'static> {
    Button::custom(move |t: &Theme, status| {
        let tk = t.tokens();
        let c = &tk.color;
        let danger = look == super::Look::Danger;
        let (fill, ink) = match status {
            button::Status::Disabled => (None, c.text_disabled),
            button::Status::Hovered if danger => (Some(c.danger_subtle), c.danger),
            button::Status::Pressed if danger => (Some(c.danger_subtle), c.danger),
            button::Status::Hovered => (Some(c.surface_hover), c.text_primary),
            button::Status::Pressed => (Some(c.surface_pressed), c.text_primary),
            button::Status::Active => (None, c.text_secondary),
        };
        button::Style {
            background: fill.map(bg),
            text_color: color(ink),
            border: rounded(tk.shape.primary),
            shadow: Shadow::default(),
            snap: true,
        }
    })
}

/// `.ewe-alert`: `surface-raised` with a 1px `border-subtle` (a tone: its
/// subtle wash, no outline), `primary` corners.
pub fn alert(tone: Tone) -> Container<'static> {
    Container::custom(move |t: &Theme| {
        let tk = t.tokens();
        let c = &tk.color;
        let (fill, edge) = if tone == Tone::Neutral {
            (c.surface_raised, c.border_subtle)
        } else {
            (tone.subtle(c), ewe::theme::Rgba::TRANSPARENT)
        };
        container::Style {
            background: Some(bg(fill)),
            text_color: Some(color(c.text_primary)),
            border: outline(edge, tk.shape.border_1, tk.shape.primary),
            ..Default::default()
        }
    })
}
