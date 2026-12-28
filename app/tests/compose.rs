//! Writing mail, on the recording demo (the dev mock's mail) — what the
//! window asks the back end, in order, for what a person writes: the exact
//! `send` calls; the quote of a reply, a reply all and a forward as 0.1.0
//! wrote it; Undo that really cancels; a failed send that keeps the draft;
//! drafts kept across a closed window; 0.1.0's drafts imported once from a
//! fixture of WebKit's localStorage (read-only); and no mail text in `{:?}`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::*;
use ewe::app::App;
use ewe::iced::widget::text_editor::{Action, Edit};
use ewe::widget::ToastEvent;
use ewe_mail::Message;
use ewe_mail::app::Quiet;
use ewe_mail::compose::{FieldKey, FieldMsg, Format, LinkMsg, Mode, Msg, Store, Typed, Which};
use ewe_mail::demo::{G, Params, W};
use mail_core::launch::Launch as Ask;
use serde_json::{Value, json};

fn c(m: Msg) -> Message {
    Message::Compose(m)
}

fn typed(s: &str) -> Message {
    c(Msg::Body(Typed(Action::Edit(Edit::Paste(Arc::new(
        s.to_string(),
    ))))))
}

fn to(w: Which, s: &str) -> Message {
    c(Msg::Field(w, FieldMsg::Input(Quiet(s.to_string()))))
}

fn key(w: Which, k: FieldKey) -> Message {
    c(Msg::Field(w, FieldMsg::Key(k)))
}

/// The `send` calls asked so far: their drafts.
fn sends(demo: &ewe_mail::demo::Demo) -> Vec<Value> {
    demo.calls()
        .into_iter()
        .filter(|(n, _)| n == "send")
        .map(|(_, a)| a["draft"].clone())
        .collect()
}

/// A fresh folder for a test (removed by the test).
fn scratch(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "ewe-mail-compose-{}-{}-{name}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The window with "Dinner on Friday" open (t-dinner: Nino's 103 newest).
fn dinner(run: &mut Runner, core: &ewe::app::Core) -> (ewe_mail::MailApp, ewe_mail::demo::Demo) {
    let (mut a, demo) = started(Params::default(), run, core);
    run.send(&mut a, core, Message::Open(gmail("t-dinner")));
    run.run(&mut a, core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    run.settle(&mut a, core, Duration::from_millis(300));
    demo.take();
    (a, demo)
}

#[test]
fn a_new_message_goes_after_undo_s_time_exactly_as_written() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    demo.take();
    run.send(&mut a, &core, c(Msg::New));
    let d = a.compose.draft.as_ref().expect("a new message");
    assert_eq!(d.mode, Mode::New);
    assert!(!d.inline && a.compose.in_pane());
    assert_eq!(d.account, G, "From: the first account that can send");
    assert_eq!(d.text, "", "Gmail has no signature");
    // a comma ends an address; a name and an address make a chip too
    run.send(&mut a, &core, to(Which::To, "nino@example.org,"));
    run.send(
        &mut a,
        &core,
        to(Which::To, "Dato Gelashvili <dato.gelashvili@example.org>"),
    );
    run.send(&mut a, &core, key(Which::To, FieldKey::Enter));
    run.send(&mut a, &core, c(Msg::Subject(Quiet("Saturday".into()))));
    run.send(&mut a, &core, typed("Are you around on Saturday?"));
    let d = a.compose.draft.as_ref().unwrap();
    assert_eq!(d.to.len(), 2);
    assert_eq!(d.to[1].name, "Dato Gelashvili");
    run.send(&mut a, &core, c(Msg::Send));
    assert!(a.compose.draft.is_none(), "the form goes at once");
    assert_eq!(a.compose.outbox.len(), 1, "held for Undo");
    assert_eq!(a.toasts.ids().count(), 1, "Sending to … with Undo");
    run.settle(&mut a, &core, Duration::from_millis(500));
    assert!(
        sends(&demo).is_empty(),
        "nothing is sent while Undo can take it back"
    );
    // Undo's five seconds, really
    run.run(&mut a, &core, Duration::from_secs(8), |a| {
        a.compose.outbox.is_empty() && a.compose.sending.is_empty()
    });
    let sent = sends(&demo);
    assert_eq!(sent.len(), 1, "sent once");
    assert_eq!(
        sent[0],
        json!({
            "account": G,
            "to": [
                { "name": "", "email": "nino@example.org" },
                { "name": "Dato Gelashvili", "email": "dato.gelashvili@example.org" }
            ],
            "cc": [], "bcc": [],
            "subject": "Saturday",
            "text": "Are you around on Saturday?",
            "reply": null,
            "forward": false,
            "attachments": []
        })
    );
    assert!(a.compose.drafts.is_empty(), "a sent message is no draft");
}

#[test]
fn undo_takes_it_back_before_the_back_end_hears_of_it() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    run.send(&mut a, &core, to(Which::To, "nino@example.org,"));
    run.send(&mut a, &core, typed("Hello"));
    let id = a.compose.draft.as_ref().unwrap().id.clone();
    run.send(&mut a, &core, c(Msg::Send));
    // the toast's Undo, as a click on it
    let toast = a.toasts.ids().next().expect("the toast");
    run.send(&mut a, &core, Message::Toast(ToastEvent::Action(toast)));
    run.run(&mut a, &core, SOON, |a| a.compose.draft.is_some());
    let d = a.compose.draft.as_ref().expect("the message is back");
    assert_eq!(d.id, id);
    assert_eq!(d.text, "Hello");
    assert!(a.compose.outbox.is_empty());
    // Undo's time runs out: nothing waits, nothing goes
    run.send(&mut a, &core, c(Msg::Flush(id.clone())));
    run.settle(&mut a, &core, Duration::from_millis(300));
    assert!(sends(&demo).is_empty(), "undone: never sent");
    // sent again: Send twice (a double Ctrl+Enter) holds it once, sends it once
    run.send(&mut a, &core, c(Msg::Send));
    run.send(&mut a, &core, c(Msg::CtrlEnter));
    assert_eq!(a.compose.outbox.len(), 1, "one message held");
    run.send(&mut a, &core, c(Msg::Flush(id.clone())));
    run.send(&mut a, &core, c(Msg::Flush(id.clone())));
    run.run(&mut a, &core, SOON, |a| a.compose.sending.is_empty());
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert_eq!(sends(&demo).len(), 1, "one send call");
}

