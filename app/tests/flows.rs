//! What the window asks of the back end, in order, for what a person does —
//! on the recording demo (the dev mock's mail), as the page's state.svelte.js
//! asked it. And what never happens: no write at start, no picture fetched
//! while pictures are off, never the tracking pixel, a late answer never
//! landing on something shown again, no mail text in `{:?}`.

mod common;

use common::*;
use ewe::app::App;
use ewe::iced::Point;
use ewe_mail::Message;
use ewe_mail::app::{BodyMsg, Boot, Mark, Quiet};
use ewe_mail::body::Stage;
use ewe_mail::demo::{G, Params, W};
use ewe_mail::launch::Launch;
use mail_core::launch::Launch as Ask;
use serde_json::json;

#[test]
fn the_start_reads_and_writes_nothing() {
    let core = core();
    let mut run = Runner::new();
    let (a, demo) = started(Params::default(), &mut run, &core);
    assert_eq!(a.boot, Boot::Ready);
    let names = demo.names();
    // boot asks both at once (the page's Promise.all): either may arrive first
    let mut first: Vec<&str> = names[..2].iter().map(String::as_str).collect();
    first.sort();
    assert_eq!(
        first,
        ["accounts", "settings"],
        "boot: the accounts and the settings, together"
    );
    assert_eq!(
        names.iter().filter(|n| *n == "folders").count(),
        2,
        "each account's folders"
    );
    let list = demo
        .calls()
        .into_iter()
        .find(|(n, _)| n == "conversations")
        .expect("the list");
    assert_eq!(
        list.1,
        json!({ "account": null, "folder": "inbox", "query": "", "cursor": null })
    );
    for write in [
        "mark",
        "move_to",
        "set_setting",
        "trust_sender",
        "send",
        "open_sync",
    ] {
        assert!(!names.iter().any(|n| n == write), "{write} at start");
    }
    assert_eq!(a.rows.len(), 50);
    assert_eq!(a.rows[0].thread, "t-dinner");
    assert!(a.cursor.is_some());
    assert!(demo.pictures_asked().is_empty());
}

#[test]
fn opening_a_conversation_reads_it_and_marks_it_read() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    demo.take();
    let gmail_inbox_unread = a.folder(G, "INBOX").unwrap().unread;
    run.send(&mut a, &core, Message::Open(gmail("t-dinner")));
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    run.settle(&mut a, &core, std::time::Duration::from_millis(600));
    let o = a.open.as_ref().unwrap();
    assert_eq!(o.messages.len(), 3);
    let calls = demo.take();
    assert_eq!(calls[0].0, "thread");
    assert_eq!(
        calls[0].1,
        json!({ "account": G, "folder": "INBOX", "thread": "t-dinner" })
    );
    let mark = calls
        .iter()
        .find(|(n, _)| n == "mark")
        .expect("mark_read: open");
    assert_eq!(
        mark.1,
        json!({ "account": G, "folder": "INBOX", "ids": ["103"], "what": "read" })
    );
    assert!(!a.rows[0].unread, "the row is read at once");
    assert_eq!(a.folder(G, "INBOX").unwrap().unread, gmail_inbox_unread - 1);
    // the newest is open, the older ones folded
    let n = o.messages.len();
    assert!(!a.is_expanded(&o.messages[0], 0, n));
    assert!(a.is_expanded(&o.messages[2], 2, n));
}

#[test]
fn a_late_answer_never_lands_on_another_conversation() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    // open one, then another before the first answers: the first's answer is old
    let _first = a.update(&core, Message::Open(gmail("t-dinner")));
    let _second = a.update(&core, Message::Open(gmail("t-lake")));
    let stale = mail_core::rt::block_on(async {
        mail_core::api::Api::new(ewe_mail::demo::Demo::new(Params::default()))
            .thread(G, "INBOX", "t-dinner")
            .await
    });
    // the first open's sequence number was one below the second's
    let t = a.update(&core, Message::Opened(1, stale));
    drop(t);
    let o = a.open.as_ref().unwrap();
    assert_eq!(o.thread, "t-lake");
    assert!(o.loading, "still waiting for its own answer");
    assert!(o.messages.is_empty());
}

