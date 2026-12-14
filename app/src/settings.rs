//! Settings (Settings.svelte): pictures from the web (ask / always), when a
//! message counts as read (open / manual), a signature per account, the
//! accounts themselves — which are ewe Sync's to add, change and remove
//! (docs/PLAN.md §2: the app never does; no password, app password, token or
//! key ever reaches this window, so there is no secret field here) — and the
//! keys.
//!
//! **Writes.** Each change is one `set_setting` to the engine with the key
//! and value 0.1.0's `saveSetting` sent (`remote_images` = ask|always,
//! `mark_read` = open|manual, `signatures.<address>` = the text); the engine
//! writes it with `ewe-conf set --no-hooks mail.<key> <value>`
//! (`mail_core::settings::set`, house rule 1) — never ewe.conf itself.
//! - The new value shows at once; a write that fails puts the stored value
//!   back and the toast says why (saveSetting's revert, per setting here, so
//!   one failed write never undoes another setting's).
//! - One write in flight per setting. A change made while it is out waits
//!   behind it and only the newest is written next, so two `ewe-conf`
//!   processes never race for one key (0.1.0 could finish them out of order
//!   and keep the older value). A late answer (not the one in flight) is
//!   dropped.
//! - Picking the value that is shown writes nothing; a signature is written
//!   when its field is left (a click elsewhere, Tab, Esc, the window losing
//!   focus, leaving the page) and only when it changed (Settings.svelte's
//!   `onblur` + `saveSig`).
//!
//! A signature is the person's own words: [`Msg`] carries the field's edits
//! as [`Typed`] (nothing of the text in `{:?}`), and [`State`] prints counts.

use std::collections::{BTreeMap, HashMap};

use ewe::Renderer;
use ewe::iced::advanced::layout::{self, Layout};
use ewe::iced::advanced::widget::operation::{Focusable, Operation};
use ewe::iced::advanced::widget::{Id, Tree, Widget, tree};
use ewe::iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use ewe::iced::alignment::Vertical;
use ewe::iced::font::Weight;
use ewe::iced::keyboard::{Key, key::Named};
use ewe::iced::widget::text::Wrapping;
use ewe::iced::widget::text_editor::Binding;
use ewe::iced::widget::{Column, Row, container, responsive, row, scrollable, space, text_editor};
use ewe::iced::{Event, Pixels, Rectangle, Vector, window};
use ewe::prelude::*;
use ewe::theme::{Container, Text as TextClass};
use ewe::widget::{button, kbd, switch};
use mail_core::api::Settings;
use mail_core::types::Account;
use serde_json::Value;

use crate::app::{MailApp, Message, Route};
use crate::view::{Look, icon_btn, line};

/// The keys (Settings.svelte's list): the key as the page wrote it, what it
/// does. "Ctrl+Enter" is two caps.
pub const KEYS: [(&str, &str); 14] = [
    ("c", "Compose"),
    ("/", "Search"),
    ("j", "Next"),
    ("k", "Previous"),
    ("Enter", "Open"),
    ("e", "Archive"),
    ("#", "Delete"),
    ("r", "Reply"),
    ("a", "Reply all"),
    ("f", "Forward"),
    ("s", "Star"),
    ("u", "Read / unread"),
    ("Esc", "Back"),
    ("Ctrl+Enter", "Send"),
];

/// An edit in a signature field. `{:?}` says only that it is one: it can
/// carry what was typed or pasted.
#[derive(Clone)]
pub struct Typed(pub text_editor::Action);

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typed")
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// Always show pictures: on = "always", off = "ask".
    Pictures(bool),
    /// Mark as read when opened: on = "open", off = "manual".
    MarkRead(bool),
    /// An edit in an address's signature field.
    Sig(String, Typed),
    /// The address's signature field was left: written when it changed.
    SigLeft(String),
    /// A write's answer: the setting's key and the write's number.
    Saved(String, u64, Result<(), String>),
}