#[test]
fn nothing_goes_without_someone_to_send_it_to() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    run.send(&mut a, &core, typed("Hello"));
    // half an address stays half: no chip
    run.send(&mut a, &core, to(Which::To, "nino"));
    run.send(&mut a, &core, c(Msg::Send));
    assert!(a.compose.draft.is_some(), "the form stays");
    assert!(a.compose.outbox.is_empty());
    assert!(ewe_mail::compose::send_problem(&a, a.compose.draft.as_ref().unwrap()).is_some());
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert!(sends(&demo).is_empty());
}

#[test]
fn a_reply_quotes_the_message_as_0_1_0_did() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = dinner(&mut run, &core);
    run.send(&mut a, &core, c(Msg::Reply("103".into(), Mode::Reply)));
    let d = a.compose.draft.as_ref().expect("the reply");
    assert!(d.inline, "under the thread");
    assert_eq!(d.account, G);
    assert_eq!(
        d.to.iter().map(|p| p.email.as_str()).collect::<Vec<_>>(),
        ["nino@example.org"]
    );
    assert!(d.cc.is_empty());
    assert_eq!(d.subject, "Re: Dinner on Friday");
    assert_eq!(
        d.text,
        "\n\nOn Sun, 13 Dec 2026 at 10:16, Nino Abashidze wrote:\n\
         > Theirs — they have the Saperavi from Khashmi you liked. Dato is coming too, and maybe Mariam if she is back from Batumi.\n\
         >\u{20}\n\
         > See you Friday!\n\
         > Nino"
    );
    // a reply all: To Nino, Cc Dato (never me)
    run.send(&mut a, &core, c(Msg::Reply("103".into(), Mode::ReplyAll)));
    let d = a.compose.draft.as_ref().unwrap();
    assert_eq!(d.mode, Mode::ReplyAll);
    assert_eq!(
        d.to.iter().map(|p| p.email.as_str()).collect::<Vec<_>>(),
        ["nino@example.org"]
    );
    assert_eq!(
        d.cc.iter().map(|p| p.email.as_str()).collect::<Vec<_>>(),
        ["dato.gelashvili@example.org"]
    );
    assert!(d.show_cc, "Cc shows when it has someone");
    // a forward: nobody yet, the header block over the message
    run.send(&mut a, &core, c(Msg::Reply("103".into(), Mode::Forward)));
    let d = a.compose.draft.as_ref().unwrap();
    assert!(d.to.is_empty() && d.cc.is_empty());
    assert_eq!(d.subject, "Fwd: Dinner on Friday");
    assert!(
        d.text.starts_with(
            "\n\n---------- Forwarded message ----------\n\
             From: Nino Abashidze <nino@example.org>\n\
             Date: Sun, 13 Dec 2026 at 10:16\n\
             Subject: Re: Dinner on Friday\n\
             To: Ana Beridze <ana.beridze@gmail.com>\n\
             Cc: Dato Gelashvili <dato.gelashvili@example.org>\n\n\
             Theirs — they have the Saperavi"
        ),
        "{:?}",
        d.text.len()
    );
    assert!(d.text.ends_with("See you Friday!\nNino\n"));
    // the reply goes with what it answers; the forward with its attachments
    run.send(&mut a, &core, c(Msg::Reply("103".into(), Mode::Reply)));
    run.send(
        &mut a,
        &core,
        c(Msg::Body(Typed(Action::Edit(Edit::Paste(Arc::new(
            "Yes!".into(),
        )))))),
    );
    let id = a.compose.draft.as_ref().unwrap().id.clone();
    run.send(&mut a, &core, c(Msg::Send));
    run.send(&mut a, &core, c(Msg::Flush(id)));
    run.run(&mut a, &core, SOON, |a| a.compose.sending.is_empty());
    let sent = sends(&demo);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["reply"],
        json!({ "account": G, "folder": "INBOX", "id": "103" })
    );
    assert_eq!(sent[0]["forward"], json!(false));
    assert!(
        sent[0]["text"]
            .as_str()
            .unwrap()
            .starts_with("Yes!\n\nOn Sun, 13 Dec 2026 at 10:16")
    );
}

#[test]
fn the_signature_is_added_once_and_follows_from() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    // the work account signs "Ana Beridze / Lomidze Studio · Tbilisi"
    run.send(&mut a, &core, Message::Open(format!("{W}|INBOX|w-lunch")));
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    let newest = a.open.as_ref().unwrap().messages.last().unwrap().id.clone();
    run.send(&mut a, &core, c(Msg::Reply(newest, Mode::Reply)));
    let d = a.compose.draft.as_ref().unwrap();
    assert_eq!(
        d.account, W,
        "a reply goes out from the account that received it"
    );
    assert!(
        d.text
            .starts_with("\n\n-- \nAna Beridze\nLomidze Studio · Tbilisi\n\nOn "),
        "between what is written and the quote"
    );
    // a new message from Gmail, then From = the work account and back
    run.send(&mut a, &core, c(Msg::Escape));
    assert!(a.compose.draft.is_none(), "an untouched reply goes on Esc");
    run.send(&mut a, &core, c(Msg::New));
    run.send(&mut a, &core, typed("Hi"));
    run.send(&mut a, &core, c(Msg::From(W.into())));
    assert_eq!(
        a.compose.draft.as_ref().unwrap().text,
        "Hi\n\n-- \nAna Beridze\nLomidze Studio · Tbilisi"
    );
    run.send(&mut a, &core, c(Msg::From(G.into())));
    assert_eq!(a.compose.draft.as_ref().unwrap().text, "Hi");
    // a mixed-case account address finds its lower-cased signature
    if let Some(acc) = a.accounts.iter_mut().find(|x| x.id == W) {
        acc.email = "Ana@Lomidze.Studio".into();
    }
    run.send(&mut a, &core, c(Msg::From(W.into())));
    assert!(
        a.compose
            .draft
            .as_ref()
            .unwrap()
            .text
            .ends_with("Lomidze Studio · Tbilisi")
    );
}

