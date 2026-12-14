//! The reading pane (Thread.svelte, MessageView.svelte, HtmlBody.svelte):
//! the open conversation's messages stacked, the newest open and the older
//! ones folded to a line, the thread's actions on top; per message the
//! avatar, who wrote, to/cc on demand, the date, the body — HTML on paper
//! (Blitz, `crate::body`) or the text with its links — the pictures bar, the
//! attachments as chips (Open, Save). Nothing open: "Choose a conversation".

use ewe::iced::alignment::{Horizontal, Vertical};
use ewe::iced::font::Weight;
use ewe::iced::widget::text::Wrapping;
use ewe::iced::widget::{
    Column, Row, button as iced_button, column, container, row, scrollable, space, stack, text,
};
use ewe::iced::{Alignment, Length, Padding, Pixels};
use ewe::prelude::*;
use ewe::theme::Text as TextClass;
use ewe::widget::{MenuAt, Placement, button, empty_state, menu, menu_at, menu_item, spinner};
use mail_core::text::{file_icon, file_size, format_person, full_name, glance};
use mail_core::types::{AttachmentInfo, Message as Mail, Person};

use super::{Look, clip, icon_btn, line, style};
use crate::app::{BodyMsg, MailApp, Mark, MenuOpen, Message};
use crate::find::plain;
use crate::{body, compose, layout};

/// The conversation's scroll (Escape, the keys: back to its top on open).
pub const CONV: &str = "mail-conversation";
const THREAD_MORE: &str = "thread-more";

fn more_id(id: &str) -> String {
    format!("message-more-{id}")
}

/// The thread's More menu (Thread.svelte `more`).
fn thread_menu<'a>(app: &'a MailApp) -> ewe::widget::Menu<'a, Message> {
    let Some(row) = app.row_like() else {
        return menu();
    };
    let key = row.key.clone();
    let mut m = menu()
        .item(
            menu_item(if row.starred { "Unstar" } else { "Star" })
                .icon(if row.starred { "star-off" } else { "star" })
                .on_press(Message::MarkRow(
                    key.clone(),
                    if row.starred {
                        Mark::Unstar
                    } else {
                        Mark::Star
                    },
                )),
        )
        .item(
            menu_item("Mark unread")
                .icon("mail")
                .on_press(Message::MarkRow(key.clone(), Mark::Unread)),
        )
        .item(
            menu_item("Mark as spam")
                .icon("shield-ban")
                .on_press(Message::Move(key.clone(), "spam".into(), String::new())),
        );
    let targets = app.move_targets(&row);
    if !targets.is_empty() {
        m = m.divider();
        for f in targets {
            m = m.item(
                menu_item(format!("Move to {}", f.name))
                    .icon("folder-input")
                    .on_press(Message::Move(key.clone(), f.id.clone(), f.name.clone())),
            );
        }
    }
    m
}

/// One message's More menu (MessageView.svelte `items`).
fn message_menu<'a>(m: &'a Mail) -> ewe::widget::Menu<'a, Message> {
    let id = m.id.clone();
    let mut menu = menu()
        .item(
            menu_item("Reply all")
                .icon("reply-all")
                .on_press(Message::Compose(compose::Msg::Reply(
                    id.clone(),
                    compose::Mode::ReplyAll,
                ))),
        )
        .item(
            menu_item("Forward")
                .icon("forward")
                .on_press(Message::Compose(compose::Msg::Reply(
                    id.clone(),
                    compose::Mode::Forward,
                ))),
        )
        .divider()
        .item(
            menu_item(if m.starred { "Unstar" } else { "Star" })
                .icon(if m.starred { "star-off" } else { "star" })
                .on_press(Message::MarkMessage(
                    id.clone(),
                    if m.starred { Mark::Unstar } else { Mark::Star },
                )),
        )
        .item(
            menu_item(if m.unread { "Mark read" } else { "Mark unread" })
                .icon(if m.unread { "mail-open" } else { "mail" })
                .on_press(Message::MarkMessage(
                    id.clone(),
                    if m.unread { Mark::Read } else { Mark::Unread },
                )),
        );
    if !m.unsubscribe.is_empty() {
        menu = menu.divider().item(
            menu_item("Unsubscribe")
                .icon("mail-x")
                .on_press(Message::Link(m.unsubscribe.clone().into())),
        );
    }
    menu
}

