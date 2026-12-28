//! The conversation list (MailList.svelte): the folder's name over the
//! search, one row per thread — who wrote, the subject, a line of the newest
//! message, the time; unread in weight with a dot, a star, a paperclip;
//! hovering a row shows its quick actions where the time was. "Load more"
//! asks for the next page by cursor. The rows are a virtual list: only the
//! rows in view are built, so a long folder costs what a screen of it costs.

use ewe::iced::font::Weight;
use ewe::iced::widget::text::Span;
use ewe::iced::widget::{Column, column, container, hover, row, space, text};
use ewe::iced::{Alignment, Length, Padding, Pixels, Task};
use ewe::prelude::*;
use ewe::selection::{Mode, Pick, Selection};
use ewe::theme::Text as TextClass;
use ewe::widget::{avatar, badge_dot, button, empty_state, search_field, spinner, virtual_list};
use mail_core::text::{full_name, highlight, initials, people_line};
use mail_core::types::{Person, Row};

use super::{Look, clip, icon_btn, line, style};
use crate::app::{MailApp, Mark, Message};

/// The list's id (`virtual_list::scroll_to`).
pub const LIST: &str = "mail-list";
/// The search field's id (`/` focuses it).
pub const SEARCH: &str = "mail-search";

/// `/`: the search field takes the keys, its text selected.
pub fn focus_search() -> Task<Message> {
    let id = ewe::iced::widget::Id::new(SEARCH);
    Task::batch([
        ewe::iced::widget::operation::focus(id.clone()),
        ewe::iced::widget::operation::select_all(id),
    ])
}

/// Enter or Down in the search: the keys go back to the list.
pub fn unfocus_search() -> Task<Message> {
    ewe::iced::widget::operation::focus(ewe::iced::widget::Id::new(LIST))
}

/// How much lower a smaller text's baseline sits than a bigger one's in
/// line boxes of one height: CSS baseline alignment grows the line by it.
pub fn baseline_drop(big: f32, small: f32) -> f32 {
    let (asc, desc) = (ewe::font::ASCENT, ewe::font::DESCENT);
    // baseline from the top of a line box: half the leading, then the ascent
    let at = |px: f32| -(asc + desc) * px / 2.0 + asc * px;
    (at(big) - at(small)).max(0.0)
}

/// A row's height: padding, the people line (grown by the baseline), the
/// subject, the snippet line.
pub fn row_height() -> f32 {
    let s = ewe::theme::tokens().size;
    2.0 * s.space_s
        + s.line_md
        + baseline_drop(s.font_md, s.font_xs)
        + s.space_xxs
        + s.line_md
        + s.space_xxs
        + s.line_s
}

/// Who a row's avatar is: the first person who isn't me.
fn first<'a>(app: &MailApp, r: &'a Row) -> Option<&'a Person> {
    r.people
        .iter()
        .find(|p| !app.is_mine(&p.email))
        .or_else(|| r.people.first())
}

/// The avatar (Avatar.svelte): the person's letters, a person's glyph without
/// letters, people for a conversation of several.
pub fn face<'a>(p: Option<&Person>, group: bool) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let letters = if group {
        String::new()
    } else {
        p.map(|p| initials(&p.name, &p.email)).unwrap_or_default()
    };
    let a = avatar(p.map(full_name).unwrap_or_default())
        .px(t.size.control_lg)
        .letter_px(t.size.font_s);
    if letters.is_empty() {
        a.icon(if group { "users" } else { "user" })
            .neutral()
            .into()
    } else {
        a.label(letters).into()
    }
}

