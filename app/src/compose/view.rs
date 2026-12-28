//! What writing looks like (Compose.svelte, AddressField.svelte, App.svelte's
//! Unsent drafts and drop veil; app.css "writing"): the form in the pane or
//! under the thread, the drafts list in the empty pane, the veil while files
//! are dragged over the window, and "Discard this message?".

use ewe::iced::font::Weight;
use ewe::iced::keyboard::key::{Named, Physical};
use ewe::iced::keyboard::{Key, Modifiers};
use ewe::iced::widget::text::Wrapping;
use ewe::iced::widget::text_editor::{Binding, KeyPress};
use ewe::iced::widget::{
    Column, Row, Space, button as iced_button, column, container, mouse_area, row, stack,
    text_editor, text_input,
};
use ewe::iced::{Alignment, Length, Padding, Pixels};
use ewe::prelude::*;
use ewe::theme::{Text as TextClass, bg, color, outline, rounded};
use ewe::widget::{
    AvatarSize, avatar, badge, button, dialog, kbd, modal, select, text_field, tool, toolbar,
};
use mail_core::rich::link_from;
use mail_core::text::{file_icon, file_size, full_name, initials};
use mail_core::types::Person;

use super::chips::{below, chips};
use super::format::{Lit, drawn};
use super::{
    BODY, Draft, FieldKey, FieldMsg, Format, LINK, LinkMsg, Msg, SUBJECT, Typed, Which,
    send_problem,
};
use crate::app::{MailApp, Message};
use crate::layout;
use crate::view::{Look, clip, icon_btn, line, rule, style};

fn c(m: Msg) -> Message {
    Message::Compose(m)
}

/// Ctrl+Enter sends, Esc discards: the keys every field of the form shares.
fn form_key(key: &Key, mods: Modifiers) -> Option<Message> {
    match key {
        Key::Named(Named::Enter) if mods.control() && !mods.shift() && !mods.alt() => {
            Some(c(Msg::Send))
        }
        Key::Named(Named::Escape) if mods.is_empty() => Some(c(Msg::Discard)),
        _ => None,
    }
}

/// The formatting keys, by the letter where the key is (a Georgian layout has
/// no "b"): Ctrl+B, Ctrl+I, Ctrl+K, and Gmail's Ctrl+Shift+7 / 8 / 9.
fn format_key(key: &Key, at: Physical, mods: Modifiers) -> Option<Msg> {
    if !mods.control() || mods.alt() || mods.logo() {
        return None;
    }
    Some(match (key.to_latin(at)?, mods.shift()) {
        ('b', false) => Msg::Format(Format::Bold),
        ('i', false) => Msg::Format(Format::Italic),
        ('k', false) => Msg::Link(LinkMsg::Ask),
        ('7', true) => Msg::Format(Format::Numbers),
        ('8', true) => Msg::Format(Format::Bullets),
        ('9', true) => Msg::Format(Format::Quote),
        _ => return None,
    })
}

/// The formatting tools: lit for what the text at the caret is; the last ones
/// fold into More when the pane is narrow.
fn tools<'a>(d: &Draft) -> Element<'a, Message> {
    let now = d.now();
    let f = |f: Format| c(Msg::Format(f));
    toolbar()
        .size(ControlSize::Sm)
        .push(
            tool("bold", "Bold (Ctrl+B)")
                .selected(now.bold)
                .on_press(f(Format::Bold)),
        )
        .push(
            tool("italic", "Italic (Ctrl+I)")
                .selected(now.italic)
                .on_press(f(Format::Italic)),
        )
        .push(
            tool("link", "Link (Ctrl+K)")
                .selected(now.link || d.link.is_some())
                .on_press(c(Msg::Link(LinkMsg::Ask))),
        )
        .separator()
        .push(
            tool("list", "Bulleted list (Ctrl+Shift+8)")
                .selected(now.bullets)
                .on_press(f(Format::Bullets)),
        )
        .push(
            tool("list-ordered", "Numbered list (Ctrl+Shift+7)")
                .selected(now.numbers)
                .on_press(f(Format::Numbers)),
        )
        .push(
            tool("text-quote", "Quote (Ctrl+Shift+9)")
                .selected(now.quote)
                .on_press(f(Format::Quote)),
        )
        .separator()
        .push(tool("remove-formatting", "Clear formatting").on_press(f(Format::Clear)))
        .into()
}