#[test]
fn suggestions_chips_and_the_keys_of_an_address_field() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    demo.take();
    run.send(&mut a, &core, to(Which::To, "ni"));
    run.run(&mut a, &core, SOON, |a| {
        a.compose.draft.as_ref().unwrap().field(Which::To).open
    });
    assert_eq!(
        demo.take(),
        vec![("suggest".to_string(), json!({ "prefix": "ni" }))],
        "asked once the typing paused"
    );
    let f = a.compose.draft.as_ref().unwrap().field(Which::To);
    assert_eq!(f.options[0].email, "nino@example.org");
    // typing on: only the newest question's answer lands
    run.send(&mut a, &core, to(Which::To, "d"));
    run.send(&mut a, &core, to(Which::To, "da"));
    run.run(&mut a, &core, SOON, |a| {
        a.compose
            .draft
            .as_ref()
            .unwrap()
            .field(Which::To)
            .options
            .first()
            .is_some_and(|p| p.email.starts_with("dato"))
    });
    assert_eq!(
        demo.names().iter().filter(|n| *n == "suggest").count(),
        1,
        "one ask for the pause"
    );
    // Enter takes the lit one; the caret stays in the box
    run.send(&mut a, &core, key(Which::To, FieldKey::Enter));
    let d = a.compose.draft.as_ref().unwrap();
    assert_eq!(d.to.len(), 1);
    assert_eq!(d.to[0].name, "Dato Gelashvili");
    assert!(d.field(Which::To).text.is_empty() && !d.field(Which::To).open);
    // a space after a whole address makes a chip; Backspace takes it back
    run.send(&mut a, &core, to(Which::To, "luka@example.org"));
    run.send(&mut a, &core, key(Which::To, FieldKey::Space));
    assert_eq!(a.compose.draft.as_ref().unwrap().to.len(), 2);
    run.send(&mut a, &core, key(Which::To, FieldKey::Backspace));
    let d = a.compose.draft.as_ref().unwrap();
    assert_eq!(d.to.len(), 1);
    assert_eq!(d.field(Which::To).text, "luka@example.org");
    // leaving the field (the subject) makes a whole address a chip
    run.send(&mut a, &core, c(Msg::Subject(Quiet("Hi".into()))));
    assert_eq!(a.compose.draft.as_ref().unwrap().to.len(), 2);
    // a person already there is not suggested again
    run.send(&mut a, &core, to(Which::To, "dat"));
    run.run(&mut a, &core, Duration::from_millis(800), |_| false);
    assert!(
        a.compose
            .draft
            .as_ref()
            .unwrap()
            .field(Which::To)
            .options
            .iter()
            .all(|p| !p.email.starts_with("dato"))
    );
    // Esc in a box with words empties it; in an empty one it is the form's
    run.send(&mut a, &core, key(Which::To, FieldKey::Escape));
    assert!(
        a.compose
            .draft
            .as_ref()
            .unwrap()
            .field(Which::To)
            .text
            .is_empty()
    );
    run.send(&mut a, &core, key(Which::To, FieldKey::Escape));
    assert!(
        a.compose.draft.is_none(),
        "nothing written: Discard goes without asking"
    );
}

#[test]
fn files_come_by_the_picker_and_by_a_drop_and_go_as_tokens() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    demo.take();
    run.send(&mut a, &core, c(Msg::Attach));
    run.run(&mut a, &core, SOON, |a| {
        a.compose.draft.as_ref().unwrap().attachments.len() == 2
    });
    assert_eq!(
        demo.take(),
        vec![(
            "attach_offer".to_string(),
            json!({ "paths": ["/home/you/sketch-v3.pdf", "/home/you/garden.jpg"] })
        )]
    );
    // a drag over the window: the veil; dropped: attached
    use ewe::iced::Point;
    use ewe::transfer::{Action as Act, DropEvent, Payload};
    let win = ewe::iced::window::Id::unique();
    run.send(
        &mut a,
        &core,
        c(Msg::Drop(ewe_mail::compose::Dropped(DropEvent::Enter {
            window: win,
            position: Point::ORIGIN,
            mimes: vec!["text/uri-list".into()],
        }))),
    );
    assert!(a.compose.dropping, "the drop veil");
    run.send(
        &mut a,
        &core,
        c(Msg::Drop(ewe_mail::compose::Dropped(DropEvent::Drop {
            window: win,
            position: Point::ORIGIN,
            payload: Payload {
                paths: vec![PathBuf::from("/home/you/plan.pdf")],
                text: None,
            },
            action: Act::Copy,
        }))),
    );
    assert!(!a.compose.dropping);
    run.run(&mut a, &core, SOON, |a| {
        a.compose.draft.as_ref().unwrap().attachments.len() == 3
    });
    assert_eq!(
        demo.take(),
        vec![(
            "attach_dropped".to_string(),
            json!({ "paths": ["/home/you/plan.pdf"] })
        )]
    );
    run.send(&mut a, &core, c(Msg::RemoveFile(1)));
    run.send(&mut a, &core, to(Which::To, "nino@example.org,"));
    let id = a.compose.draft.as_ref().unwrap().id.clone();
    run.send(&mut a, &core, c(Msg::Send));
    // kept until it went: by name and size, never by token
    let kept = a
        .compose
        .drafts
        .iter()
        .find(|d| d.id == id)
        .expect("kept while held");
    assert_eq!(kept.attachments.len(), 2);
    let as_json = serde_json::to_string(kept).unwrap();
    assert!(!as_json.contains("tok-"), "no token in a kept draft");
    run.send(&mut a, &core, c(Msg::Flush(id)));
    run.run(&mut a, &core, SOON, |a| a.compose.sending.is_empty());
    let sent = sends(&demo);
    let tokens = sent[0]["attachments"].as_array().unwrap();
    assert_eq!(tokens.len(), 2);
    assert!(
        tokens
            .iter()
            .all(|t| t.as_str().unwrap().starts_with("tok-")),
        "files go by token, never by path"
    );
}

