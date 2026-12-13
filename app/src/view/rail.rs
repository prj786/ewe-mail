//! The rail (Rail.svelte, the Side navigation card): the sheep mark and the
//! app name, Compose, All inboxes, then each account with its folders and
//! their unread counts, Settings and the version at the foot. Below 720 px it
//! is icons only and the labels become tooltips.

use ewe::iced::font::Weight;
use ewe::iced::widget::{Column, button as iced_button, column, container, row, scrollable, space};
use ewe::iced::{Alignment, Length, Padding};
use ewe::prelude::*;
use ewe::theme::{Button as BtnClass, Text as TextClass};
use ewe::widget::{badge, button, spinner, with_badge};
use mail_core::types::{Account, Folder};

use super::{clip, line};
use crate::app::{MailApp, Message, Route, role_icon};
use crate::layout;

/// "99+" over 99 (the page's `count`).
fn count(n: i64) -> String {
    if n > 99 { "99+".into() } else { n.to_string() }
}

/// The account's line: its state when something is wrong (`stateWord`).
fn state_word(a: &Account) -> &'static str {
    match a.state.as_str() {
        "connecting" => "Connecting…",
        "offline" => "Offline",
        "auth" => "Sign in again",
        "keyring" => "No password",
        "scope" => "Read-only",
        "error" => "Not answering",
        _ => "",
    }
}

/// One `.ewe-navitem`: a glyph, the label, a count; `nest` px more on the left.
#[allow(clippy::too_many_arguments)]
fn nav_item<'a>(
    glyph: &'a str,
    label: String,
    selected: bool,
    count_badge: Option<(String, bool)>,
    nest: f32,
    dim: bool,
    compact: bool,
    tip: String,
    msg: Message,
    height: f32,
) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let icon_class = if selected {
        TextClass::Accent
    } else {
        TextClass::Inherit
    };
    let badge_el = |(n, solid): (String, bool)| -> ewe::widget::Badge<'a> {
        if solid {
            badge(n).tone(Tone::Accent).solid()
        } else {
            badge(n)
        }
    };
    let content: Element<'a, Message> = if compact {
        let g: Element<'a, Message> = match count_badge {
            Some(b) => with_badge(icon(glyph).class(icon_class), badge_el(b)),
            None => icon(glyph).class(icon_class).into(),
        };
        container(g).center(Length::Fill).into()
    } else {
        let label = clip(
            label,
            s.font_md,
            s.line_md,
            if selected {
                Weight::Medium
            } else {
                Weight::Normal
            },
            TextClass::Inherit,
        )
        .width(Length::Fill);
        let mut r = row![icon(glyph).class(icon_class), label]
            .spacing(s.space_s)
            .align_y(Alignment::Center);
        if let Some(b) = count_badge {
            r = r.push(badge_el(b));
        }
        container(r).center_y(Length::Fill).into()
    };
    let pad_left = if compact { 0.0 } else { s.space_s + nest };
    let b = iced_button(content)
        .padding(Padding {
            top: 0.0,
            right: if compact { 0.0 } else { s.space_s },
            bottom: 0.0,
            left: pad_left,
        })
        .height(height)
        .width(Length::Fill)
        .class(BtnClass::Nav { selected })
        .on_press(msg.clone());
    let b = ewe::focus::focusable(b)
        .on_activate(msg)
        .ring(ewe::focus::Ring::Inside)
        .radius(t.shape.secondary);
    let el: Element<'a, Message> = if compact {
        ewe::widget::tooltip::tooltip(b, tip).into()
    } else {
        b.into()
    };
    if dim && compact {
        // nested folders under an icon rail: at the glass opacity
        container(el)
            .class(ewe::theme::Container::custom(|th: &ewe::Theme| {
                let tk = th.tokens();
                ewe::iced::widget::container::Style {
                    text_color: Some(ewe::theme::color(
                        tk.color.text_secondary.with_alpha(tk.opacity.glass),
                    )),
                    ..Default::default()
                }
            }))
            .into()
    } else {
        el
    }
}

/// The rail's heights in a window this tall, as the page's flex column
/// gives them: when the rail's content is taller than the window, the brand,
/// Compose and the group shrink by their share (`flex-shrink`), and inside
/// the group every item gives up its share down to its line (the accounts'
/// lines and the gaps stay); what still does not fit scrolls.
struct Heights {
    brand: f32,
    compose: f32,
    item: f32,
}