/// Where the link leads, under the text while it is asked.
fn link_row<'a>(d: &'a Draft) -> Option<Element<'a, Message>> {
    let ask = d.link.as_ref()?;
    let l = |m: LinkMsg| c(Msg::Link(m));
    let s = &ewe::theme::tokens().size;
    let mut r = row![
        text_field("Paste or type a link", ask.url.as_str())
            .id(LINK)
            .icon("link")
            .size(ControlSize::Sm)
            .on_input(move |v| l(LinkMsg::Input(v.into())))
            .on_submit(l(LinkMsg::Done))
            .on_escape(l(LinkMsg::Close))
            .width(Length::Fill),
        button(if ask.had { "Change" } else { "Add link" })
            .size(ControlSize::Sm)
            .on_press_maybe(link_from(&ask.url).map(|_| l(LinkMsg::Done))),
    ]
    .spacing(s.space_xs)
    .align_y(Alignment::Center);
    if ask.had {
        r = r.push(
            button("Remove")
                .ghost()
                .size(ControlSize::Sm)
                .on_press(l(LinkMsg::Remove)),
        );
    }
    r = r.push(icon_btn(
        "x",
        "Close (Esc)",
        ControlSize::Sm,
        Look::Plain,
        Some(l(LinkMsg::Close)),
    ));
    Some(r.into())
}

/// `.addr__label`: the field's name, `2 × control-md` wide.
fn label<'a>(s: &str, top: f32) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    container(line(
        s.to_string(),
        t.size.font_s,
        t.size.line_md,
        Weight::Normal,
        TextClass::Muted,
    ))
    .width(2.0 * t.size.control_md)
    .padding(Padding {
        top,
        ..Padding::ZERO
    })
    .into()
}

/// One person in a chips field (`.ewe-input .ewe-tag`): the name, an ×.
fn tag<'a>(p: &Person, on_remove: Message) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let h = s.control_md - 3.0 * s.space_xs + t.shape.border_2;
    let remove = iced_button(container(icon("x").px(s.icon_xs)).center(s.line_xs))
        .padding(0)
        .width(s.line_xs)
        .height(s.line_xs)
        .on_press(on_remove)
        .class(ewe::theme::Button::TagRemove { selected: false });
    let name = ewe::widget::ellipsis(full_name(p))
        .size(s.font_xs)
        .line_height(Pixels(s.line_xs))
        .font(ewe::font::sans(Weight::Medium));
    container(
        row![
            container(name).max_width(8.0 * s.control_md - s.line_xs - s.space_xs),
            remove
        ]
        .spacing(s.space_xxs)
        .align_y(Alignment::Center),
    )
    .padding(Padding {
        top: 0.0,
        right: s.space_xxs,
        bottom: 0.0,
        left: s.space_xs,
    })
    .height(h)
    .center_y(h)
    .class(ewe::theme::Container::custom(|th: &ewe::Theme| {
        let tk = th.tokens();
        ewe::iced::widget::container::Style {
            text_color: Some(color(tk.color.text_secondary)),
            border: outline(tk.color.border_strong, tk.shape.border_1, tk.shape.full),
            ..Default::default()
        }
    }))
    .into()
}