/// One setting's writes.
#[derive(Default)]
struct Slot {
    /// The write in flight: its number and value.
    flight: Option<(u64, Value)>,
    /// What was picked while it was out (the newest wins).
    next: Option<Value>,
    /// What ewe.conf holds, as far as the page knows.
    stored: Value,
}

/// The page's own state: the signature fields and the writes.
#[derive(Default)]
pub struct State {
    /// The signature fields by address, as typed.
    fields: BTreeMap<String, text_editor::Content>,
    /// Drawn for an account that arrived while the page was open, until its
    /// first edit makes it a field of its own.
    blank: text_editor::Content,
    writes: HashMap<String, Slot>,
    seq: u64,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("fields", &self.fields.len())
            .field(
                "writing",
                &self.writes.values().filter(|s| s.flight.is_some()).count(),
            )
            .finish()
    }
}

impl State {
    /// A setting being written (shots, tests).
    pub fn busy(&self, key: &str) -> bool {
        self.writes.get(key).is_some_and(|s| s.flight.is_some())
    }

    /// What an address's signature field holds now.
    pub fn field_text(&self, email: &str) -> Option<String> {
        self.fields.get(email).map(text_editor::Content::text)
    }
}

/// The signature shown for an address (`sigOf`): its own key, else the
/// lower-case one the engine reads back from ewe.conf.
pub fn signature(s: &Settings, email: &str) -> String {
    s.signatures
        .get(email)
        .or_else(|| s.signatures.get(&email.to_lowercase()))
        .cloned()
        .unwrap_or_default()
}

/// The value a setting shows now.
fn shown(s: &Settings, key: &str) -> Value {
    match key {
        "remote_images" => Value::from(s.remote_images.as_str()),
        "mark_read" => Value::from(s.mark_read.as_str()),
        k => k
            .strip_prefix("signatures.")
            .map_or(Value::Null, |e| Value::from(signature(s, e))),
    }
}

/// Show `v` for a setting (saveSetting's local change: an empty signature
/// is no signature).
fn put(s: &mut Settings, key: &str, v: &Value) {
    let text = v.as_str().unwrap_or_default().to_string();
    match key {
        "remote_images" => s.remote_images = text,
        "mark_read" => s.mark_read = text,
        k => {
            if let Some(email) = k.strip_prefix("signatures.") {
                let lower = email.to_lowercase();
                if lower != email {
                    s.signatures.remove(&lower);
                }
                if text.is_empty() {
                    s.signatures.remove(email);
                } else {
                    s.signatures.insert(email.to_string(), text);
                }
            }
        }
    }
}

/// The rail's Settings (and a shot's): in, the fields filled from what is
/// stored; out, a signature still being typed written first. (A field the
/// page was left by another way — a launch's compose — is written on the
/// way back in rather than dropped.)
pub fn toggle(app: &mut MailApp) -> Task<Message> {
    let t = flush(app);
    if app.route == Route::Settings {
        app.route = Route::Mail;
        return t;
    }
    app.route = Route::Settings;
    fill(app);
    t
}

fn fill(app: &mut MailApp) {
    app.settings_page.fields = app
        .accounts
        .iter()
        .map(|a| {
            let sig = signature(&app.settings, &a.email);
            (a.email.clone(), text_editor::Content::with_text(&sig))
        })
        .collect();
}

/// The page went (any way but the rail's Settings, which flushes itself):
/// every field left at once. A second call writes nothing (a field equal to
/// what is shown is not written).
pub fn page_left(app: &mut MailApp) -> Task<Message> {
    flush(app)
}

/// Every field left at once (the page is going).
fn flush(app: &mut MailApp) -> Task<Message> {
    let emails: Vec<String> = app
        .settings_page
        .fields
        .keys()
        .filter(|e| app.accounts.iter().any(|a| &a.email == *e))
        .cloned()
        .collect();
    Task::batch(emails.iter().map(|e| left(app, e)).collect::<Vec<_>>())
}