#[test]
fn a_failed_send_keeps_the_draft_and_edit_brings_it_back() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    run.send(&mut a, &core, to(Which::To, "nino@example.org,"));
    // devmock.js: a text with the word "fail" is refused by the server
    run.send(&mut a, &core, typed("This will fail."));
    let id = a.compose.draft.as_ref().unwrap().id.clone();
    run.send(&mut a, &core, c(Msg::Send));
    run.send(&mut a, &core, c(Msg::Flush(id.clone())));
    run.run(&mut a, &core, SOON, |a| a.compose.sending.is_empty());
    assert_eq!(sends(&demo).len(), 1);
    assert!(
        a.compose
            .drafts
            .iter()
            .any(|d| d.id == id && d.text == "This will fail."),
        "the draft is kept"
    );
    // the toast's Edit
    run.send(&mut a, &core, c(Msg::Reopen(id.clone())));
    run.run(&mut a, &core, SOON, |a| a.compose.draft.is_some());
    let d = a.compose.draft.as_ref().unwrap();
    assert_eq!(d.id, id);
    assert_eq!(d.to.len(), 1);
}

#[test]
fn a_reply_written_is_kept_when_the_thread_changes_and_an_empty_one_goes() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = dinner(&mut run, &core);
    run.send(&mut a, &core, c(Msg::Reply("103".into(), Mode::Reply)));
    // nothing written: another conversation simply replaces it
    run.send(&mut a, &core, Message::Open(gmail("t-lake")));
    assert!(a.compose.draft.is_none());
    assert!(
        a.compose.drafts.is_empty(),
        "an untouched reply is no draft"
    );
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    let newest = a.open.as_ref().unwrap().messages.last().unwrap().id.clone();
    run.send(&mut a, &core, c(Msg::Reply(newest, Mode::Reply)));
    run.send(&mut a, &core, typed("Lovely photos"));
    let toasts = a.toasts.ids().count();
    run.send(
        &mut a,
        &core,
        Message::Select(Some(W.into()), "INBOX".into()),
    );
    assert!(a.compose.draft.is_none(), "the folder changed under it");
    assert_eq!(a.compose.drafts.len(), 1, "kept");
    assert!(a.compose.drafts[0].text.starts_with("Lovely photos"));
    assert_eq!(
        a.toasts.ids().count(),
        toasts + 1,
        "Your reply was kept as a draft."
    );
    // Unsent drafts → back in the pane, on its own, with the Draft badge
    let id = a.compose.drafts[0].id.clone();
    run.send(&mut a, &core, c(Msg::Continue(id.clone())));
    let d = a.compose.draft.as_ref().unwrap();
    assert!(d.restored && !d.inline && a.compose.in_pane());
    assert_eq!(d.mode, Mode::Reply);
    // a new message being written stays when Esc is pressed outside it
    run.send(&mut a, &core, c(Msg::Escape));
    assert!(a.compose.draft.is_some());
    // the list's trash forgets it
    run.send(&mut a, &core, c(Msg::DropDraft(id)));
    assert!(a.compose.drafts.is_empty());
}

#[test]
fn a_mailto_launch_fills_the_form() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(
        &mut a,
        &core,
        c(Msg::Launch(Ask::Compose {
            to: vec![
                "Nino Abashidze <nino@example.org>".into(),
                "nino@example.org".into(),
            ],
            cc: vec!["dato.gelashvili@example.org".into()],
            bcc: vec![],
            subject: "Saturday".into(),
            body: "Nino,\n\n".into(),
        })),
    );
    let d = a.compose.draft.as_ref().unwrap();
    assert_eq!(d.to.len(), 1, "no duplicates");
    assert_eq!(d.cc.len(), 1);
    assert!(d.show_cc);
    assert_eq!(d.subject, "Saturday");
    assert_eq!(d.text, "Nino,\n\n");
}