fn heights(app: &MailApp, compact: bool) -> Heights {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let room = app.window.height;
    // the group's children: items (shrink) and the accounts' lines (stay)
    let mut items = 0usize;
    let mut stay = 0.0f32;
    let mut children = 0usize;
    if !app.accounts.is_empty() {
        items += 1;
        children += 1;
    }
    for a in &app.accounts {
        let line = if compact {
            (t.shape.border_1 + 2.0 * s.space_xs + s.icon_sm).max(s.space_s)
        } else {
            s.line_xs + 2.0 * s.space_xs
        };
        stay += s.space_s + line;
        children += 1;
        let n = app
            .folders
            .get(&a.id)
            .map(|l| shown(l).count())
            .unwrap_or(0);
        let loading = n == 0 && !["error", "auth", "keyring"].contains(&a.state.as_str());
        items += n + usize::from(loading);
        children += n + usize::from(loading);
    }
    stay += children.saturating_sub(1) as f32 * s.space_xxs;
    let group = stay + items as f32 * s.control_md;
    let foot = if compact {
        s.control_md
    } else {
        s.control_md + s.space_xxs + s.space_xs + s.line_xs
    };
    let fixed =
        2.0 * (s.space_s + s.space_xs) + (s.space_md - s.space_xs) + 2.0 * s.space_md + foot;
    let out = layout::shrink(
        &[
            (s.control_lg, s.icon_xl),
            (s.control_md, s.line_md + 2.0 * t.shape.border_1),
            (group, 0.0),
        ],
        fixed,
        room,
    );
    let inner = if items == 0 {
        vec![]
    } else {
        layout::shrink(&vec![(s.control_md, s.line_md); items], stay, out[2])
    };
    Heights {
        brand: out[0],
        compose: out[1],
        item: inner.first().copied().unwrap_or(s.control_md),
    }
}

/// The folders shown in the rail (a folder with nothing worth a glance, like
/// Gmail's Important, stays out).
fn shown(list: &[Folder]) -> impl Iterator<Item = &Folder> {
    list.iter().filter(|f| f.role != "important")
}