/// A field left: its text written when it is not what is shown already.
fn left(app: &mut MailApp, email: &str) -> Task<Message> {
    let Some(text) = app.settings_page.field_text(email) else {
        return Task::none();
    };
    write(app, format!("signatures.{email}"), Value::from(text))
}

pub fn update(app: &mut MailApp, m: Msg) -> Task<Message> {
    match m {
        Msg::Pictures(on) => write(
            app,
            "remote_images".into(),
            Value::from(if on { "always" } else { "ask" }),
        ),
        Msg::MarkRead(on) => write(
            app,
            "mark_read".into(),
            Value::from(if on { "open" } else { "manual" }),
        ),
        Msg::Sig(email, Typed(action)) => {
            if !app.settings_page.fields.contains_key(&email) {
                let sig = signature(&app.settings, &email);
                app.settings_page
                    .fields
                    .insert(email.clone(), text_editor::Content::with_text(&sig));
            }
            if let Some(f) = app.settings_page.fields.get_mut(&email) {
                f.perform(action);
            }
            Task::none()
        }
        Msg::SigLeft(email) => left(app, &email),
        Msg::Saved(key, seq, r) => saved(app, key, seq, r),
    }
}

/// Show `value` and write it — or nothing, when it is shown already.
fn write(app: &mut MailApp, key: String, value: Value) -> Task<Message> {
    let now = shown(&app.settings, &key);
    if value == now {
        return Task::none();
    }
    let slot = app.settings_page.writes.entry(key.clone()).or_default();
    let busy = slot.flight.is_some();
    if busy {
        slot.next = Some(value.clone());
    } else {
        slot.stored = now;
    }
    put(&mut app.settings, &key, &value);
    let repaint = shown_again(app, &key);
    if busy {
        return repaint;
    }
    Task::batch([send(app, key, value), repaint])
}

/// The open conversation's pictures follow "Always show pictures" (the
/// page's `picturesAllowed` was reactive).
fn shown_again(app: &mut MailApp, key: &str) -> Task<Message> {
    if key == "remote_images" {
        app.paint_bodies()
    } else {
        Task::none()
    }
}

fn send(app: &mut MailApp, key: String, value: Value) -> Task<Message> {
    app.settings_page.seq += 1;
    let seq = app.settings_page.seq;
    if let Some(slot) = app.settings_page.writes.get_mut(&key) {
        slot.flight = Some((seq, value.clone()));
    }
    let Some(api) = app.api.clone() else {
        return Task::done(Message::SettingsPage(Msg::Saved(
            key,
            seq,
            Err("The mail engine isn’t running yet.".into()),
        )));
    };
    let k = key.clone();
    Task::perform(
        mail_core::rt::run(async move { api.set_setting(&k, value).await }),
        move |r| Message::SettingsPage(Msg::Saved(key, seq, r)),
    )
}

fn saved(app: &mut MailApp, key: String, seq: u64, r: Result<(), String>) -> Task<Message> {
    let Some(slot) = app.settings_page.writes.get_mut(&key) else {
        return Task::none();
    };
    let sent = match &slot.flight {
        Some((n, v)) if *n == seq => v.clone(),
        // not the write in flight: a late answer
        _ => return Task::none(),
    };
    slot.flight = None;
    if r.is_ok() {
        slot.stored = sent.clone();
    }
    // something newer was picked meanwhile: it goes next, unless it is what
    // is stored already (then it shows, and nothing is written)
    if let Some(next) = slot.next.take() {
        if next != slot.stored {
            return send(app, key, next);
        }
        return Task::none();
    }
    let Err(e) = r else {
        return Task::none();
    };
    let back = slot.stored.clone();
    put(&mut app.settings, &key, &back);
    // the field shows what is stored again — unless it was typed in since
    if let Some(email) = key.strip_prefix("signatures.")
        && let Some(f) = app.settings_page.fields.get_mut(email)
        && sent.as_str() == Some(f.text().as_str())
    {
        *f = text_editor::Content::with_text(back.as_str().unwrap_or_default());
    }
    let repaint = shown_again(app, &key);
    Task::batch([
        repaint,
        Task::done(Message::Done(Err(e), "Couldn’t save that setting.")),
    ])
}

