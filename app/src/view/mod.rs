//! The window (App.svelte): the rail on the window ground, the pane inset
//! beside it — the account banners on top, then the start's states, Settings,
//! the empty state, or the list and what is open — and the toasts over it.

pub mod list;
pub mod rail;
pub mod reader;
pub mod style;

use ewe::app::Core;
use ewe::iced::font::Weight;
use ewe::iced::widget::{Row, Space, button as iced_button, column, container, row, text};
use ewe::iced::{Alignment, Length, Padding, Pixels};
use ewe::prelude::*;
use ewe::theme::Text as TextClass;
use ewe::widget::{button, empty_state, spinner, toaster};

use crate::app::{Boot, MailApp, Message, Route};
use crate::layout;

/// A line of text at a token size: the CSS `font-size` / `line-height` /
/// `font-weight` / `color` of one of the page's classes.
pub fn line<'a>(
    s: impl Into<String>,
    size: f32,
    height: f32,
    weight: Weight,
    class: TextClass,
) -> ewe::iced::widget::Text<'a, ewe::Theme> {
    text(s.into())
        .size(size)
        .line_height(Pixels(height))
        .font(ewe::font::sans(weight))
        .class(class)
}

/// The same, one line ending in "…" (`overflow: hidden; text-overflow: ellipsis`).
pub fn clip(
    s: impl Into<String>,
    size: f32,
    height: f32,
    weight: Weight,
    class: TextClass,
) -> ewe::widget::Ellipsis {
    ewe::widget::ellipsis(s.into())
        .size(size)
        .line_height(Pixels(height))
        .font(ewe::font::sans(weight))
        .class(class)
}

/// A 1px rule across in `border-subtle` (a head's bottom edge, the find
/// bar's, an account's top in the compact rail, between compose's fields).
pub fn rule<'a, M: 'a>() -> ewe::iced::Element<'a, M, ewe::Theme> {
    container(
        Space::new()
            .width(Length::Fill)
            .height(ewe::theme::tokens().shape.border_1),
    )
    .class(style::line())
    .into()
}

/// What an icon button stands for besides its glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Plain,
    /// `.is-danger`: `danger` on a `danger-subtle` hover.
    Danger,
    /// `.is-starred`: the glyph in `warning`.
    Starred,
}

/// An icon button (Icon button card, ghost) with the page's two extras:
/// the destructive hover and the starred tint. `label` is the tooltip.
pub fn icon_btn<'a>(
    name: &'a str,
    label: impl Into<String>,
    size: ControlSize,
    look: Look,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    if look == Look::Plain {
        return ewe::widget::icon_button(name, label)
            .size(size)
            .on_press_maybe(on_press)
            .into();
    }
    let (side, glyph) = size.icon_button();
    let t = ewe::theme::tokens();
    let class = if look == Look::Starred && on_press.is_some() {
        TextClass::Tone(Tone::Warning)
    } else {
        TextClass::Inherit
    };
    let b = iced_button(container(icon(name).px(glyph).class(class)).center(Length::Fill))
        .padding(0)
        .width(side)
        .height(side)
        .on_press_maybe(on_press.clone())
        .class(style::icon_look(look));
    let b = ewe::focus::focusable(b)
        .on_activate_maybe(on_press)
        .ring(ewe::focus::Ring::Outside)
        .radius(t.shape.primary);
    ewe::widget::tooltip::tooltip(b, label.into()).into()
}