/// The suggestion list under a field (`.ewe-menu.addr__menu`): the person's
/// letters, the name, the address muted; the keys' choice lit.
fn suggestions<'a>(d: &'a Draft, w: Which) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let f = d.field(w);
    let items = f.options.iter().enumerate().map(|(i, p)| {
        let lit = i == f.at;
        let letters = initials(&p.name, &p.email);
        let face = avatar(full_name(p)).size(AvatarSize::Xs);
        let face = if letters.is_empty() {
            face.icon("user").neutral()
        } else {
            face.label(letters)
        };
        let mut r = Row::new()
            .push(face)
            .push(
                clip(
                    full_name(p),
                    s.font_md,
                    s.line_md,
                    Weight::Normal,
                    TextClass::Primary,
                )
                .width(Length::Fill),
            )
            .spacing(s.space_s)
            .align_y(Alignment::Center);
        if !p.name.trim().is_empty() {
            r = r.push(line(
                p.email.clone(),
                s.font_xs,
                s.line_xs,
                Weight::Normal,
                TextClass::Muted,
            ));
        }
        let b = iced_button(container(r).center_y(s.control_md))
            .padding(Padding::from([0.0, s.space_s]))
            .height(s.control_md)
            .width(Length::Fill)
            .on_press(c(Msg::Field(w, FieldMsg::Pick(i))))
            .class(ewe::theme::Button::custom(
                move |th: &ewe::Theme, status| {
                    let tk = th.tokens();
                    let on = lit
                        || matches!(
                            status,
                            ewe::iced::widget::button::Status::Hovered
                                | ewe::iced::widget::button::Status::Pressed
                        );
                    ewe::iced::widget::button::Style {
                        background: on.then(|| bg(tk.color.surface_hover)),
                        text_color: color(tk.color.text_primary),
                        border: rounded(tk.shape.secondary),
                        ..Default::default()
                    }
                },
            ));
        mouse_area(b)
            .on_enter(c(Msg::Field(w, FieldMsg::Hover(i))))
            .into()
    });
    container(Column::with_children(
        items.collect::<Vec<Element<'a, Message>>>(),
    ))
    .padding(s.space_xs + t.shape.border_1)
    .width(Length::Fill)
    .max_height(8.0 * s.control_md)
    // `.ewe-menu`: libewe's menu surface (overlay, 1px subtle edge, rounded,
    // the float shadow)
    .class(ewe::theme::Container::Menu)
    .into()
}

/// To, Cc or Bcc: the chips and what is being typed, its suggestions under it.
fn address<'a>(d: &'a Draft, w: Which, placeholder: &'a str) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let f = d.field(w);
    let people = d.people(w);
    let input = text_input(if people.is_empty() { placeholder } else { "" }, &f.text)
        .id(w.id())
        .on_input(move |v| c(Msg::Field(w, FieldMsg::Input(v.into()))))
        .size(s.font_md)
        .line_height(Pixels(s.line_md))
        .font(ewe::font::SANS)
        .padding(Padding::from([
            (s.control_md - 2.0 * s.space_xxs - 2.0 * t.shape.border_1 - s.line_md) / 2.0,
            s.space_xxs,
        ]))
        .class(ewe::theme::TextField::Bare);
    let content: Element<'a, Message> = if people.is_empty() {
        input.width(Length::Fill).into()
    } else {
        let mut items: Vec<Element<'a, Message>> = people
            .iter()
            .enumerate()
            .map(|(i, p)| tag(p, c(Msg::Field(w, FieldMsg::Remove(i)))))
            .collect();
        items.push(input.width(4.0 * s.control_md).into());
        Row::with_children(items)
            .spacing(s.space_xxs)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(s.space_xxs)
            .into()
    };
    // the keys AddressField took for itself, decided on what is shown now
    let typed = f.text.clone();
    let open = f.open && !f.options.is_empty();
    let chips_there = !people.is_empty();
    let boxed = chips(content).on_key(move |key, mods| {
        if let Some(m) = form_key(key, mods)
            .filter(|_| !(matches!(key, Key::Named(Named::Escape)) && (open || !typed.is_empty())))
        {
            return Some(m);
        }
        let k = match key {
            Key::Named(Named::ArrowDown) if open => FieldKey::Down,
            Key::Named(Named::ArrowUp) if open => FieldKey::Up,
            Key::Named(Named::Enter) if !mods.control() && (open || !typed.trim().is_empty()) => {
                FieldKey::Enter
            }
            Key::Named(Named::Tab) if mods.is_empty() => FieldKey::Tab,
            Key::Named(Named::Escape) => FieldKey::Escape,
            Key::Named(Named::Backspace) if typed.is_empty() && chips_there => FieldKey::Backspace,
            // a space after a whole address (`\S+@\S+\.\S+$`, no `<`)
            Key::Named(Named::Space)
                if !typed.contains('<')
                    && typed
                        .split_whitespace()
                        .last()
                        .is_some_and(|w| !mail_core::text::parse_addresses(w).is_empty()) =>
            {
                FieldKey::Space
            }
            _ => return None,
        };
        Some(c(Msg::Field(w, FieldMsg::Key(k))))
    });
    let popup = open.then(|| suggestions(d, w));
    below(boxed, popup, 0.0, s.space_xs, 10.0 * s.control_lg).into()
}