// ── the page ────────────────────────────────────────────────────────────

/// Settings.svelte's words for an account's state (`stateWord`).
pub fn state_word(a: &Account) -> String {
    match a.state.as_str() {
        "ok" => "Connected".into(),
        "connecting" => "Connecting…".into(),
        "offline" => "Offline".into(),
        "auth" => "Sign in again".into(),
        "keyring" => "No password in the keyring".into(),
        "scope" => "Read-only — reconnect to send".into(),
        "error" if a.message.is_empty() => "Not answering".into(),
        "error" => a.message.clone(),
        other => other.to_string(),
    }
}

/// `.ewe-row` on a settings page: the lead glyph, the title and its
/// description (both wrap: `.page .ewe-row__title`), the trailing controls.
fn setting_row<'a>(
    lead: Option<&'a str>,
    title: impl Into<String>,
    desc: Option<(String, TextClass)>,
    trail: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let s = ewe::theme::tokens().size;
    let mut texts = Column::new().width(Length::Fill).push(
        line(
            title,
            s.font_md,
            s.line_md,
            Weight::Normal,
            TextClass::Primary,
        )
        .width(Length::Fill),
    );
    if let Some((d, class)) = desc {
        texts =
            texts.push(line(d, s.font_xs, s.line_xs, Weight::Normal, class).width(Length::Fill));
    }
    let mut inner = Row::new()
        .spacing(s.space_s + s.space_xs)
        .align_y(Alignment::Center);
    if let Some(name) = lead {
        inner = inner.push(icon(name).class(TextClass::Secondary));
    }
    inner = inner.push(texts);
    if !trail.is_empty() {
        inner = inner.push(
            Row::with_children(trail)
                .spacing(s.space_s)
                .align_y(Alignment::Center),
        );
    }
    // iced has no min-height: a strut of control-lg beside the content
    container(
        row![space().height(s.control_lg - 2.0 * s.space_xs), inner].align_y(Alignment::Center),
    )
    .padding(Padding::from([s.space_xs, s.space_s]))
    .width(Length::Fill)
    .into()
}

/// `.ewe-list` in the pane: `surface-overlay`, the 1px edge, 4px inside it
/// (iced's border takes no room: one more), rows 2px apart.
fn well<'a>(rows: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    container(
        Column::with_children(rows)
            .spacing(t.size.space_xxs)
            .width(Length::Fill),
    )
    .padding(t.size.space_xs + t.shape.border_1)
    .width(Length::Fill)
    .class(Container::List)
    .into()
}

/// `.group`: the overline section header (`control-sm` tall, its text at
/// the bottom, an action at the end), 8px, its blocks; 8px more than the
/// page's gap above every group but the first.
fn group<'a>(
    title: &'a str,
    action: Option<Element<'a, Message>>,
    blocks: Vec<Element<'a, Message>>,
    first: bool,
) -> Element<'a, Message> {
    let s = ewe::theme::tokens().size;
    // `.ewe-section__title--overline`: 11/14, semibold (the title's), muted,
    // not upper case
    let mut head = Row::new()
        .push(
            line(
                title,
                s.font_xs,
                s.line_xs,
                Weight::Semibold,
                TextClass::Muted,
            )
            .width(Length::Fill),
        )
        .spacing(s.space_s)
        .align_y(Alignment::End);
    if let Some(a) = action {
        head = head.push(a);
    }
    let mut col = Column::new()
        .push(
            container(head)
                .width(Length::Fill)
                .height(s.control_sm)
                .align_y(Vertical::Bottom),
        )
        .spacing(s.space_s)
        .width(Length::Fill);
    for b in blocks {
        col = col.push(b);
    }
    container(col)
        .padding(Padding {
            top: if first { 0.0 } else { s.space_md - s.space_s },
            ..Padding::ZERO
        })
        .width(Length::Fill)
        .into()
}