/// `.ewe-alert` as Mail draws it: the glyph, the title (medium, in the
/// tone) and the description (`text-primary`), then the actions. `banner`:
/// edge to edge with a line under it, the title and description on one line
/// (`.ewe-appwin__pane > .ewe-alert--banner`), the action at the end. Not a
/// banner: the actions beside the text, wrapping under it when narrow (the
/// pictures bar). (libewe's inline alert stacks its actions under the text.)
pub fn alert<'a>(
    tone: Tone,
    glyph: &'a str,
    title: String,
    desc: String,
    actions: Option<Element<'a, Message>>,
    banner: bool,
) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let ink = if tone == Tone::Neutral {
        TextClass::Primary
    } else {
        TextClass::Tone(tone)
    };
    let glyph_class = if tone == Tone::Neutral {
        TextClass::Secondary
    } else {
        TextClass::Tone(tone)
    };
    let title = line(title, s.font_md, s.line_md, Weight::Medium, ink);
    let body: Element<'a, Message> = if banner {
        let mut r = Row::new().push(title).spacing(s.space_s);
        if !desc.is_empty() {
            r = r.push(line(
                desc,
                s.font_md,
                s.line_md,
                Weight::Normal,
                TextClass::Primary,
            ));
        }
        r.wrap().into()
    } else {
        let mut c = column![title].spacing(s.space_xxs);
        if !desc.is_empty() {
            c = c.push(
                text(desc)
                    .size(s.font_md)
                    .line_height(Pixels(s.line_md))
                    .class(TextClass::Primary),
            );
        }
        c.into()
    };
    let glyph = container(icon(glyph).class(glyph_class)).padding(Padding {
        top: if banner { 0.0 } else { t.shape.border_1 },
        ..Padding::ZERO
    });
    let mut r = Row::new()
        .push(glyph)
        .push(container(body).width(Length::Fill))
        .spacing(s.space_s)
        .align_y(Alignment::Center);
    if let Some(a) = actions {
        r = r.push(a);
    }
    let pad = Padding::from([s.space_s, s.space_s + s.space_xs]);
    // the alert's 1px border (transparent in a tone) takes room in CSS
    let boxed = Padding::from([
        s.space_s + t.shape.border_1,
        s.space_s + s.space_xs + t.shape.border_1,
    ]);
    if banner {
        let edge = if tone == Tone::Neutral {
            style::line()
        } else {
            ewe::theme::Container::Transparent
        };
        return column![
            container(r)
                .padding(pad)
                .width(Length::Fill)
                .class(style::banner(tone)),
            container(Space::new())
                .width(Length::Fill)
                .height(t.shape.border_1)
                .class(edge),
        ]
        .into();
    }
    container(r)
        .padding(boxed)
        .width(Length::Fill)
        .class(style::alert(tone))
        .into()
}

/// The pane's account banners (`view.banners`): every account out of reach
/// is one fact, said once; then one per account that needs something.
fn banners<'a>(app: &'a MailApp) -> Vec<Element<'a, Message>> {
    let all_offline = !app.accounts.is_empty() && app.accounts.iter().all(|a| a.state == "offline");
    let mut out = Vec::new();
    let mut push = |tone: Tone,
                    glyph: &'a str,
                    title: String,
                    desc: String,
                    action: Option<(&'static str, Message)>| {
        let action =
            action.map(|(label, m)| button(label).size(ControlSize::Sm).on_press(m).into());
        out.push(alert(tone, glyph, title, desc, action, true));
    };
    if all_offline {
        push(
            Tone::Neutral,
            "wifi-off",
            "Offline".into(),
            "Showing what was here last.".into(),
            None,
        );
    }
    for a in &app.accounts {
        let who = a.email.clone();
        let msg = |fallback: String| {
            if a.message.is_empty() {
                fallback
            } else {
                a.message.clone()
            }
        };
        match a.state.as_str() {
            "offline" if !all_offline => push(
                Tone::Neutral,
                "wifi-off",
                format!("Offline — {who}"),
                msg("Showing what was here last.".into()),
                None,
            ),
            "auth" => {
                let pane = if a.kind == "gmail" { "google" } else { "mail" };
                push(
                    Tone::Warning,
                    "key-round",
                    msg(format!("Sign in again for {who}")),
                    String::new(),
                    Some(("Open ewe Sync", Message::OpenSync(pane.into()))),
                )
            }
            "keyring" => push(
                Tone::Warning,
                "key-round",
                msg(format!("No password for {who}")),
                String::new(),
                Some(("Open ewe Sync", Message::OpenSync("mail".into()))),
            ),
            "scope" => push(
                Tone::Info,
                "shield-alert",
                msg(format!("Google is read-only for {who}")),
                String::new(),
                Some(("Reconnect Google", Message::OpenSync("google".into()))),
            ),
            "error" => push(
                Tone::Danger,
                "alert-circle",
                msg(format!("{who} isn’t answering")),
                String::new(),
                Some(("Try again", Message::RefreshAccounts)),
            ),
            _ => {}
        }
    }
    out
}