#[test]
fn closing_the_window_sends_what_waits_for_undo() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    // one held for Undo, one already handed over
    for text in ["First", "Second"] {
        run.send(&mut a, &core, c(Msg::New));
        run.send(&mut a, &core, to(Which::To, "nino@example.org,"));
        run.send(&mut a, &core, typed(text));
        run.send(&mut a, &core, c(Msg::Send));
    }
    let first = a.compose.outbox[0].id.clone();
    let _out = a.update(&core, c(Msg::Flush(first)));
    assert_eq!(a.compose.drafts.len(), 2, "both kept until they went");
    ewe_mail::compose::closing(&mut a);
    let texts: Vec<String> = sends(&demo)
        .iter()
        .map(|d| d["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(texts.len(), 2, "the held one went before the window did");
    assert!(texts.contains(&"First".to_string()) && texts.contains(&"Second".to_string()));
    assert!(a.compose.outbox.is_empty());
    assert!(
        a.compose.drafts.is_empty(),
        "both went: no draft left behind"
    );
}

/// The demo, and at each `send` what the drafts file says at that moment.
struct Spy {
    demo: ewe_mail::demo::Demo,
    file: PathBuf,
    seen: Arc<std::sync::Mutex<Vec<String>>>,
}

impl mail_core::api::Backend for Spy {
    fn invoke(&self, cmd: &str, args: Value) -> mail_core::api::Answer {
        if cmd == "send"
            && let Ok(mut s) = self.seen.lock()
        {
            s.push(std::fs::read_to_string(&self.file).unwrap_or_default());
        }
        self.demo.invoke(cmd, args)
    }
}

/// Review finding 9: while the close is held, each message that went is
/// out of the drafts file before the next send starts — a kill mid-way must
/// not leave a sent message as unsent (sent twice at the next start).
#[test]
fn closing_writes_the_drafts_file_after_each_send() {
    let core = core();
    let dir = scratch("close-hold");
    let store = Store::at(dir.join("state"), None);
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    a.compose.store = Some(store.clone());
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    a.api = Some(mail_core::api::Api::new(Spy {
        demo: demo.clone(),
        file: store.file(),
        seen: seen.clone(),
    }));
    for text in ["Alpha one", "Bravo two", "Charlie three"] {
        run.send(&mut a, &core, c(Msg::New));
        run.send(&mut a, &core, to(Which::To, "nino@example.org,"));
        run.send(&mut a, &core, typed(text));
        run.send(&mut a, &core, c(Msg::Send));
    }
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert_eq!(a.compose.outbox.len(), 3, "all three wait out Undo");
    ewe_mail::compose::closing(&mut a);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3);
    // the file as each send began: the ones before it already gone
    let order: Vec<&str> = sends(&demo)
        .iter()
        .map(|d| d["text"].as_str().unwrap())
        .collect::<Vec<_>>()
        .into_iter()
        .map(|t| {
            if t.starts_with("Alpha") {
                "Alpha one"
            } else if t.starts_with("Bravo") {
                "Bravo two"
            } else {
                "Charlie three"
            }
        })
        .collect();
    for (i, file) in seen.iter().enumerate() {
        for gone in &order[..i] {
            assert!(!file.contains(gone), "{gone} still in the file at send {i}");
        }
    }
    let last = std::fs::read_to_string(store.file()).unwrap();
    assert!(order.iter().all(|t| !last.contains(t)), "none left");
    let _ = std::fs::remove_dir_all(&dir);
}

// ── drafts on disk ──────────────────────────────────────────────────────

#[test]
fn drafts_are_kept_across_a_closed_window_in_the_app_s_own_file() {
    let core = core();
    let dir = scratch("drafts");
    let state = dir.join("state");
    let store = Store::at(&state, None);
    {
        let mut run = Runner::new();
        let demo = ewe_mail::demo::Demo::new(Params::default());
        let mut a = ewe_mail::MailApp::new(
            Default::default(),
            Some(demo),
            ewe::iced::Size::new(1180.0, 760.0),
        );
        a.compose.store = Some(store.clone());
        let t = a.boot();
        run.push(t);
        run.run(&mut a, &core, SOON, |a| a.list_ready && !a.list_busy);
        run.send(&mut a, &core, c(Msg::New));
        run.send(&mut a, &core, to(Which::To, "nino@example.org,"));
        run.send(&mut a, &core, c(Msg::Subject(Quiet("Saturday".into()))));
        run.send(&mut a, &core, typed("Are you around?"));
        // kept once the typing pauses
        run.run(&mut a, &core, SOON, |_| {
            std::fs::read_to_string(store.file()).is_ok_and(|s| s.contains("Are you around?"))
        });
        run.settle(&mut a, &core, Duration::from_millis(300));
        a.compose.dropping = false;
    }
    let file = store.file();
    assert!(file.starts_with(&state));
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let raw = std::fs::read_to_string(&file).unwrap();
    assert!(raw.contains("\"imported\": true"));
    assert!(raw.contains("Are you around?"));
    // a new window: the draft is in Unsent drafts, and comes back whole
    let mut run = Runner::new();
    let demo = ewe_mail::demo::Demo::new(Params::default());
    let mut a = ewe_mail::MailApp::new(
        Default::default(),
        Some(demo),
        ewe::iced::Size::new(1180.0, 760.0),
    );
    a.compose.store = Some(Store::at(&state, None));
    let t = a.boot();
    run.push(t);
    run.run(&mut a, &core, SOON, |a| {
        !a.compose.drafts.is_empty() && a.list_ready
    });
    assert_eq!(a.compose.drafts.len(), 1);
    let id = a.compose.drafts[0].id.clone();
    run.send(&mut a, &core, c(Msg::Continue(id)));
    let d = a.compose.draft.as_ref().unwrap();
    assert!(d.restored);
    assert_eq!(d.subject, "Saturday");
    assert_eq!(d.text, "Are you around?");
    assert_eq!(d.to[0].email, "nino@example.org");
    let _ = std::fs::remove_dir_all(&dir);
}

/// WebKit's localStorage table, with 0.1.0's drafts in it as WebKit writes a
/// value: UTF-16, little-endian.
fn webkit_fixture(file: &Path, drafts: &Value) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let db = rusqlite::Connection::open(file).unwrap();
    db.execute_batch(
        "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL);",
    )
    .unwrap();
    let utf16: Vec<u8> = drafts
        .to_string()
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    db.execute(
        "INSERT INTO ItemTable (key, value) VALUES (?1, ?2)",
        rusqlite::params!["ewe-mail.drafts", utf16],
    )
    .unwrap();
    db.execute(
        "INSERT INTO ItemTable (key, value) VALUES ('other', x'00')",
        [],
    )
    .unwrap();
}