/// `.note`: an explanatory line under a group, 8px in.
fn note<'a>(words: &'a str) -> Element<'a, Message> {
    let s = ewe::theme::tokens().size;
    container(line(
        words,
        s.font_xs,
        s.line_xs,
        Weight::Normal,
        TextClass::Muted,
    ))
    .padding(Padding::from([0.0, s.space_s]))
    .into()
}

fn reading(app: &MailApp) -> Element<'_, Message> {
    let pictures = switch(app.settings.remote_images == "always")
        .on_toggle(|on| Message::SettingsPage(Msg::Pictures(on)));
    let mark = switch(app.settings.mark_read == "open")
        .on_toggle(|on| Message::SettingsPage(Msg::MarkRead(on)));
    group(
        "Reading",
        None,
        vec![well(vec![
            setting_row(
                Some("image"),
                "Always show pictures",
                Some((
                    "Pictures from the web tell the sender you opened the message. Off, each message asks first.".into(),
                    TextClass::Muted,
                )),
                vec![pictures.into()],
            ),
            setting_row(
                Some("mail-open"),
                "Mark as read when opened",
                Some((
                    "Off, a message stays unread until you mark it (u).".into(),
                    TextClass::Muted,
                )),
                vec![mark.into()],
            ),
        ])],
        true,
    )
}

fn signatures(app: &MailApp) -> Element<'_, Message> {
    let s = ewe::theme::tokens().size;
    if app.accounts.is_empty() {
        return group(
            "Signatures",
            None,
            vec![note("Signatures belong to accounts. Add one first.")],
            false,
        );
    }
    let page = &app.settings_page;
    let rows = app
        .accounts
        .iter()
        .map(|a| {
            let content = page.fields.get(&a.email).unwrap_or(&page.blank);
            let field = sig_field(content, &a.email);
            let field = Leave {
                content: field,
                on_leave: Message::SettingsPage(Msg::SigLeft(a.email.clone())),
            };
            // `.ewe-row--block`: the text over the field, 8px between
            let texts = Column::new()
                .push(
                    line(
                        a.email.clone(),
                        s.font_md,
                        s.line_md,
                        Weight::Normal,
                        TextClass::Primary,
                    )
                    .width(Length::Fill),
                )
                .push(
                    line(
                        "Added under what you write, once.",
                        s.font_xs,
                        s.line_xs,
                        Weight::Normal,
                        TextClass::Muted,
                    )
                    .width(Length::Fill),
                );
            container(
                Column::new()
                    .push(texts)
                    .push(Element::from(field))
                    .spacing(s.space_s)
                    .width(Length::Fill),
            )
            .padding(Padding::from([s.space_xs, s.space_s]))
            .width(Length::Fill)
            .into()
        })
        .collect();
    group("Signatures", None, vec![well(rows)], false)
}

/// An address's signature field (tests click it).
pub fn sig_id(email: &str) -> Id {
    Id::from(format!("signature:{email}"))
}

/// The signature box (`.ewe-input--multiline.sig`, `rows="2"`): two lines
/// tall at least, 8px inside its 1px edge (iced's text editor adds its
/// padding to its minimum height and its border takes no room — libewe's
/// textarea counts both into `min_rows`, 16px too tall); it grows with its
/// lines up to ten (0.1.0's box had a resize grip instead), then scrolls.
/// Tab leaves it.
fn sig_field<'a>(content: &'a text_editor::Content, email: &str) -> Element<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let email = email.to_string();
    text_editor(content)
        .placeholder("No signature")
        .size(s.font_md)
        .line_height(Pixels(s.line_md))
        .font(ewe::font::SANS)
        .padding(s.space_s + t.shape.field_border_width)
        .height(Length::Shrink)
        .min_height(2.0 * s.line_md)
        .max_height(10.0 * s.line_md)
        .wrapping(Wrapping::WordOrGlyph)
        .key_binding(|press| {
            if matches!(press.key, Key::Named(Named::Tab)) {
                None
            } else {
                Binding::from_key_press(press)
            }
        })
        .id(sig_id(&email))
        .on_action(move |act| Message::SettingsPage(Msg::Sig(email.clone(), Typed(act))))
        .class(ewe::theme::TextField::Default)
        .into()
}