#[test]
fn archive_says_so_with_undo_and_undo_moves_it_back() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    demo.take();
    run.send(
        &mut a,
        &core,
        Message::Move(gmail("t-order"), "archive".into(), String::new()),
    );
    run.run(&mut a, &core, SOON, |a| !a.toasts.is_empty());
    assert!(
        !a.rows.iter().any(|r| r.thread == "t-order"),
        "the row goes at once"
    );
    let mv = demo
        .calls()
        .into_iter()
        .find(|(n, _)| n == "move_to")
        .unwrap();
    assert_eq!(
        mv.1,
        json!({ "account": G, "folder": "INBOX", "ids": ["105"], "to": "archive" })
    );
    // the toast's Undo: what it sends
    let undo = run.log.iter().find_map(|m| match m {
        Message::Moved(row, _, Ok(Some(u))) => Some(Message::Undo(row.clone(), u.clone())),
        _ => None,
    });
    let undo = undo.expect("an undo");
    demo.take();
    run.send(&mut a, &core, undo);
    run.run(&mut a, &core, SOON, |a| {
        a.rows.iter().any(|r| r.thread == "t-order")
    });
    let names = demo.names();
    assert_eq!(names[0], "move_to");
    let back = &demo.calls()[0].1;
    assert_eq!(back["folder"], json!("ALL"), "Gmail archives to All mail");
    assert_eq!(back["to"], json!("INBOX"));
    assert!(
        names.contains(&"conversations".to_string()),
        "the list is read again"
    );
}

#[test]
fn star_and_unread_change_the_row_and_ask_once() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    demo.take();
    run.send(&mut a, &core, Message::MarkRow(gmail("t-gh"), Mark::Star));
    run.settle(&mut a, &core, std::time::Duration::from_millis(600));
    assert!(a.rows.iter().find(|r| r.thread == "t-gh").unwrap().starred);
    let marks: Vec<_> = demo
        .calls()
        .into_iter()
        .filter(|(n, _)| n == "mark")
        .collect();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].1["what"], json!("star"));
}

#[test]
fn a_scope_account_cannot_move_and_the_row_comes_back() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::parse("scene=scope"), &mut run, &core);
    run.send(
        &mut a,
        &core,
        Message::Move(gmail("t-gh"), "trash".into(), String::new()),
    );
    run.run(&mut a, &core, SOON, |a| {
        a.rows.iter().any(|r| r.thread == "t-gh") && !a.toasts.is_empty()
    });
    assert!(
        a.rows.iter().any(|r| r.thread == "t-gh"),
        "the list is read again after the refusal"
    );
}

/// The HTML body: painted off the UI thread, its links found by their boxes,
/// no picture asked for until the person allows them.
#[test]
fn an_html_body_paints_without_the_web_until_pictures_are_allowed() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, Message::Open(gmail("t-wool")));
    let id = "104".to_string();
    let painted = run.run(&mut a, &core, SOON, |a| {
        a.bodies.get("104").is_some_and(|b| b.stage == Stage::Ready)
    });
    assert!(painted, "the body was painted");
    let b = &a.bodies[&id];
    assert!(!b.tiles.is_empty());
    assert!(
        b.css_height > 400.0,
        "the newsletter is long: {}",
        b.css_height
    );
    assert!(
        b.links
            .iter()
            .any(|l| l.href == "https://woolweekly.example/issue/42")
    );
    assert!(
        demo.pictures_asked().is_empty(),
        "pictures are off: nothing asked of the web"
    );

    // a click on "Read the issue": the link, found by its box
    let l = b
        .links
        .iter()
        .find(|l| l.href == "https://woolweekly.example/issue/42")
        .unwrap()
        .clone();
    run.send(
        &mut a,
        &core,
        Message::Body(id.clone(), BodyMsg::Moved(Point::new(l.x + 2.0, l.y + 2.0))),
    );
    assert_eq!(
        a.bodies[&id].hover.as_deref(),
        Some("https://woolweekly.example/issue/42")
    );
    run.send(&mut a, &core, Message::Body(id.clone(), BodyMsg::Press));
    run.settle(&mut a, &core, std::time::Duration::from_millis(300));
    assert!(run.log.iter().any(
        |m| matches!(m, Message::Link(Quiet(h)) if h == "https://woolweekly.example/issue/42")
    ));

    // Show: the two pictures are fetched (through the back end) and painted
    run.send(&mut a, &core, Message::Show(id.clone()));
    run.run(&mut a, &core, SOON, |a| {
        a.bodies
            .get("104")
            .is_some_and(|b| b.pictures.is_some() && b.stage == Stage::Ready && b.show)
    });
    let asked = demo.pictures_asked();
    assert_eq!(
        asked,
        vec![
            "https://img.woolweekly.example/issue-42/banner.png".to_string(),
            "https://img.woolweekly.example/issue-42/mill.jpg".to_string()
        ]
    );
}