fn listing(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push((p.clone(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn drafts_of_0_1_0_are_imported_once_and_webkit_s_files_are_never_touched() {
    let dir = scratch("webkit");
    let webkit = dir.join("io.github.prj786.ewe-mail");
    // the per-origin layout (WebKitGTK 2.40+) and the older one, side by side
    webkit_fixture(
        &webkit.join("storage/9aGxWd/Kq3PdZ/LocalStorage/localstorage.sqlite3"),
        &json!([
            { "id": "d-old-1", "mode": "new", "account": G,
              "to": [{ "name": "Nino Abashidze", "email": "nino@example.org" }], "cc": [], "bcc": [],
              "subject": "Saturday", "text": "Nino,\n\nAre you around on Saturday? Dato has the boat from nine.\n\n",
              "reply": null, "forward": false, "attachments": [], "saved": 1_797_141_900_000_i64 },
            { "id": "d-old-2", "mode": "reply", "account": W,
              "to": [{ "name": "Salome Kiknadze", "email": "salome@lomidze.studio" }], "cc": [], "bcc": [],
              "subject": "Re: Studio key", "text": "I left it with Giorgi.",
              "reply": { "account": W, "folder": "INBOX", "id": "7" }, "forward": false,
              "attachments": [{ "name": "key.jpg", "size": 1200 }], "saved": 1_797_100_000_000_i64 },
            null,
            { "noid": true }
        ]),
    );
    webkit_fixture(
        &webkit.join("localstorage/tauri_localhost_0.localstorage"),
        &json!([{ "id": "d-old-1", "mode": "new", "account": G, "subject": "older copy", "saved": 1 }]),
    );
    let before = listing(&webkit);
    let state = dir.join("state");
    let store = Store::at(&state, Some(webkit.clone()));
    let first = store.load();
    assert_eq!(first.imported, 2);
    let ids: Vec<&str> = first.drafts.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["d-old-1", "d-old-2"], "newest first, one per id");
    assert_eq!(first.drafts[0].subject, "Saturday", "the newer copy wins");
    assert_eq!(first.drafts[1].mode, Mode::Reply);
    assert_eq!(first.drafts[1].attachments[0].name, "key.jpg");
    assert_eq!(
        listing(&webkit),
        before,
        "WebKit's files: not a byte changed, nothing added beside them"
    );
    assert!(
        !state
            .join(format!("import-{}", std::process::id()))
            .exists(),
        "the private copy is gone"
    );
    // once: a draft that shows up in WebKit later is not brought over
    webkit_fixture(
        &webkit.join("storage/other/origin/LocalStorage/localstorage.sqlite3"),
        &json!([{ "id": "d-late", "subject": "late", "saved": 2 }]),
    );
    let again = Store::at(&state, Some(webkit.clone())).load();
    assert_eq!(again.imported, 0);
    assert_eq!(again.drafts.len(), 2);
    // nothing to import (no folder, or garbage): marked done all the same
    let none = dir.join("none");
    let empty = Store::at(&none, Some(dir.join("missing")));
    assert!(empty.load().drafts.is_empty());
    assert!(
        std::fs::read_to_string(empty.file())
            .unwrap()
            .contains("\"imported\": true")
    );
    let junk = dir.join("junk");
    std::fs::create_dir_all(junk.join("localstorage")).unwrap();
    std::fs::write(junk.join("localstorage/x.localstorage"), b"not a database").unwrap();
    let garbage = Store::at(dir.join("g"), Some(junk));
    assert!(garbage.load().drafts.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

// ── privacy ─────────────────────────────────────────────────────────────

// ── formatting ──────────────────────────────────────────────────────────

fn draft(a: &ewe_mail::MailApp) -> &ewe_mail::compose::Draft {
    a.compose.draft.as_ref().expect("a message")
}

/// The keys and presses of a person, through the real window.
fn by_hand(
    a: &mut ewe_mail::MailApp,
    core: &ewe::app::Core,
    run: &mut Runner,
    f: impl FnOnce(&mut ewe::test::Ui<'_, Message>),
) {
    let msgs = {
        let mut ui = ewe::test::dark().app(a, core);
        f(&mut ui);
        ui.messages()
    };
    for m in msgs {
        run.send(a, core, m);
    }
}

fn act(a: &mut ewe_mail::MailApp, core: &ewe::app::Core, run: &mut Runner, list: Vec<Action>) {
    for x in list {
        run.send(a, core, c(Msg::Body(Typed(x))));
    }
}

fn letters(s: &str) -> Vec<Action> {
    s.chars()
        .map(|c| {
            Action::Edit(if c == '\n' {
                Edit::Enter
            } else {
                Edit::Insert(c)
            })
        })
        .collect()
}

/// The HTML's body of what Send would hand over now.
fn html(a: &mut ewe_mail::MailApp, core: &ewe::app::Core, run: &mut Runner) -> String {
    if draft(a).to.is_empty() {
        run.send(a, core, to(Which::To, "nino@example.org,"));
    }
    let id = draft(a).id.clone();
    run.send(a, core, c(Msg::Send));
    let h = a.compose.outbox[0].send.html.clone();
    run.send(a, core, c(Msg::Undo(id)));
    h.split("<body>")
        .nth(1)
        .and_then(|h| h.strip_suffix("</body></html>"))
        .unwrap_or_default()
        .replace(" dir=\"auto\"", "")
}

#[test]
fn bold_and_italic_are_typed_and_sent() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    let motion = ewe::iced::widget::text_editor::Motion::WordLeft;
    act(&mut a, &core, &mut run, letters("See "));
    run.send(&mut a, &core, c(Msg::Format(Format::Bold)));
    assert!(draft(&a).now().bold, "lit before a letter is typed");
    act(&mut a, &core, &mut run, letters("შაბათს"));
    run.send(&mut a, &core, c(Msg::Format(Format::Bold)));
    act(&mut a, &core, &mut run, letters(" at nine"));
    assert_eq!(draft(&a).text, "See შაბათს at nine");
    assert_eq!(draft(&a).body.text(), draft(&a).text);
    // a selection: on, and off again
    act(&mut a, &core, &mut run, vec![Action::Select(motion)]);
    run.send(&mut a, &core, c(Msg::Format(Format::Italic)));
    assert!(draft(&a).now().italic && !draft(&a).now().bold);
    assert_eq!(
        html(&mut a, &core, &mut run),
        "<div>See <b>შაბათს</b> at <i>nine</i></div>"
    );
    act(&mut a, &core, &mut run, vec![Action::SelectAll]);
    run.send(&mut a, &core, c(Msg::Format(Format::Clear)));
    assert_eq!(
        html(&mut a, &core, &mut run),
        "",
        "plain again: plain text only"
    );
}

#[test]
fn a_word_picked_by_a_double_click_is_formatted_whole() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    act(&mut a, &core, &mut run, letters("one two"));
    act(&mut a, &core, &mut run, vec![Action::SelectWord]);
    run.send(&mut a, &core, c(Msg::Format(Format::Bold)));
    assert_eq!(html(&mut a, &core, &mut run), "<div>one <b>two</b></div>");
}

#[test]
fn lists_go_on_with_enter_and_end_on_an_empty_item() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    act(&mut a, &core, &mut run, letters("Bring\n"));
    run.send(&mut a, &core, c(Msg::Format(Format::Bullets)));
    assert!(draft(&a).now().bullets);
    act(&mut a, &core, &mut run, letters("milk\nbread\n\nBye"));
    assert_eq!(draft(&a).text, "Bring\n• milk\n• bread\nBye");
    assert_eq!(draft(&a).body.text(), draft(&a).text);
    assert_eq!(
        html(&mut a, &core, &mut run),
        "<div>Bring</div><ul><li>milk</li><li>bread</li></ul><div>Bye</div>"
    );
    // all of it as numbers, then not a list
    act(&mut a, &core, &mut run, vec![Action::SelectAll]);
    run.send(&mut a, &core, c(Msg::Format(Format::Numbers)));
    assert_eq!(draft(&a).text, "1. Bring\n2. milk\n3. bread\n4. Bye");
    run.send(&mut a, &core, c(Msg::Format(Format::Numbers)));
    assert_eq!(draft(&a).text, "Bring\nmilk\nbread\nBye");
    assert_eq!(draft(&a).body.text(), draft(&a).text);
}

#[test]
fn an_item_put_between_renumbers_the_rest_and_backspace_takes_the_number() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    use ewe::iced::widget::text_editor::Motion;
    run.send(&mut a, &core, c(Msg::Format(Format::Numbers)));
    act(&mut a, &core, &mut run, letters("a\nb\nc"));
    act(
        &mut a,
        &core,
        &mut run,
        vec![
            Action::Move(Motion::DocumentStart),
            Action::Move(Motion::End),
        ],
    );
    act(&mut a, &core, &mut run, letters("\nx"));
    assert_eq!(draft(&a).text, "1. a\n2. x\n3. b\n4. c");
    act(
        &mut a,
        &core,
        &mut run,
        vec![Action::Edit(Edit::Backspace), Action::Edit(Edit::Backspace)],
    );
    assert_eq!(draft(&a).text, "1. a\n\n3. b\n4. c", "out of the list");
    assert_eq!(draft(&a).body.text(), draft(&a).text);
}

#[test]
fn a_quote_and_the_reply_s_own_go_as_quotes() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = dinner(&mut run, &core);
    run.send(&mut a, &core, c(Msg::Reply("103".into(), Mode::Reply)));
    let plain = draft(&a).text.clone();
    act(&mut a, &core, &mut run, letters("Yes"));
    assert_eq!(
        html(&mut a, &core, &mut run),
        "",
        "a plain reply stays plain text"
    );
    run.send(&mut a, &core, c(Msg::Format(Format::Quote)));
    assert!(draft(&a).text.starts_with("> Yes\n"), "{}", draft(&a).text);
    run.send(&mut a, &core, c(Msg::Format(Format::Quote)));
    assert_eq!(draft(&a).text, format!("Yes{plain}"));
    act(&mut a, &core, &mut run, vec![Action::SelectLine]);
    run.send(&mut a, &core, c(Msg::Format(Format::Bold)));
    let h = html(&mut a, &core, &mut run);
    assert!(h.starts_with("<div><b>Yes</b></div>"), "{h}");
    assert!(h.contains("<blockquote") && !h.contains("&gt; "), "{h}");
}

#[test]
fn a_link_goes_on_the_words_chosen() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    let l = |m: LinkMsg| c(Msg::Link(m));
    run.send(&mut a, &core, c(Msg::New));
    act(&mut a, &core, &mut run, letters("the plan"));
    act(&mut a, &core, &mut run, vec![Action::SelectWord]);
    run.send(&mut a, &core, l(LinkMsg::Ask));
    run.send(&mut a, &core, l(LinkMsg::Input("not a link".into())));
    run.send(&mut a, &core, l(LinkMsg::Done));
    assert!(draft(&a).link.is_some(), "it leads nowhere: still asked");
    run.send(&mut a, &core, l(LinkMsg::Input("ewe.org/plan".into())));
    run.send(&mut a, &core, l(LinkMsg::Done));
    assert!(draft(&a).link.is_none());
    let linked = "<div>the <a href=\"https://ewe.org/plan\">plan</a></div>";
    assert_eq!(html(&mut a, &core, &mut run), linked);
    // typed on after it: not part of it; asked again from inside: taken off
    let end = ewe::iced::widget::text_editor::Motion::DocumentEnd;
    act(&mut a, &core, &mut run, vec![Action::Move(end)]);
    act(&mut a, &core, &mut run, letters("!"));
    assert_eq!(
        html(&mut a, &core, &mut run),
        linked.replace("</a>", "</a>!")
    );
    let left = ewe::iced::widget::text_editor::Motion::WordLeft;
    act(
        &mut a,
        &core,
        &mut run,
        vec![Action::Move(end), Action::Move(left)],
    );
    run.send(&mut a, &core, l(LinkMsg::Ask));
    assert!(
        draft(&a)
            .link
            .as_ref()
            .is_some_and(|x| x.had && x.url == "https://ewe.org/plan")
    );
    run.send(&mut a, &core, l(LinkMsg::Remove));
    assert_eq!(html(&mut a, &core, &mut run), "");
    // nothing chosen: the address itself is written in
    act(&mut a, &core, &mut run, vec![Action::Move(end)]);
    act(&mut a, &core, &mut run, letters(" "));
    run.send(&mut a, &core, l(LinkMsg::Ask));
    run.send(&mut a, &core, l(LinkMsg::Input("nino@example.org".into())));
    run.send(&mut a, &core, l(LinkMsg::Done));
    assert_eq!(draft(&a).text, "the plan! nino@example.org");
    assert_eq!(draft(&a).body.text(), draft(&a).text);
    assert_eq!(
        html(&mut a, &core, &mut run),
        "<div>the plan! <a href=\"mailto:nino@example.org\">nino@example.org</a></div>"
    );
}