fn accounts(app: &MailApp) -> Element<'_, Message> {
    let sm = ControlSize::Sm;
    let mut rows: Vec<Element<'_, Message>> = Vec::new();
    for a in &app.accounts {
        let gmail = a.kind == "gmail";
        let title = if a.name.is_empty() {
            a.email.clone()
        } else {
            format!("{} · {}", a.name, a.email)
        };
        let warn = a.state != "ok" && a.state != "connecting";
        let desc = format!(
            "{} · {}",
            if gmail { "Gmail" } else { "IMAP" },
            state_word(a)
        );
        let fix = match a.state.as_str() {
            "scope" => Some("Reconnect"),
            "auth" => Some("Sign in"),
            _ => None,
        };
        let trail = fix
            .map(|label| {
                let pane = if gmail { "google" } else { "mail" };
                vec![
                    button(label)
                        .size(sm)
                        .on_press(Message::OpenSync(pane.into()))
                        .into(),
                ]
            })
            .unwrap_or_default();
        rows.push(setting_row(
            Some(if gmail { "globe" } else { "at-sign" }),
            title,
            Some((
                desc,
                if warn {
                    TextClass::Tone(Tone::Warning)
                } else {
                    TextClass::Muted
                },
            )),
            trail,
        ));
    }
    if app.accounts.is_empty() {
        rows.push(setting_row(Some("mail"), "No accounts yet", None, vec![]));
    }
    let mut add: Vec<Element<'_, Message>> = Vec::new();
    if app.google.client && !app.google.signed_in {
        add.push(
            button("Connect Google")
                .size(sm)
                .on_press(Message::OpenSync("google".into()))
                .into(),
        );
    }
    add.push(
        button("Add a mail account")
            .size(sm)
            .on_press_maybe(app.sync_app.then(|| Message::OpenSync("mail".into())))
            .into(),
    );
    rows.push(setting_row(
        Some("plus"),
        "Accounts are added in ewe Sync",
        Some((
            "Gmail through Google, anything else with its servers and password.".into(),
            TextClass::Muted,
        )),
        add,
    ));
    let mut blocks = vec![well(rows)];
    if !app.sync_app {
        blocks.push(note(
            "ewe Sync isn’t installed. Install it with Komble to add accounts.",
        ));
    }
    let refresh = icon_btn(
        "refresh-cw",
        "Read again",
        sm,
        Look::Plain,
        Some(Message::RefreshAccounts),
    );
    group("Accounts", Some(refresh), blocks, false)
}

/// One key: what it does, its caps (`.ewe-row--dense`: 28px, 2px / 8px in).
fn key_row<'a>(keys: &'a str, what: &'a str) -> Element<'a, Message> {
    let s = ewe::theme::tokens().size;
    container(
        row![
            line(
                what,
                s.font_md,
                s.line_md,
                Weight::Normal,
                TextClass::Primary
            )
            .width(Length::Fill),
            kbd(keys.split('+')),
        ]
        .spacing(s.space_s)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([s.space_xxs, s.space_s]))
    .height(s.control_md)
    .center_y(s.control_md)
    .width(Length::Fill)
    .into()
}