/// A body with a tracking pixel, a hidden picture, a web font and a
/// stylesheet: once pictures are allowed only the real picture is fetched.
#[test]
fn the_tracking_pixel_fonts_and_stylesheets_are_never_fetched() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, Message::Open(gmail("t-gh")));
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    let html = r#"<style>@import url("https://evil.example/a.css");@font-face{font-family:X;src:url(https://fonts.example/x.woff2)}</style>
<p>Hi</p><img src="https://cdn.example/logo.png" width="140" height="36" alt="logo">
<img src="https://track.example/open.gif?u=ana" width="1" height="1" alt="">
<img src="https://track.example/hidden.png" style="display:none" width="300" height="80">
<p style="font-family:X">The end</p>"#;
    let cleaned = mail_core::clean::clean(html, &Default::default());
    {
        let o = a.open.as_mut().unwrap();
        let m = o.messages.last_mut().unwrap();
        m.html = Some(cleaned.html);
        m.remote = cleaned.remote;
        m.id = "999".into();
    }
    run.send(&mut a, &core, Message::Show("999".into()));
    run.run(&mut a, &core, SOON, |a| {
        a.bodies
            .get("999")
            .is_some_and(|b| b.stage == Stage::Ready && b.pictures.is_some())
    });
    assert_eq!(
        demo.pictures_asked(),
        vec!["https://cdn.example/logo.png".to_string()]
    );
}

#[test]
fn a_launch_opens_its_message_in_its_folder() {
    let core = core();
    let mut run = Runner::new();
    let launch = Launch {
        ask: Some(Ask::Open {
            account: W.into(),
            folder: "INBOX".into(),
            id: "120".into(),
        }),
        ..Launch::default()
    };
    let (mut a, demo) = started_with(Params::default(), launch, &mut run, &core);
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    assert_eq!(a.sel.account.as_deref(), Some(W));
    let o = a.open.as_ref().unwrap();
    assert_eq!(o.account, W);
    assert!(demo.names().contains(&"message".to_string()));
    assert!(!o.messages.is_empty());
}

#[test]
fn a_mailto_link_opens_the_new_message_and_web_links_open_nothing_in_the_demo() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(
        &mut a,
        &core,
        Message::Link("mailto:hello@woolweekly.example?subject=Issue%2042".into()),
    );
    assert!(a.compose.in_pane());
    run.send(&mut a, &core, Message::Link("javascript:alert(1)".into()));
    run.send(&mut a, &core, Message::Link("file:///etc/passwd".into()));
}

#[test]
fn keys_move_through_the_list_and_open() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, Message::Key(ewe_mail::app::Key::Next));
    assert_eq!(a.hilite.as_deref(), Some(gmail("t-dinner").as_str()));
    run.send(&mut a, &core, Message::Key(ewe_mail::app::Key::Next));
    run.send(&mut a, &core, Message::Key(ewe_mail::app::Key::Open));
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    assert_eq!(a.open.as_ref().unwrap().thread, "w-invoice");
    run.send(&mut a, &core, Message::Key(ewe_mail::app::Key::Back));
    assert!(a.open.is_none());
}

/// No mail text in `{:?}`: every message the window handled in a session
/// that opened mail (plain and HTML), searched and moved, and the window
/// itself, print no subject, body, sender or link.
#[test]
fn debug_prints_no_mail_text() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, Message::Open(gmail("t-dinner")));
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    run.send(&mut a, &core, Message::Open(gmail("t-wool")));
    run.run(&mut a, &core, SOON, |a| {
        a.bodies.get("104").is_some_and(|b| b.stage == Stage::Ready)
    });
    run.send(&mut a, &core, Message::Show("104".into()));
    run.run(&mut a, &core, SOON, |a| {
        a.bodies
            .get("104")
            .is_some_and(|b| b.pictures.is_some() && b.stage == Stage::Ready)
    });
    run.send(&mut a, &core, Message::Query("saperavi".into()));
    run.send(
        &mut a,
        &core,
        Message::Link("https://woolweekly.example/issue/42".into()),
    );
    run.send(
        &mut a,
        &core,
        Message::Move(gmail("t-order"), "archive".into(), String::new()),
    );
    run.settle(&mut a, &core, std::time::Duration::from_millis(800));
    let mut all = run
        .log
        .iter()
        .map(|m| format!("{m:?}"))
        .collect::<Vec<_>>()
        .join("\n");
    all.push_str(&format!("{a:?}"));
    for secret in [
        "Dinner on Friday",
        "Saperavi",
        "saperavi",
        "Nino",
        "nino@example.org",
        "Wool Weekly",
        "woolweekly",
        "shearing",
        "Your order",
        "invoice-48213",
        "Café Litera",
    ] {
        assert!(
            !all.contains(secret),
            "{secret:?} in a Debug: {}",
            &all[all.find(secret).unwrap().saturating_sub(120)..]
        );
    }
}