/// "to me, cc Dato Gelashvili": my own addresses are "me".
fn people_list(app: &MailApp, people: &[Person]) -> String {
    people
        .iter()
        .map(|p| {
            if app.is_mine(&p.email) {
                "me".to_string()
            } else {
                full_name(p)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `.message__details`: From, To, Cc, Bcc, Reply to, Date, Subject.
fn details<'a>(app: &'a MailApp, m: &'a Mail) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let list = |p: &[Person]| p.iter().map(format_person).collect::<Vec<_>>().join(", ");
    let mut rows: Vec<(&str, String)> = vec![("From", format_person(&m.from))];
    let to = list(&m.to);
    rows.push(("To", if to.is_empty() { "—".into() } else { to }));
    if !m.cc.is_empty() {
        rows.push(("Cc", list(&m.cc)));
    }
    if !m.bcc.is_empty() {
        rows.push(("Bcc", list(&m.bcc)));
    }
    if !m.reply_to.is_empty() {
        rows.push(("Reply to", list(&m.reply_to)));
    }
    rows.push(("Date", app.clock.full_date(m.date)));
    rows.push((
        "Subject",
        if m.subject.is_empty() {
            "(no subject)".into()
        } else {
            m.subject.clone()
        },
    ));
    // two columns: the names as wide as the widest (`max-content`)
    let names = Column::with_children(
        rows.iter()
            .map(|(k, _)| line(*k, s.font_xs, s.line_xs, Weight::Normal, TextClass::Muted).into())
            .collect::<Vec<Element<'a, Message>>>(),
    )
    .spacing(s.space_xxs);
    let values = Column::with_children(
        rows.into_iter()
            .map(|(_, v)| {
                text(v)
                    .size(s.font_xs)
                    .line_height(Pixels(s.line_xs))
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .class(TextClass::Primary)
                    .into()
            })
            .collect::<Vec<Element<'a, Message>>>(),
    )
    .spacing(s.space_xxs)
    .width(Length::Fill);
    container(
        container(row![names, values].spacing(s.space_s))
            .padding(s.space_s)
            .width(Length::Fill)
            .class(style::sunken()),
    )
    .padding(Padding::from([0.0, s.space_md]))
    .into()
}

/// A plain-text body: `pre-wrap`, its web links as links; selectable and
/// searched by the find (the find slice's widget: [`crate::find::plain`]).
/// Past [`plain::SHOWN_TEXT`] the rest is left out, and a line says so.
fn plain<'a>(app: &'a MailApp, m: &'a Mail) -> Element<'a, Message> {
    let body = plain::view(app, m);
    if !plain::shown(&m.text).1 {
        return body;
    }
    let s = ewe::theme::tokens().size;
    column![
        body,
        line(
            plain::TOO_LONG,
            s.font_s,
            s.line_s,
            Weight::Normal,
            TextClass::Muted
        )
    ]
    .spacing(s.space_s)
    .width(Length::Fill)
    .into()
}

/// An HTML body on its paper (`.paper`): the painted tiles; while the first
/// paint is still out, the paper's place (`min-height: control-2xl`).
fn html<'a>(app: &'a MailApp, m: &'a Mail) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let id = m.id.clone();
    let inside: Element<'a, Message> = match app.bodies.get(&m.id) {
        Some(b) if !b.tiles.is_empty() => {
            container(body::view(b, crate::find::marks(app, &m.id), move |e| {
                Message::Body(
                    id.clone(),
                    match e {
                        body::Event::Moved(p) => BodyMsg::Moved(p),
                        body::Event::Left => BodyMsg::Left,
                        body::Event::Click => BodyMsg::Press,
                        body::Event::Select(op) => BodyMsg::Select(op),
                        body::Event::Visible(t, b) => BodyMsg::Visible(t, b),
                    },
                )
            }))
            .id(crate::find::body_id(&m.id))
            .into()
        }
        _ => space()
            .width(Length::Fill)
            .height(4.0 * t.size.control_2xl)
            .into(),
    };
    container(inside)
        .padding(t.shape.border_1)
        .width(Length::Fill)
        .class(style::paper())
        .into()
}

/// How wide the attachment chips are in `room`: `flex: 1 1 7 × control-md`,
/// at most 10 × `control-md`, wrapping `space-s` apart.
pub fn chip_width(room: f32) -> f32 {
    let s = ewe::theme::tokens().size;
    let (basis, max, gap) = (7.0 * s.control_md, 10.0 * s.control_md, s.space_s);
    let n = ((room + gap) / (basis + gap)).floor().max(1.0);
    ((room - (n - 1.0) * gap) / n).min(max).max(1.0)
}

/// The attachments (`.message__files`): chips that wrap, each with Open and
/// Save.
fn files<'a>(app: &MailApp, m: &'a Mail, list: Vec<&'a AttachmentInfo>) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let room = layout::thread_width(app.window.width) - 2.0 * t.shape.border_1 - 2.0 * s.space_md;
    let width = chip_width(room);
    let chips = list.into_iter().map(|a| {
        let chip = container(
            row![
                icon(file_icon(&a.mime, &a.name)).class(TextClass::Secondary),
                column![
                    clip(
                        a.name.clone(),
                        s.font_md,
                        s.line_md,
                        Weight::Normal,
                        TextClass::Primary
                    ),
                    line(
                        file_size(a.size as u64),
                        s.font_xs,
                        s.line_xs,
                        Weight::Normal,
                        TextClass::Muted
                    ),
                ]
                .spacing(s.space_xxs)
                .width(Length::Fill),
                button("Open")
                    .ghost()
                    .size(ControlSize::Sm)
                    .on_press(Message::AttachmentOpen(m.id.clone(), a.index)),
                icon_btn(
                    "download",
                    "Save…",
                    ControlSize::Sm,
                    Look::Plain,
                    Some(Message::AttachmentSave(m.id.clone(), a.index))
                ),
            ]
            .spacing(s.space_s)
            .align_y(Alignment::Center),
        )
        .padding(Padding {
            top: s.space_xs + t.shape.border_1,
            right: s.space_xs + t.shape.border_1,
            bottom: s.space_xs + t.shape.border_1,
            left: s.space_s + t.shape.border_1,
        })
        .width(Length::Fill)
        .class(style::file());
        container(chip).width(Length::Fixed(width)).into()
    });
    container(
        Row::with_children(chips.collect::<Vec<Element<'a, Message>>>())
            .spacing(s.space_s)
            .wrap(),
    )
    .padding(Padding {
        top: 0.0,
        right: s.space_md,
        bottom: 0.0,
        left: s.space_md,
    })
    .into()
}

/// One message, open or folded.
fn message<'a>(app: &'a MailApp, m: &'a Mail, expanded: bool, last: bool) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let mine = app.is_mine(&m.from.email);
    let from = if mine {
        "me".to_string()
    } else {
        full_name(&m.from)
    };
    let attached: Vec<&AttachmentInfo> = m.attachments.iter().filter(|a| !a.inline).collect();
    let face = super::list::face(Some(&m.from), false);

    if !expanded {
        // folded: one line — who, a glance of the text, the time
        let mut marks = row![].spacing(s.space_xxs).align_y(Alignment::Center);
        if !attached.is_empty() {
            marks = marks.push(icon("paperclip").size(IconSize::Sm).class(TextClass::Muted));
        }
        if m.starred {
            marks = marks.push(
                icon("star")
                    .size(IconSize::Sm)
                    .class(TextClass::Tone(Tone::Warning)),
            );
        }
        // `.message__line`: 13px and 11px text on one baseline
        let drop = super::list::baseline_drop(s.font_md, s.font_xs);
        let who = column![
            row![
                container(
                    clip(
                        from,
                        s.font_md,
                        s.line_md,
                        if m.unread {
                            Weight::Semibold
                        } else {
                            Weight::Medium
                        },
                        TextClass::Primary
                    )
                    .width(Length::Fill)
                )
                .padding(Padding {
                    bottom: drop,
                    ..Padding::ZERO
                })
                .width(Length::Fill),
                container(line(
                    app.clock.when(m.date),
                    s.font_xs,
                    s.line_md,
                    Weight::Normal,
                    TextClass::Muted
                ))
                .padding(Padding {
                    top: drop,
                    ..Padding::ZERO
                }),
            ]
            .align_y(Alignment::Start)
            .spacing(s.space_xs)
            .align_y(Alignment::Center),
            clip(
                glance(&m.text, 160),
                s.font_s,
                s.line_s,
                Weight::Normal,
                TextClass::Muted
            ),
        ]
        .spacing(s.space_xxs)
        .width(Length::Fill);
        // `min-height: control-xl`, `padding-block: xs`; the card's 1px
        // border takes room in CSS (iced draws it inside): padding + border
        let b = t.shape.border_1;
        let head = container(
            row![face, who, marks]
                .spacing(s.space_s + s.space_xs)
                .align_y(Alignment::Center),
        )
        .padding(Padding::from([s.space_xs, s.space_md]))
        .width(Length::Fill)
        .center_y(Length::Shrink);
        let head = ewe::widget::bounded(head).min_height(s.control_xl);
        return iced_button(head)
            .padding(b)
            .width(Length::Fill)
            .class(style::folded())
            .on_press(Message::Expand(m.id.clone()))
            .into();
    }

    // open: the head
    let email = clip(
        format!("<{}>", m.from.email),
        s.font_xs,
        s.line_md,
        Weight::Normal,
        TextClass::Muted,
    )
    .width(Length::Fill);
    // `.message__line`: the name (13px), the address and the date (11px) on one baseline
    let drop = super::list::baseline_drop(s.font_md, s.font_xs);
    let down = Padding {
        top: drop,
        ..Padding::ZERO
    };
    let line1 = row![
        container(clip(
            from,
            s.font_md,
            s.line_md,
            if m.unread {
                Weight::Semibold
            } else {
                Weight::Medium
            },
            TextClass::Primary
        ))
        .padding(Padding {
            bottom: drop,
            ..Padding::ZERO
        }),
        container(email).padding(down).width(Length::Fill),
        container(line(
            app.clock.full_date(m.date),
            s.font_xs,
            s.line_md,
            Weight::Normal,
            TextClass::Muted
        ))
        .padding(down),
    ]
    .spacing(s.space_xs)
    .align_y(Alignment::Start);
    let mut to_line = format!("to {}", {
        let l = people_list(app, &m.to);
        if l.is_empty() { "me".to_string() } else { l }
    });
    if !m.cc.is_empty() {
        to_line.push_str(&format!(", cc {}", people_list(app, &m.cc)));
    }
    let open_details = app.details.contains(&m.id);
    let to_btn = iced_button(
        row![
            clip(
                to_line,
                s.font_xs,
                s.line_xs,
                Weight::Normal,
                TextClass::Inherit
            ),
            icon(if open_details {
                "chevron-up"
            } else {
                "chevron-down"
            })
            .size(IconSize::Xs),
        ]
        .spacing(s.space_xxs)
        .align_y(Alignment::Center),
    )
    .padding(0)
    .class(style::bare(true))
    .on_press(Message::Details(m.id.clone()));
    let who = column![line1, to_btn]
        .spacing(s.space_xxs)
        .width(Length::Fill);
    let mut actions = row![].spacing(s.space_xxs).align_y(Alignment::Center);
    if m.starred {
        actions = actions.push(
            icon("star")
                .size(IconSize::Sm)
                .class(TextClass::Tone(Tone::Warning)),
        );
    }
    let can_write = !app.senders().is_empty();
    actions = actions.push(icon_btn(
        "reply",
        "Reply (r)",
        ControlSize::Sm,
        Look::Plain,
        can_write
            .then(|| Message::Compose(compose::Msg::Reply(m.id.clone(), compose::Mode::Reply))),
    ));
    let more_open = app.menu == Some(MenuOpen::Message(m.id.clone()));
    actions = actions.push(
        container(icon_btn(
            "ellipsis",
            "More",
            ControlSize::Sm,
            Look::Plain,
            Some(Message::Menu(if more_open {
                None
            } else {
                Some(MenuOpen::Message(m.id.clone()))
            })),
        ))
        .id(more_id(&m.id)),
    );
    let head_row = row![
        face,
        who,
        container(actions).padding(Padding {
            top: -s.space_xxs,
            ..Padding::ZERO
        })
    ]
    .spacing(s.space_s + s.space_xs)
    .align_y(Alignment::Start);
    let head: Element<'a, Message> = if last {
        container(head_row)
            .padding(Padding::from([s.space_s, s.space_md]))
            .into()
    } else {
        // an older message, open: its head folds it again
        iced_button(head_row)
            .padding(Padding::from([s.space_s, s.space_md]))
            .width(Length::Fill)
            .class(ewe::theme::Button::custom(|th: &ewe::Theme, _| {
                ewe::iced::widget::button::Style {
                    text_color: ewe::theme::color(th.tokens().color.text_primary),
                    ..Default::default()
                }
            }))
            .on_press(Message::Expand(m.id.clone()))
            .into()
    };
    let mut col = column![head].spacing(s.space_s);
    if open_details {
        col = col.push(details(app, m));
    }
    let hidden = m.html.is_some() && app.asks_for_pictures(m) && !app.pictures_allowed(m);
    if hidden {
        let acts = row![
            button("Show")
                .size(ControlSize::Sm)
                .on_press(Message::Show(m.id.clone())),
            button(format!("Always for {}", full_name(&m.from)))
                .ghost()
                .size(ControlSize::Sm)
                .on_press(Message::Trust(m.id.clone())),
        ]
        .spacing(s.space_xs);
        col = col.push(
            container(super::alert(
                Tone::Neutral,
                "image-off",
                "Pictures are hidden".into(),
                "This message asks for pictures from the web. Loading them tells the sender you opened it.".into(),
                Some(acts.into()),
                false,
            ))
            .padding(Padding::from([0.0, s.space_md])),
        );
    }
    let failed = app.bodies.get(&m.id).and_then(|b| b.failed);
    if let (Some(why), Some(_)) = (failed, &m.html) {
        // not laid out: the text, and why (the painter never takes the
        // window down, nor tries this body again)
        let desc = match why {
            body::Why::TooBig => "This message is too large to show as it was designed.",
            body::Why::Broke => "This message couldn’t be shown as it was designed.",
            body::Why::Slow => "This message took too long to show as it was designed.",
        };
        col = col.push(
            container(super::alert(
                Tone::Neutral,
                "file-text",
                "Shown as text".into(),
                desc.into(),
                None,
                false,
            ))
            .padding(Padding::from([0.0, s.space_md])),
        );
    }
    let body: Element<'a, Message> = if app.shows_html(m) {
        html(app, m)
    } else {
        plain(app, m)
    };
    col = col.push(
        container(body)
            .padding(Padding::from([0.0, s.space_md]))
            .width(Length::Fill),
    );
    if !attached.is_empty() {
        col = col.push(files(app, m, attached));
    }
    // `.message.is-open > :last-child { padding-bottom: md }`
    col = col.push(space().height(s.space_md - s.space_s));
    container(col)
        .padding(t.shape.border_1)
        .width(Length::Fill)
        .class(style::card(true))
        .into()
}