/// A text with the query's words lit (`<mark>`: `accent-subtle` under
/// `accent-text`); plain text is the one-line ellipsis.
fn lit<'a>(
    s: &str,
    q: &str,
    size: f32,
    height: f32,
    weight: Weight,
    class: TextClass,
) -> Element<'a, Message> {
    if q.is_empty() {
        return clip(s.to_string(), size, height, weight, class)
            .width(Length::Fill)
            .into();
    }
    let t = ewe::theme::tokens();
    let spans: Vec<Span<'a, (), ewe::iced::Font>> = highlight(s, q)
        .into_iter()
        .map(|p| {
            let sp = ewe::iced::widget::span(p.text).font(ewe::font::sans(weight));
            if p.hit {
                sp.color(ewe::theme::color(t.color.accent_text))
                    .background(ewe::theme::color(t.color.accent_subtle))
                    .border(ewe::iced::border::rounded(t.shape.slight))
            } else {
                sp
            }
        })
        .collect();
    container(
        ewe::widget::rich_text(spans)
            .size(size)
            .line_height(Pixels(height))
            .wrapping(text::Wrapping::None)
            .class(class),
    )
    .width(Length::Fill)
    .clip(true)
    .into()
}

fn row_view<'a>(app: &'a MailApp, i: usize) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    if i >= app.rows.len() {
        // the last "row": Load more
        let b: Element<'a, Message> = if app.more_busy {
            button("Loading…")
                .ghost()
                .size(ControlSize::Sm)
                .loading(true)
                .into()
        } else {
            button("Load more")
                .ghost()
                .size(ControlSize::Sm)
                .on_press(Message::More)
                .into()
        };
        return container(b)
            .center_x(Length::Fill)
            .padding(Padding {
                top: s.space_xs,
                ..Padding::ZERO
            })
            .into();
    }
    let r = &app.rows[i];
    let open = app.open.as_ref().is_some_and(|o| o.key == r.key);
    // a shot of the pointer over a row draws the row's hover itself
    let pointed = app.shot_hover.as_deref() == Some(r.key.as_str());
    let hilite = (app.hilite.as_deref() == Some(r.key.as_str()) || pointed) && !open;
    let q = app.query.trim();
    let others = r.people.iter().filter(|p| !app.is_mine(&p.email)).count();
    let strong = if r.unread {
        Weight::Semibold
    } else {
        Weight::Normal
    };

    // the people and the count, the time
    let mut people = row![clip(
        people_line(&r.people, &app.my_emails()),
        s.font_md,
        s.line_md,
        strong,
        if r.unread {
            TextClass::Primary
        } else {
            TextClass::Secondary
        },
    )]
    .spacing(s.space_xs)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    if r.count > 1 {
        people = people.push(line(
            r.count.to_string(),
            s.font_xs,
            s.line_md,
            Weight::Normal,
            TextClass::Muted,
        ));
    }
    let time = line(
        app.clock.when(r.date),
        s.font_xs,
        s.line_md,
        if r.unread {
            Weight::Medium
        } else {
            Weight::Normal
        },
        if r.unread {
            TextClass::Accent
        } else {
            TextClass::Muted
        },
    );
    // `align-items: baseline`: the 11px time sits a little lower than its
    // line box, which makes the line taller by that much (Geist's ascent
    // and descent, 1.005 and 0.295 em, centred in the line height)
    let drop = baseline_drop(s.font_md, s.font_xs);
    let time = container(time).padding(Padding {
        top: drop,
        ..Padding::ZERO
    });
    let top = row![
        container(people).padding(Padding {
            bottom: drop,
            ..Padding::ZERO
        }),
        time
    ]
    .spacing(s.space_s)
    .align_y(Alignment::Start);
    let subject = if r.subject.is_empty() {
        "(no subject)"
    } else {
        r.subject.as_str()
    };
    let subject = lit(subject, q, s.font_md, s.line_md, strong, TextClass::Primary);
    let mut marks = row![].spacing(s.space_xs).align_y(Alignment::Center);
    if r.attachments {
        marks = marks.push(icon("paperclip").size(IconSize::Sm).class(TextClass::Muted));
    }
    if r.starred {
        marks = marks.push(
            icon("star")
                .size(IconSize::Sm)
                .class(TextClass::Tone(Tone::Warning)),
        );
    }
    if r.unread {
        marks = marks.push(badge_dot(Tone::Accent).solid());
    }
    let bottom = row![
        lit(
            &r.snippet,
            q,
            s.font_s,
            s.line_s,
            Weight::Normal,
            TextClass::Muted
        ),
        marks
    ]
    .spacing(s.space_s)
    .align_y(Alignment::Center);
    let text_col = column![top, subject, bottom]
        .spacing(s.space_xxs)
        .width(Length::Fill);
    let avatar = column![space().height(s.space_xxs), face(first(app, r), others > 1)];
    let base = container(row![avatar, text_col].spacing(s.space_s + s.space_xs))
        .padding(s.space_s)
        .width(Length::Fill)
        .height(row_height())
        .class(style::row(open, hilite));

    // the quick actions where the time was, while the pointer is over the row
    let key = r.key.clone();
    let actions = container(
        row![
            icon_btn(
                "archive",
                "Archive (e)",
                ControlSize::Sm,
                Look::Plain,
                Some(Message::Move(key.clone(), "archive".into(), String::new()))
            ),
            icon_btn(
                "trash-2",
                "Delete (#)",
                ControlSize::Sm,
                Look::Danger,
                Some(Message::Move(key.clone(), "trash".into(), String::new()))
            ),
            icon_btn(
                if r.unread { "mail-open" } else { "mail" },
                if r.unread {
                    "Mark read (u)"
                } else {
                    "Mark unread (u)"
                },
                ControlSize::Sm,
                Look::Plain,
                Some(Message::MarkRow(
                    key.clone(),
                    if r.unread { Mark::Read } else { Mark::Unread }
                )),
            ),
            icon_btn(
                if r.starred { "star-off" } else { "star" },
                if r.starred { "Unstar (s)" } else { "Star (s)" },
                ControlSize::Sm,
                if r.starred {
                    Look::Starred
                } else {
                    Look::Plain
                },
                Some(Message::MarkRow(
                    key.clone(),
                    if r.starred { Mark::Unstar } else { Mark::Star }
                )),
            ),
        ]
        .spacing(s.space_xxs),
    )
    .padding(s.space_xxs)
    .class(style::row_actions(open));
    let overlay = container(actions)
        .padding(s.space_xs)
        .width(Length::Fill)
        .align_right(Length::Fill);
    // the rows are `space-xxs` apart
    let gap = Padding {
        bottom: s.space_xxs,
        ..Padding::ZERO
    };
    if app.shot_hover.as_deref() == Some(r.key.as_str()) {
        return container(ewe::iced::widget::stack![base, overlay])
            .padding(gap)
            .into();
    }
    container(hover(base, overlay)).padding(gap).into()
}