/// `.keys`: a grid of columns at least 6 × `control-md` wide, 16px apart.
/// Every row but the first starts 2px down (`.ewe-list > .ewe-row +
/// .ewe-row`), so each line of the grid is 30px; the very first cell has no
/// such margin and is stretched to its line, its text 1px higher.
fn keys<'a>() -> Element<'a, Message> {
    let grid = responsive(|size| {
        let s = ewe::theme::tokens().size;
        let gap = s.space_md;
        let min = 6.0 * s.control_md;
        let n = (((size.width + gap) / (min + gap)).floor() as usize).max(1);
        let width = ((size.width - gap * (n - 1) as f32) / n as f32).max(0.0);
        let mut lines = Column::new().width(Length::Fill);
        for (li, chunk) in KEYS.chunks(n).enumerate() {
            let mut r = Row::new().spacing(gap);
            for (ci, (k, what)) in chunk.iter().enumerate() {
                let cell = key_row(k, what);
                let cell = if li == 0 && ci == 0 {
                    container(cell)
                        .height(s.control_md + s.space_xxs)
                        .center_y(s.control_md + s.space_xxs)
                } else {
                    container(cell).padding(Padding {
                        top: s.space_xxs,
                        ..Padding::ZERO
                    })
                };
                r = r.push(cell.width(width));
            }
            lines = lines.push(r);
        }
        lines.into()
    })
    .height(Length::Shrink);
    group("Keys", None, vec![well(vec![grid.into()])], false)
}

/// The page (`.page` in `.scroll`): at most 720px of content, left-aligned,
/// 24px in from the pane's sides, 32px under the last group.
pub fn view(app: &MailApp) -> Element<'_, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let side = s.space_md + s.space_s;
    // the pane's 1px edge takes room in CSS, not in iced (above the page,
    // or above the account banners when there are any)
    let edge = t.shape.border_1;
    let banners = app.accounts.iter().any(|a| {
        matches!(
            a.state.as_str(),
            "offline" | "auth" | "keyring" | "scope" | "error"
        )
    });
    // `.ewe-headerbar--page`: 22/28 semibold, 16px above, 12px under
    let head = container(line(
        "Settings",
        s.font_2xl,
        s.line_2xl,
        Weight::Semibold,
        TextClass::Primary,
    ))
    .padding(Padding {
        top: s.space_md,
        bottom: s.space_s + s.space_xs,
        ..Padding::ZERO
    });
    let page = Column::new()
        .push(head)
        .push(reading(app))
        .push(signatures(app))
        .push(accounts(app))
        .push(keys())
        .spacing(s.space_s)
        .width(Length::Fill);
    scrollable(
        container(page)
            .padding(Padding {
                top: if banners { 0.0 } else { edge },
                right: side + edge,
                bottom: s.space_lg,
                left: side + edge,
            })
            .width(Length::Fill)
            .max_width(s.panel_lg + 5.0 * s.space_lg + 2.0 * (side + edge)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

// ── a field left ────────────────────────────────────────────────────────

/// Its content, and `on_leave` when the focus inside it goes (a click
/// elsewhere, Tab, Esc) or the window loses focus while it has it — the
/// textarea's `blur`, which iced's text editor does not report. (A libewe
/// ask: `textarea().on_blur`.)
struct Leave<'a> {
    content: Element<'a, Message>,
    on_leave: Message,
}

/// Whether the content held the focus after the last event.
#[derive(Default)]
struct Held(bool);

/// Is anything in the visited subtree focused?
struct FocusWithin(bool);

impl Operation for FocusWithin {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        self.0 |= state.is_focused();
    }
}

impl Widget<Message, Theme, Renderer> for Leave<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Held>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Held::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let mut within = FocusWithin(false);
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, &mut within);
        let held = tree.state.downcast_mut::<Held>();
        let window_left = matches!(event, Event::Window(window::Event::Unfocused));
        if held.0 && (!within.0 || window_left) {
            shell.publish(self.on_leave.clone());
        }
        held.0 = within.0;
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a> From<Leave<'a>> for Element<'a, Message> {
    fn from(l: Leave<'a>) -> Self {
        Element::new(l)
    }
}
