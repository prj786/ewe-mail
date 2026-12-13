//! The three phase-2 slices in one window (phase 3): find, select and copy
//! in an open mail; a reply carrying the signature the Settings page just
//! wrote; Escape's order (the find bar, then compose's rules); the Settings
//! page left by a launch handed over; and the network gate after the merge —
//! find, selection and tiles painted on demand ask nothing of the web, and
//! Show asks for exactly the pictures a person can see.

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use ewe::app::{App, Args};
use ewe::iced::Task;
use ewe::iced::futures::StreamExt;
use ewe::iced::widget::text_editor::{Action, Edit};
use ewe_mail::app::{Key, Route};
use ewe_mail::body::Stage;
use ewe_mail::compose::{Mode, Msg as Compose};
use ewe_mail::demo::{Params, W};
use ewe_mail::find::Msg as Find;
use ewe_mail::settings::{Msg as Page, Typed};
use ewe_mail::{MailApp, Message};
use iced_runtime::Action as Run;
use serde_json::{Value, json};

const WORK: &str = "ana@lomidze.studio";

/// One test at a time: the painter is the process's (find.rs' rule).
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn writes(demo: &ewe_mail::demo::Demo) -> Vec<(String, Value)> {
    demo.calls()
        .into_iter()
        .filter(|(n, _)| n == "set_setting")
        .map(|(_, a)| {
            (
                a["key"].as_str().unwrap_or_default().into(),
                a["value"].clone(),
            )
        })
        .collect()
}

/// Open a conversation and wait for its newest body.
fn open(a: &mut MailApp, run: &mut Runner, core: &ewe::app::Core, key: String) -> String {
    run.send(a, core, Message::Open(key));
    run.run(a, core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
            && a.open
                .as_ref()
                .and_then(|o| o.messages.last())
                .is_some_and(|m| {
                    m.html.is_none() || a.bodies.get(&m.id).is_some_and(|b| b.stage == Stage::Ready)
                })
    });
    a.open.as_ref().unwrap().messages.last().unwrap().id.clone()
}

/// What a task writes to the clipboard.
fn clipboard(t: Task<Message>) -> Option<String> {
    let s = iced_runtime::task::into_stream(t)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut s = s;
        let deadline = tokio::time::Instant::now() + SOON;
        loop {
            match tokio::time::timeout_at(deadline, s.next()).await {
                Ok(Some(Run::Clipboard(iced_runtime::clipboard::Action::Write {
                    contents,
                    ..
                }))) => return Some(contents),
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return None,
            }
        }
    })
}

#[test]
fn open_a_mail_find_select_and_copy() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    let id = open(&mut a, &mut run, &core, gmail("t-wool"));
    // Ctrl+F, as the key subscription reads it
    let ctrl = ewe::iced::keyboard::Modifiers::CTRL;
    let f = ewe::iced::keyboard::Key::Character("f".into());
    let open_find = ewe_mail::find::key_for(&f, ctrl, false).unwrap();
    run.send(&mut a, &core, Message::Find(open_find));
    run.send(&mut a, &core, Message::Find(Find::Query("omalo".into())));
    let seq = a.find.seq;
    run.run(&mut a, &core, SOON, |a| {
        a.bodies
            .get(&id)
            .is_some_and(|b| b.found.as_ref().is_some_and(|f| f.0 == seq))
    });
    assert!(a.find.shown(&a));
    assert!(
        ewe_mail::find::count(&a).1 >= 1,
        "Omalo is in the newsletter"
    );
    // Escape closes the bar; the current match becomes the selection
    run.send(&mut a, &core, Message::Key(Key::Back));
    assert!(!a.find.shown(&a));
    assert!(a.open.is_some(), "Escape closed only the find bar");
    run.run(&mut a, &core, SOON, |a| {
        a.bodies.get(&id).is_some_and(|b| !b.selection.is_empty())
    });
    run.settle(&mut a, &core, Duration::from_millis(100));
    let c = ewe::iced::keyboard::Key::Character("c".into());
    let copy = ewe_mail::find::key_for(&c, ctrl, false).unwrap();
    let copied = clipboard(<MailApp as App>::update(&mut a, &core, Message::Find(copy)));
    assert_eq!(copied.as_deref(), Some("Omalo"));
    assert!(demo.pictures_asked().is_empty(), "nothing asked of the web");
}