/// The open conversation.
fn conversation<'a>(app: &'a MailApp, one_pane: bool) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let Some(o) = &app.open else {
        return space().into();
    };
    let msgs = &o.messages;
    let row = app.opened_row();
    let subject = msgs
        .first()
        .map(|m| m.subject.clone())
        .filter(|x| !x.is_empty())
        .or_else(|| row.map(|r| r.subject.clone()).filter(|x| !x.is_empty()))
        .unwrap_or_else(|| "(no subject)".into());
    let row_like = app.row_like();
    let starred = row_like.as_ref().is_some_and(|r| r.starred);
    let key = row_like.as_ref().map(|r| r.key.clone());

    // the head: back (one pane), the subject, the count, the actions
    let mut names = column![clip(
        subject,
        s.font_lg,
        s.line_lg,
        Weight::Semibold,
        TextClass::Primary
    )]
    .width(Length::Fill);
    if msgs.len() > 1 {
        names = names.push(line(
            format!("{} messages", msgs.len()),
            s.font_xs,
            s.line_xs,
            Weight::Normal,
            TextClass::Muted,
        ));
    }
    let more_open = app.menu == Some(MenuOpen::Thread);
    let actions = row![
        icon_btn(
            "archive",
            "Archive (e)",
            ControlSize::Md,
            Look::Plain,
            key.clone()
                .map(|k| Message::Move(k, "archive".into(), String::new()))
        ),
        icon_btn(
            "trash-2",
            "Delete (#)",
            ControlSize::Md,
            Look::Danger,
            key.clone()
                .map(|k| Message::Move(k, "trash".into(), String::new()))
        ),
        icon_btn(
            if starred { "star-off" } else { "star" },
            if starred { "Unstar (s)" } else { "Star (s)" },
            ControlSize::Md,
            if starred { Look::Starred } else { Look::Plain },
            key.clone()
                .map(|k| Message::MarkRow(k, if starred { Mark::Unstar } else { Mark::Star })),
        ),
        container(icon_btn(
            "ellipsis",
            "More",
            ControlSize::Md,
            Look::Plain,
            key.as_ref().map(|_| Message::Menu(if more_open {
                None
            } else {
                Some(MenuOpen::Thread)
            })),
        ))
        .id(THREAD_MORE),
    ]
    .spacing(s.space_xxs)
    .align_y(Alignment::Center);
    let mut head = row![].spacing(s.space_s).align_y(Alignment::Center);
    if one_pane {
        head = head.push(icon_btn(
            "arrow-left",
            "Back to the list (Esc)",
            ControlSize::Md,
            Look::Plain,
            Some(Message::Back),
        ));
    }
    head = head.push(names).push(actions);
    let head = container(head)
        .padding(Padding {
            top: s.space_xs,
            right: s.space_md,
            bottom: s.space_xs,
            left: if one_pane { s.space_s } else { s.space_md },
        })
        .width(Length::Fill)
        .height(s.control_2xl + s.space_s)
        .center_y(s.control_2xl + s.space_s);

    // the conversation
    let width = layout::thread_width(app.window.width);
    let inner: Element<'a, Message> = if o.loading {
        container(
            row![
                spinner().size(IconSize::Sm),
                line(
                    "Opening…",
                    s.font_s,
                    s.line_s,
                    Weight::Normal,
                    TextClass::Muted
                )
            ]
            .spacing(s.space_s)
            .align_y(Alignment::Center),
        )
        .padding(s.space_s)
        .center_x(Length::Fill)
        .into()
    } else if !o.error.is_empty() {
        let retry = key.clone().map(Message::Open);
        empty_state("alert-circle", "Couldn’t open this conversation")
            .description(o.error.clone())
            .action(button("Try again").on_press_maybe(retry))
            .into()
    } else {
        let n = msgs.len();
        let thread = Column::with_children(
            msgs.iter()
                .enumerate()
                .map(|(i, m)| message(app, m, app.is_expanded(m, i, n), i + 1 == n))
                .collect::<Vec<Element<'a, Message>>>(),
        )
        .spacing(s.space_xs)
        .width(Length::Fixed(width));
        let mut col = column![thread]
            .spacing(s.space_md)
            .align_x(Alignment::Center)
            .width(Length::Fill);
        if let Some(d) = app.compose.draft.as_ref().filter(|d| d.inline) {
            col = col.push(container(compose::view(app, d)).width(Length::Fixed(width)));
        } else if let Some(newest) = msgs.last() {
            let can = !app.senders().is_empty();
            let id = newest.id.clone();
            let mut replies = row![button("Reply").icon("reply").on_press_maybe(can.then(|| {
                Message::Compose(compose::Msg::Reply(id.clone(), compose::Mode::Reply))
            })),]
            .spacing(s.space_s);
            if newest.to.len() + newest.cc.len() > 1 {
                replies = replies.push(button("Reply all").icon("reply-all").on_press_maybe(
                    can.then(|| {
                        Message::Compose(compose::Msg::Reply(id.clone(), compose::Mode::ReplyAll))
                    }),
                ));
            }
            replies = replies.push(button("Forward").icon("forward").on_press_maybe(can.then(
                || Message::Compose(compose::Msg::Reply(id.clone(), compose::Mode::Forward)),
            )));
            col = col.push(
                container(replies.wrap())
                    .width(Length::Fixed(width))
                    .padding(Padding {
                        bottom: s.space_md,
                        ..Padding::ZERO
                    }),
            );
        }
        col.into()
    };
    let conv = scrollable(container(inner).padding(s.space_md).width(Length::Fill))
        .id(CONV)
        .width(Length::Fill)
        .height(Length::Fill);
    // where the link under the pointer goes (a browser's status bubble):
    // the address a mail's words or button hide — its site always whole
    // (wrapped if it must), only the path after it ending in "…"
    // (body::link::bubble)
    let hovered = msgs
        .iter()
        .find_map(|m| app.bodies.get(&m.id).and_then(|b| b.hover.clone()));
    let conv: Element<'a, Message> = match hovered {
        Some(href) => stack![
            conv,
            container(
                container(
                    line(
                        body::link::bubble(&href),
                        s.font_xs,
                        s.line_xs,
                        Weight::Normal,
                        TextClass::Secondary
                    )
                    .wrapping(Wrapping::WordOrGlyph)
                )
                .padding(Padding::from([s.space_xxs, s.space_s]))
                .max_width(s.panel_lg)
                .class(ewe::theme::Container::Tooltip),
            )
            .padding(s.space_xs)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Left)
            .align_y(Vertical::Bottom),
        ]
        .into(),
        None => conv.into(),
    };
    let mut page = column![head, super::rule(),]
        .width(Length::Fill)
        .height(Length::Fill);
    // the find bar (Ctrl+F), under the header
    if let Some(bar) = crate::find::bar(app) {
        page = page.push(bar);
    }
    let page = page.push(conv);

    // the menus the window holds open (a scene can open them too)
    let open = match &app.menu {
        Some(MenuOpen::Thread) => Some((MenuAt::Widget(THREAD_MORE.into()), thread_menu(app))),
        Some(MenuOpen::Message(id)) => msgs
            .iter()
            .find(|m| &m.id == id)
            .map(|m| (MenuAt::Widget(more_id(id).into()), message_menu(m))),
        None => None,
    };
    menu_at(page, open)
        .on_close(Message::Menu(None))
        .placement(Placement::BelowEnd)
        .into()
}