/// The buttons and the keys, in the window: Ctrl+B on a Georgian layout too.
#[test]
fn the_formatting_keys_work_in_the_text() {
    use ewe::iced::keyboard::{Event as Keys, Key as K, Location, Modifiers, key};
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    let ctrl = |ch: &str, code: key::Code, modifiers| {
        ewe::iced::Event::Keyboard(Keys::KeyPressed {
            key: K::Character(ch.into()),
            modified_key: K::Character(ch.into()),
            physical_key: key::Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    };
    let both = Modifiers::CTRL | Modifiers::SHIFT;
    by_hand(&mut a, &core, &mut run, |ui| {
        ui.click_id(ewe_mail::compose::BODY);
        ui.simulate([
            ctrl("ბ", key::Code::KeyB, Modifiers::CTRL),
            ctrl("i", key::Code::KeyI, Modifiers::CTRL),
            ctrl("8", key::Code::Digit8, both),
        ]);
    });
    let now = draft(&a).now();
    assert!(now.bold && now.italic && now.bullets, "{now:?}");
}

/// A kept draft comes back with its formatting; a file from 0.2.0 (no marks)
/// is read as ever.
#[test]
fn a_kept_draft_keeps_its_formatting() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, c(Msg::New));
    act(&mut a, &core, &mut run, letters("keep this"));
    act(&mut a, &core, &mut run, vec![Action::SelectWord]);
    run.send(&mut a, &core, c(Msg::Format(Format::Bold)));
    let before = html(&mut a, &core, &mut run);
    assert_eq!(before, "<div>keep <b>this</b></div>");
    run.send(&mut a, &core, c(Msg::ParkAny));
    let kept = serde_json::to_value(&a.compose.drafts[0]).unwrap();
    assert_eq!(kept["marks"], json!([{ "at": 5, "len": 4, "bold": true }]));
    let mut old = kept.clone();
    old.as_object_mut().unwrap().remove("marks");
    let old: ewe_mail::compose::Saved = serde_json::from_value(old).unwrap();
    assert!(old.marks.is_empty() && old.text == "keep this");
    let id = a.compose.drafts[0].id.clone();
    run.send(&mut a, &core, c(Msg::Continue(id)));
    assert_eq!(html(&mut a, &core, &mut run), before);
}