pub fn view(app: &MailApp, one_pane: bool) -> Element<'_, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let _ = one_pane;

    // the head: the folder's name, the account; a spinner while refreshing
    let mut titles = Column::new().width(Length::Fill);
    titles = titles.push(clip(
        app.title(),
        s.font_xl,
        s.line_xl,
        Weight::Semibold,
        TextClass::Primary,
    ));
    let sub = app.subtitle();
    if !sub.is_empty() {
        titles = titles.push(clip(
            sub,
            s.font_xs,
            s.line_xs,
            Weight::Normal,
            TextClass::Muted,
        ));
    }
    let mut head = row![titles].spacing(s.space_s).align_y(Alignment::Center);
    if app.list_busy && app.list_ready {
        head = head.push(spinner().size(IconSize::Sm));
    }
    let head = container(head)
        .padding(Padding {
            top: s.space_md,
            right: s.space_md,
            bottom: s.space_s,
            left: s.space_md,
        })
        .width(Length::Fill);

    let search = container(
        search_field("Search", app.query.clone())
            .on_input(|q| Message::Query(q.into()))
            .on_clear(Message::ClearQuery)
            .on_submit(Message::SearchKey)
            .on_key(|k, _| match k {
                ewe::iced::keyboard::Key::Named(ewe::iced::keyboard::key::Named::ArrowDown) => {
                    Some(Message::SearchKey)
                }
                _ => None,
            })
            .id(SEARCH),
    )
    .padding(Padding {
        top: 0.0,
        right: s.space_s,
        bottom: s.space_s,
        left: s.space_s,
    });

    let mut col = column![head, search];
    if app.offline && app.list_ready {
        col = col.push(
            container(
                container(
                    row![
                        icon("wifi-off").size(IconSize::Sm),
                        line(
                            "Offline — showing what was here last",
                            s.font_xs,
                            s.line_xs,
                            Weight::Normal,
                            TextClass::Muted
                        ),
                    ]
                    .spacing(s.space_s)
                    .align_y(Alignment::Center),
                )
                .padding([s.space_xs, s.space_s])
                .width(Length::Fill)
                .class(style::note()),
            )
            .padding(Padding {
                top: 0.0,
                right: s.space_s,
                bottom: s.space_s,
                left: s.space_s,
            }),
        );
    }

    let q = app.query.trim();
    let body: Element<'_, Message> = if !app.rows.is_empty() {
        let n = app.rows.len() + usize::from(app.cursor.is_some());
        let key = move |i: usize| app.rows.get(i).map(|r| r.key.clone());
        let at = app
            .hilite
            .as_ref()
            .and_then(|h| app.rows.iter().position(|r| &r.key == h));
        let sel = at.map_or_else(Selection::single, |i| Selection::with(Mode::Single, i));
        virtual_list(n, move |i| row_view(app, i))
            .row_height(row_height() + s.space_xxs)
            .radius(t.shape.primary)
            .id(LIST)
            // the arrows move the same highlight as j and k
            .selection(&sel)
            .on_select(move |p| match p {
                Pick::Click(i, _) => key(i).map_or(Message::Nothing, Message::Open),
                Pick::Move(i, _) => key(i).map_or(Message::Nothing, Message::Point),
                Pick::Toggle | Pick::All(_) => Message::Nothing,
            })
            .into()
    } else if !app.list_ready {
        container(
            row![
                spinner().size(IconSize::Sm),
                line(
                    "Reading mail…",
                    s.font_md,
                    s.line_md,
                    Weight::Normal,
                    TextClass::Muted
                ),
            ]
            .spacing(s.space_s)
            .align_y(Alignment::Center),
        )
        .padding([s.space_md, s.space_s])
        .into()
    } else if !q.is_empty() {
        empty_state("search", format!("Nothing matches “{q}”"))
            .description("Try another word, or a sender’s name.")
            .compact()
            .into()
    } else if app.offline {
        empty_state("wifi-off", "Nothing here yet")
            .description("This folder hasn’t been read while online.")
            .compact()
            .into()
    } else if app.sel.folder == "inbox"
        || app
            .sel
            .account
            .as_deref()
            .and_then(|a| app.folder(a, &app.sel.folder))
            .is_some_and(|f| f.role == "inbox")
    {
        let mut e = empty_state("mail-check", "Inbox is empty")
            .description("New mail shows up here as it arrives.")
            .compact();
        if !app.senders().is_empty() {
            e = e.action(
                button("Write a message")
                    .size(ControlSize::Sm)
                    .on_press(Message::Compose(crate::compose::Msg::New)),
            );
        }
        e.into()
    } else {
        empty_state("folder-open", format!("Nothing in {}", app.title()))
            .description("Messages moved here will be listed.")
            .compact()
            .into()
    };
    // `.split__scroll`: 0 s s around the rows
    col = col.push(
        container(body)
            .padding(Padding {
                top: 0.0,
                right: s.space_s,
                bottom: s.space_s,
                left: s.space_s,
            })
            .width(Length::Fill)
            .height(Length::Fill),
    );
    col.width(Length::Fill).height(Length::Fill).into()
}