/// An account in the From select.
#[derive(Clone, PartialEq)]
struct Sender {
    id: String,
    label: String,
}

impl std::fmt::Display for Sender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

fn from_row<'a>(app: &'a MailApp, d: &'a Draft) -> Option<Element<'a, Message>> {
    let t = ewe::theme::tokens();
    let senders: Vec<Sender> = app
        .senders()
        .into_iter()
        .map(|a| Sender {
            id: a.id.clone(),
            label: if a.name.is_empty() {
                a.email.clone()
            } else {
                format!("{} <{}>", a.name, a.email)
            },
        })
        .collect();
    let mine = senders.iter().find(|x| x.id == d.account).cloned();
    if senders.len() <= 1 && mine.is_some() {
        return None;
    }
    let chosen = mine.unwrap_or_else(|| Sender {
        id: d.account.clone(),
        label: app
            .account(&d.account)
            .map(|a| format!("{} — can’t send", a.email))
            .unwrap_or_else(|| "No account".into()),
    });
    let pick = select(senders, Some(chosen)).on_change(|x: Sender| c(Msg::From(x.id)));
    Some(
        row![label("From", 0.0), pick]
            .spacing(t.size.space_s)
            .align_y(Alignment::Center)
            .into(),
    )
}

/// The attachments (`.compose__files`): chips that wrap, each with its ×.
fn files<'a>(d: &'a Draft, room: f32) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let width = crate::view::reader::chip_width(room);
    let chips = d.attachments.iter().enumerate().map(|(i, a)| {
        let chip = container(
            row![
                icon(file_icon("", &a.name)).class(TextClass::Secondary),
                column![
                    clip(
                        a.name.clone(),
                        s.font_md,
                        s.line_md,
                        Weight::Normal,
                        TextClass::Primary
                    ),
                    line(
                        file_size(a.size),
                        s.font_xs,
                        s.line_xs,
                        Weight::Normal,
                        TextClass::Muted
                    ),
                ]
                .spacing(s.space_xxs)
                .width(Length::Fill),
                icon_btn(
                    "x",
                    "Remove",
                    ControlSize::Sm,
                    Look::Plain,
                    Some(c(Msg::RemoveFile(i)))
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
    .padding(Padding::from([0.0, s.space_md]))
    .into()
}

/// The form: in the pane (a new message) or under the thread (a reply).
pub fn view<'a>(app: &'a MailApp, d: &'a Draft) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let inline = d.inline;
    let one_pane = layout::one_pane(app.window.width);

    // the head: the title, "Draft" when kept, the ×
    let mut head = row![
        container(line(
            d.mode.title(),
            if inline { s.font_md } else { s.font_lg },
            if inline { s.line_md } else { s.line_lg },
            Weight::Semibold,
            TextClass::Primary,
        ))
        .width(Length::Fill)
    ]
    .spacing(s.space_s)
    .align_y(Alignment::Center);
    if d.restored {
        head = head.push(badge("Draft").tone(Tone::Info));
    }
    head = head.push(icon_btn(
        "x",
        "Discard (Esc)",
        ControlSize::Sm,
        Look::Plain,
        Some(c(Msg::Discard)),
    ));
    let head_h = if inline {
        s.control_xl
    } else {
        s.control_2xl + s.space_s
    };
    let head = container(head)
        .padding(Padding {
            top: s.space_xs,
            right: if inline { s.space_s } else { s.space_md },
            bottom: s.space_xs,
            left: if one_pane && !inline {
                s.space_s
            } else {
                s.space_md
            },
        })
        .width(Length::Fill)
        .height(head_h - t.shape.border_1)
        .center_y(head_h - t.shape.border_1);

    // From, To (Cc / Bcc), Subject
    let mut fields = Column::new().spacing(s.space_xs);
    if let Some(from) = from_row(app, d) {
        fields = fields.push(from);
    }
    let top = (s.control_md - s.line_md) / 2.0;
    let mut to = row![label("To", top), address(d, Which::To, "Name or address")]
        .spacing(s.space_s)
        .align_y(Alignment::Start);
    if !d.show_cc {
        to = to.push(
            container(
                button("Cc / Bcc")
                    .ghost()
                    .size(ControlSize::Sm)
                    .on_press(c(Msg::ShowCc)),
            )
            .padding(Padding {
                top: (s.control_md - s.control_sm) / 2.0,
                ..Padding::ZERO
            }),
        );
    }
    fields = fields.push(to);
    if d.show_cc {
        for w in [Which::Cc, Which::Bcc] {
            fields = fields.push(
                row![label(w.label(), top), address(d, w, "")]
                    .spacing(s.space_s)
                    .align_y(Alignment::Start),
            );
        }
    }
    let subject = text_field("Subject", d.subject.as_str())
        .id(SUBJECT)
        .on_input(|v| c(Msg::Subject(v.into())))
        .on_key(form_key);
    fields = fields.push(
        row![label("Subject", 0.0), subject]
            .spacing(s.space_s)
            .align_y(Alignment::Center),
    );

    // the text
    let rows = if inline { 4.0 } else { 6.0 };
    let editor = text_editor(&d.body)
        .id(BODY)
        .placeholder("Write your message")
        .on_action(|a| c(Msg::Body(Typed(a))))
        .highlight_with::<Lit>(d.shown.clone(), drawn)
        .key_binding(|press: KeyPress| {
            let m = press.modifiers;
            if let Some(f) = format_key(&press.key, press.physical_key, m) {
                return Some(Binding::Custom(c(f)));
            }
            match &press.key {
                Key::Named(Named::Enter) if m.control() && !m.shift() && !m.alt() => {
                    Some(Binding::Custom(c(Msg::Send)))
                }
                Key::Named(Named::Escape) if m.is_empty() => Some(Binding::Custom(c(Msg::Discard))),
                // Tab leaves the text (it never inserts a tab)
                Key::Named(Named::Tab) => None,
                _ => Binding::from_key_press(press),
            }
        })
        .font(ewe::font::SANS)
        .size(s.font_md)
        .line_height(Pixels(s.line_lg))
        .padding(Padding::from([s.space_s, 0.0]))
        .wrapping(Wrapping::WordOrGlyph)
        .min_height(rows * s.line_lg + 2.0 * s.space_s)
        .height(if inline { Length::Shrink } else { Length::Fill })
        .class(ewe::theme::TextField::Bare);
    let body = container(column![rule(), editor].height(if inline {
        Length::Shrink
    } else {
        Length::Fill
    }))
    .padding(Padding::from([0.0, s.space_md]))
    .height(if inline { Length::Shrink } else { Length::Fill });

    // the foot: Send, attach, the hint (or what stops it), Discard
    let problem = send_problem(app, d);
    let send = ewe::widget::tooltip::tooltip(
        button("Send")
            .icon("send")
            .primary()
            .on_press_maybe(problem.is_none().then(|| c(Msg::Send))),
        problem.unwrap_or("Send (Ctrl+Enter)").to_string(),
    );
    let hint: Element<'a, Message> = match problem {
        Some(p) => line(p, s.font_xs, s.line_xs, Weight::Normal, TextClass::Muted).into(),
        None if app.window.width >= 980.0 => row![
            kbd(["Ctrl", "Enter"]),
            line(
                " sends",
                s.font_xs,
                s.line_xs,
                Weight::Normal,
                TextClass::Muted
            ),
        ]
        .align_y(Alignment::Center)
        .into(),
        None => Space::new().into(),
    };
    let foot = container(
        row![
            send,
            icon_btn(
                "paperclip",
                "Attach files…",
                ControlSize::Md,
                Look::Plain,
                Some(c(Msg::Attach))
            ),
            container(hint).width(Length::Fill),
            button("Discard").ghost().on_press(c(Msg::Discard)),
        ]
        .spacing(s.space_s)
        .align_y(Alignment::Center),
    )
    .padding(Padding {
        top: s.space_s,
        right: s.space_md,
        bottom: if inline { s.space_s } else { s.space_md },
        left: s.space_md,
    })
    .width(Length::Fill);

    // the tools' glyphs line up with the text above them
    let inset = (s.control_sm - s.icon_sm) / 2.0;
    let mut format = Column::new().push(tools(d)).spacing(s.space_xs);
    if let Some(link) = link_row(d) {
        format = format.push(container(link).padding(Padding {
            left: inset,
            ..Padding::ZERO
        }));
    }
    let format = container(format).width(Length::Fill).padding(Padding {
        top: 0.0,
        right: s.space_md,
        bottom: 0.0,
        left: s.space_md - inset,
    });

    let mut form = Column::new()
        .push(column![head, rule()])
        .push(container(fields).padding(Padding::from([0.0, s.space_md])))
        .push(body)
        .push(format)
        .spacing(s.space_s)
        .width(Length::Fill);
    if !d.attachments.is_empty() {
        let width = if inline {
            layout::thread_width(app.window.width) - 2.0 * t.shape.border_1
        } else {
            layout::detail_width(app.window.width)
        };
        form = form.push(files(d, width - 2.0 * s.space_md));
    }
    if d.forward && d.reply.is_some() {
        form = form.push(
            container(line(
                "The original message’s attachments go along.",
                s.font_xs,
                s.line_xs,
                Weight::Normal,
                TextClass::Muted,
            ))
            .padding(Padding::from([0.0, s.space_md])),
        );
    }
    form = form.push(column![rule(), foot]);
    if inline {
        return container(container(form).width(Length::Fill).class(style::card(true)))
            .padding(Padding {
                bottom: s.space_md,
                ..Padding::ZERO
            })
            .into();
    }
    form.height(Length::Fill).into()
}

/// "Unsent drafts" under the empty pane's "Choose a conversation"
/// (`.drafts`: the overline, then a list well of rows — the subject, who and
/// when; the trash discards it; the row opens it).
pub fn drafts_list(app: &MailApp) -> Option<Element<'_, Message>> {
    let kept = &app.compose.drafts;
    if kept.is_empty() {
        return None;
    }
    let t = ewe::theme::tokens();
    let s = &t.size;
    let rows = kept.iter().map(|d| {
        let to = if d.to.is_empty() {
            String::new()
        } else {
            let names: Vec<String> =
                d.to.iter()
                    .map(|p| {
                        if p.name.is_empty() {
                            p.email.clone()
                        } else {
                            p.name.clone()
                        }
                    })
                    .collect();
            format!("To {} · ", names.join(", "))
        };
        let title = if d.subject.is_empty() {
            "(no subject)".to_string()
        } else {
            d.subject.clone()
        };
        // one line each, at its line's full height (the ellipsis sizes to its glyphs)
        let text = column![
            container(clip(
                title,
                s.font_md,
                s.line_md,
                Weight::Normal,
                TextClass::Primary
            ))
            .height(s.line_md)
            .center_y(s.line_md),
            container(clip(
                format!("{to}{}", app.clock.when(d.saved)),
                s.font_xs,
                s.line_xs,
                Weight::Normal,
                TextClass::Muted
            ))
            .height(s.line_xs)
            .center_y(s.line_xs),
        ]
        // the page's row button is 2px taller than its two lines (measured
        // on 0.1.0's shot: 42px rows)
        .padding(Padding {
            bottom: s.space_xxs,
            ..Padding::ZERO
        })
        .width(Length::Fill);
        let r = row![
            icon("file-text").class(TextClass::Secondary),
            text,
            icon_btn(
                "trash-2",
                "Discard",
                ControlSize::Sm,
                Look::Danger,
                Some(c(Msg::DropDraft(d.id.clone()))),
            ),
        ]
        .spacing(s.space_s + s.space_xs)
        .align_y(Alignment::Center);
        // `.ewe-row`: at least `control-lg`; the title and its line make it taller
        iced_button(container(r))
            .padding(Padding::from([s.space_xs, s.space_s]))
            .width(Length::Fill)
            .on_press(c(Msg::Continue(d.id.clone())))
            .class(ewe::theme::Button::custom(|th: &ewe::Theme, status| {
                use ewe::iced::widget::button::Status;
                let tk = th.tokens();
                let fill = match status {
                    Status::Hovered => Some(bg(tk.color.surface_hover)),
                    Status::Pressed => Some(bg(tk.color.surface_pressed)),
                    _ => None,
                };
                ewe::iced::widget::button::Style {
                    background: fill,
                    text_color: color(tk.color.text_primary),
                    border: rounded(tk.shape.secondary),
                    ..Default::default()
                }
            }))
            .into()
    });
    let well = container(Column::with_children(
        rows.collect::<Vec<Element<'_, Message>>>(),
    ))
    .padding(s.space_xs + t.shape.border_1)
    .width(Length::Fill)
    // `.ewe-list`: the same well as the Settings page's (libewe's List)
    .class(ewe::theme::Container::List);
    Some(
        container(
            column![
                line(
                    "Unsent drafts",
                    s.font_xs,
                    s.line_xs,
                    Weight::Semibold,
                    TextClass::Muted
                ),
                well
            ]
            .spacing(s.space_s),
        )
        .padding(Padding {
            top: s.space_md,
            ..Padding::ZERO
        })
        .width(Length::Fill)
        .max_width(s.panel_lg)
        .into(),
    )
}

/// The pane under a veil while files are dragged over it with a message
/// being written (`.dropveil`: the scrim, the drop zone lit).
pub fn veil<'a>(app: &'a MailApp, pane: Element<'a, Message>) -> Element<'a, Message> {
    if !app.compose.dropping || app.compose.draft.is_none() {
        return pane;
    }
    let t = ewe::theme::tokens();
    let s = &t.size;
    let zone = container(
        column![
            container(icon("paperclip").px(s.icon_xl).class(TextClass::Accent)).padding(Padding {
                bottom: s.space_xs,
                ..Padding::ZERO
            }),
            line(
                "Drop to attach",
                s.font_md,
                s.line_md,
                Weight::Medium,
                TextClass::Primary
            ),
        ]
        .spacing(s.space_xs)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .class(ewe::theme::Container::custom(|th: &ewe::Theme| {
        let tk = th.tokens();
        ewe::iced::widget::container::Style {
            background: Some(bg(tk.color.accent_subtle)),
            border: outline(tk.color.focus_ring, tk.shape.border_1, tk.shape.rounded),
            ..Default::default()
        }
    }));
    let over = container(zone)
        .padding(s.space_md)
        .width(Length::Fill)
        .height(Length::Fill)
        .class(ewe::theme::Container::Scrim);
    stack![pane, over].into()
}

/// The window with "Discard this message?" over it while it is asked.
pub fn over<'a>(app: &'a MailApp, window: Element<'a, Message>) -> Element<'a, Message> {
    let ask = app.compose.draft.as_ref().filter(|d| d.confirm).map(|d| {
        let what = match d.to.first() {
            Some(p) if d.to.len() > 1 => format!(
                "What you wrote to {} and others will be lost.",
                full_name(p)
            ),
            Some(p) => format!("What you wrote to {} will be lost.", full_name(p)),
            None => "What you wrote will be lost.".to_string(),
        };
        dialog("Discard this message?")
            .description(what)
            .icon("trash-2")
            .danger()
            .secondary_action("Cancel", c(Msg::KeepWriting))
            .primary_action("Discard", c(Msg::ConfirmDiscard))
    });
    modal(window, ask)
}