pub fn view(app: &MailApp, one_pane: bool) -> Element<'_, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    if let Some(d) = app.compose.draft.as_ref().filter(|d| !d.inline) {
        return compose::view(app, d);
    }
    if app.open.is_some() {
        return conversation(app, one_pane);
    }
    let can = !app.senders().is_empty();
    let mut empty = column![
        empty_state("mail-open", "Choose a conversation")
            .description("Or write a new message. The keys: j and k move, Enter opens, c writes.")
            .action(
                button("New message")
                    .icon("pencil-line")
                    .on_press_maybe(can.then_some(Message::Compose(compose::Msg::New))),
            )
    ]
    .spacing(s.space_s)
    .align_x(Alignment::Center)
    .width(Length::Fill);
    // the unsent drafts under it (compose)
    if let Some(d) = compose::drafts_list(app) {
        empty = empty.push(d);
    }
    container(empty)
        .padding(s.space_md)
        .center(Length::Fill)
        .into()
}

/// "Open this link?" over the window: a link whose text names one host and
/// goes to another (`paypal.com` → `evil.example`) opens only when asked
/// twice.
pub fn link_over<'a>(app: &'a MailApp, window: Element<'a, Message>) -> Element<'a, Message> {
    let ask = app.link_ask.as_ref().map(|a| {
        ewe::widget::dialog("Open this link?")
            .description(format!(
                "The link says {}, but it goes to {}.",
                a.said, a.goes
            ))
            .icon("link")
            .secondary_action("Cancel", Message::LinkAnswer(false))
            .primary_action(format!("Open {}", a.goes), Message::LinkAnswer(true))
    });
    ewe::widget::modal(window, ask)
}