#[test]
fn debug_prints_no_mail_text_over_a_writing_session() {
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = dinner(&mut run, &core);
    run.send(&mut a, &core, c(Msg::Reply("103".into(), Mode::ReplyAll)));
    run.send(&mut a, &core, typed("Bringing the Rkatsiteli"));
    run.send(&mut a, &core, c(Msg::Discard));
    run.send(&mut a, &core, c(Msg::ConfirmDiscard));
    run.send(&mut a, &core, c(Msg::New));
    run.send(&mut a, &core, to(Which::To, "ni"));
    run.run(&mut a, &core, SOON, |a| {
        a.compose.draft.as_ref().unwrap().field(Which::To).open
    });
    run.send(&mut a, &core, key(Which::To, FieldKey::Enter));
    run.send(&mut a, &core, c(Msg::ShowCc));
    run.send(&mut a, &core, to(Which::Bcc, "secret.friend@example.org "));
    run.send(&mut a, &core, key(Which::Bcc, FieldKey::Space));
    run.send(&mut a, &core, c(Msg::Subject(Quiet("Boat trip".into()))));
    run.send(
        &mut a,
        &core,
        typed("Dato has the boat from nine. This will fail."),
    );
    run.send(&mut a, &core, c(Msg::Link(LinkMsg::Ask)));
    run.send(
        &mut a,
        &core,
        c(Msg::Link(LinkMsg::Input(
            "boats.example/hidden-cove".into(),
        ))),
    );
    run.send(&mut a, &core, c(Msg::Link(LinkMsg::Done)));
    run.send(&mut a, &core, c(Msg::Attach));
    run.run(&mut a, &core, SOON, |a| {
        a.compose.draft.as_ref().unwrap().attachments.len() == 2
    });
    let id = a.compose.draft.as_ref().unwrap().id.clone();
    run.send(&mut a, &core, c(Msg::Send));
    run.send(&mut a, &core, c(Msg::Undo(id.clone())));
    run.send(&mut a, &core, c(Msg::Send));
    run.send(&mut a, &core, c(Msg::Flush(id)));
    run.run(&mut a, &core, SOON, |a| a.compose.sending.is_empty());
    run.send(
        &mut a,
        &core,
        c(Msg::Launch(mail_core::launch::mailto(
            "mailto:mariam@example.org?subject=Batumi%20trip&body=Hello%20Mariam",
        ))),
    );
    run.settle(&mut a, &core, Duration::from_millis(700));
    let mut all = run
        .log
        .iter()
        .map(|m| format!("{m:?}"))
        .collect::<Vec<_>>()
        .join("\n");
    all.push_str(&format!("{a:?}"));
    all.push_str(&format!("{:?}", a.compose));
    all.push_str(&format!("{:?}", a.compose.drafts));
    for secret in [
        "Nino",
        "nino@example.org",
        "Dato",
        "dato.gelashvili",
        "Rkatsiteli",
        "secret.friend",
        "Boat trip",
        "boat from nine",
        "hidden-cove",
        "sketch-v3",
        "garden.jpg",
        "/home/you",
        "Dinner on Friday",
        "Saperavi",
        "mariam",
        "Batumi",
    ] {
        assert!(
            !all.contains(secret),
            "{secret:?} in a Debug: {}",
            &all[all.find(secret).unwrap().saturating_sub(120)..]
        );
    }
}