#[test]
fn a_signature_written_in_settings_is_the_one_a_reply_carries() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, Message::ToggleSettings);
    demo.take();
    run.send(
        &mut a,
        &core,
        Message::SettingsPage(Page::Sig(WORK.into(), Typed(Action::SelectAll))),
    );
    run.send(
        &mut a,
        &core,
        Message::SettingsPage(Page::Sig(
            WORK.into(),
            Typed(Action::Edit(Edit::Paste(Arc::new("Ana B.\nStudio".into())))),
        )),
    );
    // the rail's Settings again: the page goes, the signature is written
    run.send(&mut a, &core, Message::ToggleSettings);
    run.run(&mut a, &core, SOON, |a| {
        !a.settings_page.busy("signatures.ana@lomidze.studio")
    });
    assert_eq!(
        writes(&demo),
        vec![(
            "signatures.ana@lomidze.studio".into(),
            json!("Ana B.\nStudio")
        )],
        "written once (the rail's flush and the route's are one write)"
    );

    // a reply from the work account carries it, once, before the quote
    let id = open(&mut a, &mut run, &core, format!("{W}|INBOX|w-lunch"));
    run.send(
        &mut a,
        &core,
        Message::Compose(Compose::Reply(id, Mode::Reply)),
    );
    let d = a.compose.draft.as_ref().unwrap();
    assert!(
        d.text.starts_with("\n\n-- \nAna B.\nStudio\n\nOn "),
        "{:?}",
        d.text.len()
    );
    assert_eq!(d.text.matches("-- \n").count(), 1);

    // Escape: the find bar first, then compose's rule (an untouched reply goes)
    run.send(&mut a, &core, Message::Find(Find::Open));
    assert!(a.find.shown(&a));
    run.send(&mut a, &core, Message::Key(Key::Back));
    assert!(!a.find.shown(&a));
    assert!(
        a.compose.draft.is_some(),
        "the reply stays while the bar closes"
    );
    run.send(&mut a, &core, Message::Key(Key::Back));
    assert!(a.compose.draft.is_none(), "an untouched reply goes on Esc");
    assert!(a.open.is_some(), "the conversation stays");
    assert!(demo.names().iter().all(|n| n != "send"), "nothing sent");
}

#[test]
fn a_launch_handed_over_on_settings_writes_the_signature_being_typed() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, Message::ToggleSettings);
    demo.take();
    run.send(
        &mut a,
        &core,
        Message::SettingsPage(Page::Sig(
            WORK.into(),
            Typed(Action::Edit(Edit::Paste(Arc::new("\n(typed)".into())))),
        )),
    );
    // a mailto: link from another app while the field still has the focus
    let args = Args::parse(vec!["mailto:nino@example.org".into()], PathBuf::from("/"));
    let t = a.activate(&core, args);
    run.push(t);
    assert_eq!(a.route, Route::Mail);
    assert!(
        a.compose.draft.is_some(),
        "the link's message is being written"
    );
    run.run(&mut a, &core, SOON, |a| {
        !a.settings_page.busy("signatures.ana@lomidze.studio")
    });
    let w = writes(&demo);
    assert_eq!(w.len(), 1, "{:?}", w.len());
    assert_eq!(w[0].0, "signatures.ana@lomidze.studio");
    assert!(w[0].1.as_str().unwrap().contains("(typed)"));
}

#[test]
fn the_gate_after_the_merge_asks_only_for_the_pictures_shown() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    // the heavy newsletter: a web font, an @import, eight pictures, a pixel
    let id = open(&mut a, &mut run, &core, format!("{W}|Newsletters|w-heavy"));
    // find, select, copy, scroll the tiles: still nothing from the web
    run.send(&mut a, &core, Message::Find(Find::Open));
    run.send(&mut a, &core, Message::Find(Find::Query("knit".into())));
    let seq = a.find.seq;
    run.run(&mut a, &core, SOON, |a| {
        a.bodies
            .get(&id)
            .is_some_and(|b| b.found.as_ref().is_some_and(|f| f.0 == seq))
    });
    run.send(&mut a, &core, Message::Find(Find::Next));
    run.send(&mut a, &core, Message::Find(Find::Close));
    run.settle(&mut a, &core, Duration::from_millis(300));
    assert!(demo.pictures_asked().is_empty(), "pictures are off");

    // Show: the eight pictures, never the tracking pixel, a font or a sheet
    run.send(&mut a, &core, Message::Show(id.clone()));
    run.run(&mut a, &core, SOON, |a| {
        a.bodies
            .get(&id)
            .is_some_and(|b| b.pictures.is_some() && b.stage == Stage::Ready && b.show)
    });
    let mut asked = demo.pictures_asked();
    asked.sort();
    let want: Vec<String> = [
        "hero.jpg", "logo.png", "p1.jpg", "p2.jpg", "p3.jpg", "s-fb.png", "s-ig.png", "s-x.png",
    ]
    .iter()
    .map(|n| format!("https://cdn.shop.example/{n}"))
    .collect();
    assert_eq!(asked, want);
    assert!(asked.iter().all(|u| !u.contains("track.")));
    // a find on the painted pictures asks nothing more
    run.send(&mut a, &core, Message::Find(Find::Open));
    run.send(&mut a, &core, Message::Find(Find::Query("sale".into())));
    run.settle(&mut a, &core, Duration::from_millis(500));
    assert_eq!(demo.pictures_asked().len(), 8);
}