/// `.center`: what fills the pane when there is one thing to say.
fn center<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let s = ewe::theme::tokens().size;
    container(content)
        .padding(s.space_md)
        .center(Length::Fill)
        .into()
}

fn pane<'a>(app: &'a MailApp, core: &'a Core) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let main: Element<'a, Message> = match &app.boot {
        Boot::Starting => center(
            column![
                spinner().size(IconSize::Xl),
                line(
                    "Reading your accounts…",
                    s.font_md,
                    s.line_md,
                    Weight::Normal,
                    TextClass::Secondary
                ),
            ]
            .spacing(s.space_s)
            .align_x(Alignment::Center),
        ),
        Boot::Failed(e) => center(
            empty_state("alert-circle", "Couldn’t read the accounts")
                .description(if e.is_empty() {
                    "The mail tools didn’t answer.".to_string()
                } else {
                    e.clone()
                })
                .action(button("Try again").on_press(Message::Retry)),
        ),
        Boot::Ready if app.route == Route::Settings => crate::settings::view(app),
        Boot::Ready if app.accounts.is_empty() => {
            let sync = app.sync_app;
            let actions = row![
                button("Connect Google")
                    .primary()
                    .on_press_maybe(sync.then(|| Message::OpenSync("google".into()))),
                button("Add a mail account")
                    .on_press_maybe(sync.then(|| Message::OpenSync("mail".into()))),
            ]
            .spacing(s.space_s);
            let under: Element<'a, Message> = if sync {
                button("I’ve added one")
                    .ghost()
                    .size(ControlSize::Sm)
                    .on_press(Message::RefreshAccounts)
                    .into()
            } else {
                container(line(
                    "ewe Sync isn’t installed. Install it with Komble, then come back.",
                    s.font_xs,
                    s.line_xs,
                    Weight::Normal,
                    TextClass::Muted,
                ))
                .padding(Padding::from([0.0, s.space_s]))
                .into()
            };
            center(
                column![
                    empty_state("mail", "No mail accounts yet")
                        .description(
                            "Accounts are added in ewe Sync: Gmail through Google, anything else with its servers and password.",
                        )
                        .action(actions),
                    under,
                ]
                .spacing(s.space_s)
                .align_x(Alignment::Center),
            )
        }
        Boot::Ready => split(app, core),
    };
    let mut col = column(banners(app))
        .width(Length::Fill)
        .height(Length::Fill);
    col = col.push(container(main).width(Length::Fill).height(Length::Fill));
    // files dragged over a message being written (compose)
    crate::compose::veil(app, col.into())
}

/// `.split`: the list and what is open — or, below 980 px, one of them.
fn split<'a>(app: &'a MailApp, core: &'a Core) -> Element<'a, Message> {
    let _ = core;
    let one = layout::one_pane(app.window.width);
    let detail = app.open.is_some() || app.compose.in_pane();
    let list = list::view(app, one);
    let right = reader::view(app, one);
    if one {
        return if detail { right } else { list };
    }
    let t = ewe::theme::tokens();
    row![
        container(list)
            .width(layout::list_width() - t.shape.border_1)
            .height(Length::Fill),
        container(Space::new())
            .width(t.shape.border_1)
            .height(Length::Fill)
            .class(style::line()),
        container(right).width(Length::Fill).height(Length::Fill),
    ]
    .height(Length::Fill)
    .into()
}

/// The whole window.
pub fn window<'a>(app: &'a MailApp, core: &'a Core) -> Element<'a, Message> {
    let body = ewe::widget::app_shell(rail::view(app), pane(app, core));
    // "Discard this message?" over the window (compose)
    let body = crate::compose::over(app, body);
    // "Open this link?" for a link whose text names another host
    let body = reader::link_over(app, body);
    let shown = toaster(body, &app.toasts, Message::Toast);
    match app.launch.shot_size {
        // a shot of a narrower window: the root at that size in cage's output
        Some(size) => container(shown)
            .width(if size.width.is_finite() {
                Length::Fixed(size.width)
            } else {
                Length::Fill
            })
            .height(if size.height.is_finite() {
                Length::Fixed(size.height)
            } else {
                Length::Fill
            })
            .into(),
        None => shown,
    }
}