pub fn view(app: &MailApp) -> Element<'_, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let compact = layout::compact(app.window.width);
    let width = layout::rail_width(app.window.width);
    let h = heights(app, compact);

    // the sheep mark and the name
    let mark = ewe::widget::shell::mark(s.icon_xl, true, TextClass::Primary);
    let brand: Element<'_, Message> = if compact {
        container(mark)
            .center_x(Length::Fill)
            .height(h.brand)
            .center_y(h.brand)
            .into()
    } else {
        container(
            row![
                mark,
                line(
                    "ewe Mail",
                    s.font_lg,
                    s.line_lg,
                    Weight::Semibold,
                    TextClass::Primary
                )
            ]
            .spacing(s.space_s)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([0.0, s.space_s]))
        .height(h.brand)
        .center_y(h.brand)
        .into()
    };

    // Compose
    let can_write = !app.senders().is_empty();
    let compose_msg = can_write.then(|| Message::Compose(crate::compose::Msg::New));
    let compose: Element<'_, Message> = if compact {
        let b = iced_button(container(icon("pencil-line")).center(Length::Fill))
            .padding(0)
            .width(s.control_md)
            .height(h.compose)
            .class(BtnClass::Primary)
            .on_press_maybe(compose_msg.clone());
        container(ewe::widget::tooltip::tooltip(b, "Compose (c)".to_string()))
            .center_x(Length::Fill)
            .into()
    } else {
        container(
            button("Compose")
                .primary()
                .icon("pencil-line")
                .width(Length::Fill)
                .on_press_maybe(compose_msg),
        )
        .height(h.compose)
        .center_y(h.compose)
        .into()
    };

    // All inboxes, then each account and its folders
    let mut group = Column::new().spacing(s.space_xxs);
    if !app.accounts.is_empty() {
        let all = app.route == Route::Mail && app.sel.account.is_none();
        let n = app.unread_total();
        group = group.push(nav_item(
            "mails",
            "All inboxes".into(),
            all,
            (n > 0).then(|| (count(n), true)),
            0.0,
            false,
            compact,
            "All inboxes".into(),
            Message::Select(None, "inbox".into()),
            h.item,
        ));
    }
    for a in &app.accounts {
        let word = state_word(a);
        let warn = a.state != "connecting" && a.state != "offline";
        let account_line: Element<'_, Message> = if compact {
            // a line between accounts, the state's glyph when there is one
            let glyph: Element<'_, Message> = if a.state == "connecting" {
                spinner().size(IconSize::Sm).into()
            } else if !word.is_empty() {
                icon(if a.state == "offline" {
                    "wifi-off"
                } else {
                    "alert-triangle"
                })
                .size(IconSize::Sm)
                .class(if warn {
                    TextClass::Tone(Tone::Warning)
                } else {
                    TextClass::Muted
                })
                .into()
            } else {
                space().height(s.space_s).into()
            };
            let tip = if word.is_empty() {
                a.email.clone()
            } else {
                format!("{} · {word}", a.email)
            };
            column![
                container(space().width(Length::Fill).height(t.shape.border_1))
                    .class(super::style::line()),
                ewe::widget::tooltip::tooltip(
                    container(glyph)
                        .center_x(Length::Fill)
                        .padding([s.space_xs, 0.0]),
                    tip
                ),
            ]
            .into()
        } else {
            let mut r = row![
                clip(
                    a.email.clone(),
                    s.font_xs,
                    s.line_xs,
                    Weight::Semibold,
                    TextClass::Muted
                )
                .width(Length::Fill),
            ]
            .spacing(s.space_xs)
            .align_y(Alignment::Center);
            if !word.is_empty() {
                r = r.push(line(
                    word,
                    s.font_xs,
                    s.line_xs,
                    Weight::Normal,
                    if warn {
                        TextClass::Tone(Tone::Warning)
                    } else {
                        TextClass::Muted
                    },
                ));
            }
            container(r).padding([s.space_xs, s.space_s]).into()
        };
        // `margin-top: space-s` above every account line
        group = group.push(column![space().height(s.space_s), account_line]);
        let folders = app.folders.get(&a.id);
        let mut any = false;
        for f in folders
            .map(|l| shown(l).collect::<Vec<_>>())
            .unwrap_or_default()
        {
            any = true;
            let on = app.route == Route::Mail
                && app.sel.account.as_deref() == Some(a.id.as_str())
                && (app.sel.folder == f.id || app.sel.folder == f.role);
            let counted = f.unread > 0 && !["trash", "spam", "sent"].contains(&f.role.as_str());
            let nest = if f.depth > 0 {
                f.depth as f32 * (s.icon_md + s.space_s)
            } else {
                0.0
            };
            group = group.push(nav_item(
                role_icon(&f.role),
                f.name.clone(),
                on,
                counted.then(|| (count(f.unread), f.role == "inbox")),
                nest,
                f.depth > 0,
                compact,
                format!("{} · {}", f.name, a.email),
                Message::Select(Some(a.id.clone()), f.id.clone()),
                h.item,
            ));
        }
        if !any && !["error", "auth", "keyring"].contains(&a.state.as_str()) {
            let mut r = row![spinner().size(IconSize::Sm)]
                .spacing(s.space_s)
                .align_y(Alignment::Center);
            if !compact {
                r = r.push(line(
                    "Reading folders…",
                    s.font_md,
                    s.line_md,
                    Weight::Normal,
                    TextClass::Muted,
                ));
            }
            let c = container(r).height(h.item).center_y(h.item);
            group = group.push(if compact {
                c.center_x(Length::Fill)
            } else {
                c.padding(Padding::from([0.0, s.space_s]))
            });
        }
    }
    let scroll = scrollable(group)
        .direction(ewe::iced::widget::scrollable::Direction::Vertical(
            ewe::iced::widget::scrollable::Scrollbar::new()
                .width(0)
                .scroller_width(0),
        ))
        .height(Length::Fill);

    // the foot: Settings, the version
    let mut foot = Column::new().spacing(s.space_xxs);
    foot = foot.push(nav_item(
        "settings",
        "Settings".into(),
        app.route == Route::Settings,
        None,
        0.0,
        false,
        compact,
        "Settings".into(),
        Message::ToggleSettings,
        s.control_md,
    ));
    if !compact {
        foot = foot.push(
            container(
                ewe::iced::widget::text(format!("ewe Mail {}", env!("CARGO_PKG_VERSION")))
                    .size(s.font_xs)
                    .line_height(ewe::iced::Pixels(s.line_xs))
                    .font(ewe::font::MONO)
                    .class(TextClass::Muted),
            )
            .padding(Padding {
                top: s.space_xs,
                right: s.space_s,
                bottom: 0.0,
                left: s.space_s,
            }),
        );
    }

    // the Compose button sits `space-xs` closer to the brand (`margin-top: -xs`)
    let top = column![brand, compose].spacing(s.space_md - s.space_xs);
    let col = column![top, scroll, foot]
        .spacing(s.space_md)
        .height(Length::Fill);
    let outer = if compact {
        Padding::from([s.space_s + s.space_xs, s.space_xs])
    } else {
        Padding::from([s.space_s + s.space_xs, s.space_s])
    };
    container(col)
        .width(width)
        .height(Length::Fill)
        .padding(outer)
        .into()
}
