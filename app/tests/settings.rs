//! The Settings page (settings.rs) against what 0.1.0's Settings.svelte and
//! `saveSetting` asked of the back end: the same `set_setting` keys and
//! values, on the recording demo; and, on the real engine, the same
//! `ewe-conf` command lines (a fake `ewe-conf` that writes its arguments
//! down, in a throwaway home — never the person's ewe.conf). And what never
//! happens: a write at entering or leaving the page, a write of the value
//! shown, two writes of one setting at once, a late answer landing, the
//! keyring touched, a signature in `{:?}`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use ewe::iced::Size;
use ewe::iced::widget::text_editor::{Action, Edit};
use ewe_mail::Message;
use ewe_mail::app::{Boot, Route};
use ewe_mail::demo::{Demo, G, Params, W};
use ewe_mail::launch::Launch;
use ewe_mail::settings::{KEYS, Msg, Typed, sig_id, signature, state_word};
use mail_core::api::{Answer, Api, Backend};
use mail_core::types::Account;
use serde_json::{Value, json};

const GMAIL: &str = "ana.beridze@gmail.com";
const WORK: &str = "ana@lomidze.studio";
const WORK_SIG: &str = "Ana Beridze\nLomidze Studio · Tbilisi";

fn page(m: Msg) -> Message {
    Message::SettingsPage(m)
}

fn paste(email: &str, text: &str) -> Message {
    page(Msg::Sig(
        email.into(),
        Typed(Action::Edit(Edit::Paste(Arc::new(text.into())))),
    ))
}

fn select_all(email: &str) -> Message {
    page(Msg::Sig(email.into(), Typed(Action::SelectAll)))
}

/// The `set_setting` calls asked so far, as (key, value).
fn writes(demo: &Demo) -> Vec<(String, Value)> {
    demo.calls()
        .into_iter()
        .filter(|(n, _)| n == "set_setting")
        .map(|(_, a)| {
            (
                a["key"].as_str().unwrap_or_default().to_string(),
                a["value"].clone(),
            )
        })
        .collect()
}

fn idle(a: &ewe_mail::MailApp) -> bool {
    ["remote_images", "mark_read"]
        .iter()
        .chain(&[
            "signatures.ana.beridze@gmail.com",
            "signatures.ana@lomidze.studio",
        ])
        .all(|k| !a.settings_page.busy(k))
}

/// The page on the demo, entered from the rail.
fn on_settings(params: Params) -> (ewe_mail::MailApp, Demo, Runner, ewe::app::Core) {
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(params, &mut run, &core);
    run.send(&mut a, &core, Message::ToggleSettings);
    (a, demo, run, core)
}

#[test]
fn entering_and_leaving_the_page_writes_nothing() {
    let (mut a, demo, mut run, core) = on_settings(Params::default());
    demo.take();
    assert_eq!(a.route, Route::Settings);
    // the fields hold what is stored (the demo: the work account's two lines)
    assert_eq!(a.settings_page.field_text(WORK).as_deref(), Some(WORK_SIG));
    assert_eq!(a.settings_page.field_text(GMAIL).as_deref(), Some(""));
    // a field left untouched, then the page left: nothing asked at all
    run.send(&mut a, &core, page(Msg::SigLeft(WORK.into())));
    run.send(&mut a, &core, Message::ToggleSettings);
    run.settle(&mut a, &core, Duration::from_millis(300));
    assert_eq!(a.route, Route::Mail);
    assert!(demo.calls().is_empty(), "{:?}", demo.names());
}

#[test]
fn the_switches_write_what_0_1_0_wrote() {
    let (mut a, demo, mut run, core) = on_settings(Params::default());
    demo.take();
    run.send(&mut a, &core, page(Msg::Pictures(true)));
    // shown at once, before the engine answers (saveSetting's local change)
    assert_eq!(a.settings.remote_images, "always");
    run.run(&mut a, &core, SOON, idle);
    run.send(&mut a, &core, page(Msg::MarkRead(false)));
    run.run(&mut a, &core, SOON, idle);
    run.send(&mut a, &core, page(Msg::Pictures(false)));
    run.run(&mut a, &core, SOON, idle);
    run.send(&mut a, &core, page(Msg::MarkRead(true)));
    run.run(&mut a, &core, SOON, idle);
    assert_eq!(
        writes(&demo),
        vec![
            ("remote_images".to_string(), json!("always")),
            ("mark_read".to_string(), json!("manual")),
            ("remote_images".to_string(), json!("ask")),
            ("mark_read".to_string(), json!("open")),
        ]
    );
    let names = demo.names();
    assert!(
        names.iter().all(|n| n == "set_setting"),
        "only the writes: {names:?}"
    );
    assert_eq!(a.settings.remote_images, "ask");
    assert_eq!(a.settings.mark_read, "open");
    assert!(a.toasts.is_empty(), "no toast for a write that worked");
}

#[test]
fn picking_the_value_shown_writes_nothing() {
    let (mut a, demo, mut run, core) = on_settings(Params::default());
    demo.take();
    // the demo's settings: ask, open
    run.send(&mut a, &core, page(Msg::Pictures(false)));
    run.send(&mut a, &core, page(Msg::MarkRead(true)));
    // a signature typed back to what it was
    run.send(&mut a, &core, select_all(WORK));
    run.send(&mut a, &core, paste(WORK, WORK_SIG));
    run.send(&mut a, &core, page(Msg::SigLeft(WORK.into())));
    run.settle(&mut a, &core, Duration::from_millis(300));
    assert!(writes(&demo).is_empty(), "{:?}", writes(&demo));
}

#[test]
fn a_signature_is_written_when_its_field_is_left() {
    let (mut a, demo, mut run, core) = on_settings(Params::default());
    demo.take();
    run.send(&mut a, &core, paste(GMAIL, "Ana\n— sent from the lake"));
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert!(writes(&demo).is_empty(), "not on every letter");
    run.send(&mut a, &core, page(Msg::SigLeft(GMAIL.into())));
    run.run(&mut a, &core, SOON, idle);
    assert_eq!(
        writes(&demo),
        vec![(
            "signatures.ana.beridze@gmail.com".to_string(),
            json!("Ana\n— sent from the lake")
        )]
    );
    assert_eq!(signature(&a.settings, GMAIL), "Ana\n— sent from the lake");
    // what compose reads (the engine's answer) has it too
    let stored = mail_core::rt::block_on(Api::new(demo.clone()).settings()).unwrap();
    assert_eq!(signature(&stored, GMAIL), "Ana\n— sent from the lake");

    // emptied: no signature (the key goes)
    demo.take();
    run.send(&mut a, &core, select_all(WORK));
    run.send(
        &mut a,
        &core,
        page(Msg::Sig(WORK.into(), Typed(Action::Edit(Edit::Backspace)))),
    );
    run.send(&mut a, &core, page(Msg::SigLeft(WORK.into())));
    run.run(&mut a, &core, SOON, idle);
    assert_eq!(
        writes(&demo),
        vec![("signatures.ana@lomidze.studio".to_string(), json!(""))]
    );
    assert!(!a.settings.signatures.contains_key(WORK));
    let stored = mail_core::rt::block_on(Api::new(demo.clone()).settings()).unwrap();
    assert!(!stored.signatures.contains_key(WORK));
}

#[test]
fn leaving_the_page_writes_a_signature_still_being_typed() {
    let (mut a, demo, mut run, core) = on_settings(Params::default());
    demo.take();
    run.send(&mut a, &core, paste(GMAIL, "Ana"));
    run.send(&mut a, &core, Message::ToggleSettings);
    run.run(&mut a, &core, SOON, idle);
    assert_eq!(a.route, Route::Mail);
    assert_eq!(
        writes(&demo),
        vec![("signatures.ana.beridze@gmail.com".to_string(), json!("Ana"))]
    );
    // back in: the field shows what is stored now
    run.send(&mut a, &core, Message::ToggleSettings);
    assert_eq!(a.settings_page.field_text(GMAIL).as_deref(), Some("Ana"));
}

#[test]
fn one_write_at_a_time_and_the_newest_goes_next() {
    // the demo never answers set_setting: the page's own answers stand in
    let p = Params {
        slow: Some("set_setting".into()),
        ..Params::default()
    };
    let (mut a, demo, mut run, core) = on_settings(p);
    demo.take();
    run.send(&mut a, &core, page(Msg::Pictures(true)));
    run.settle(&mut a, &core, Duration::from_millis(150));
    assert!(a.settings_page.busy("remote_images"));
    // flipped twice more while the first is out: shown, not written yet
    run.send(&mut a, &core, page(Msg::Pictures(false)));
    assert_eq!(a.settings.remote_images, "ask");
    run.send(&mut a, &core, page(Msg::Pictures(true)));
    assert_eq!(a.settings.remote_images, "always");
    run.send(&mut a, &core, page(Msg::Pictures(false)));
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert_eq!(writes(&demo).len(), 1, "one write of a setting at a time");
    // another setting is not held up by it
    run.send(&mut a, &core, page(Msg::MarkRead(false)));
    run.settle(&mut a, &core, Duration::from_millis(150));
    assert_eq!(writes(&demo)[1], ("mark_read".to_string(), json!("manual")));

    // a late answer (not the write in flight) changes nothing
    run.send(
        &mut a,
        &core,
        page(Msg::Saved("remote_images".into(), 99, Ok(()))),
    );
    assert!(a.settings_page.busy("remote_images"));
    // the first write's answer (it was write 1): the newest wish ("ask") is
    // not what is stored now ("always"), so it goes next
    run.send(
        &mut a,
        &core,
        page(Msg::Saved("remote_images".into(), 1, Ok(()))),
    );
    run.settle(&mut a, &core, Duration::from_millis(150));
    assert_eq!(
        writes(&demo)[2],
        ("remote_images".to_string(), json!("ask"))
    );
    assert_eq!(a.settings.remote_images, "ask");

    // flipped while "ask" is out, back to what is stored ("always"), and
    // that write fails: the person moved on — "always" shows, nothing more
    // is written, no toast
    run.send(&mut a, &core, page(Msg::Pictures(true)));
    assert_eq!(a.settings.remote_images, "always");
    run.send(
        &mut a,
        &core,
        page(Msg::Saved(
            "remote_images".into(),
            3,
            Err("ewe-conf did not answer in time.".into()),
        )),
    );
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert_eq!(a.settings.remote_images, "always");
    assert!(!a.settings_page.busy("remote_images"));
    assert_eq!(writes(&demo).len(), 3);
    assert!(a.toasts.is_empty());
    // a write with nothing newer behind it: done when it answers
    run.send(&mut a, &core, page(Msg::Pictures(false)));
    run.settle(&mut a, &core, Duration::from_millis(150));
    assert_eq!(
        writes(&demo)[3],
        ("remote_images".to_string(), json!("ask"))
    );
    run.send(
        &mut a,
        &core,
        page(Msg::Saved("remote_images".into(), 4, Ok(()))),
    );
    assert!(!a.settings_page.busy("remote_images"));
    assert_eq!(a.settings.remote_images, "ask");
}

/// The demo, with every write refused (a broken ewe-conf).
struct Refusing(Demo);

impl Backend for Refusing {
    fn invoke(&self, cmd: &str, args: Value) -> Answer {
        if cmd == "set_setting" {
            // written down by the demo, its answer dropped
            drop(self.0.invoke(cmd, args));
            return Box::pin(async {
                Err("The setting could not be saved: ewe-conf did not answer in time.".into())
            });
        }
        self.0.invoke(cmd, args)
    }
}

#[test]
fn a_write_that_fails_shows_what_is_stored_again() {
    let (mut a, demo, mut run, core) = on_settings(Params::default());
    a.api = Some(Api::new(Refusing(demo.clone())));
    demo.take();
    run.send(&mut a, &core, page(Msg::Pictures(true)));
    assert_eq!(a.settings.remote_images, "always");
    run.run(&mut a, &core, SOON, idle);
    run.settle(&mut a, &core, Duration::from_millis(100));
    assert_eq!(a.settings.remote_images, "ask", "put back");
    assert_eq!(a.toasts.ids().count(), 1, "the toast says why");

    // a signature: the field shows the stored text again
    run.send(&mut a, &core, select_all(WORK));
    run.send(&mut a, &core, paste(WORK, "Ana"));
    run.send(&mut a, &core, page(Msg::SigLeft(WORK.into())));
    assert_eq!(signature(&a.settings, WORK), "Ana");
    run.run(&mut a, &core, SOON, idle);
    run.settle(&mut a, &core, Duration::from_millis(100));
    assert_eq!(signature(&a.settings, WORK), WORK_SIG);
    assert_eq!(a.settings_page.field_text(WORK).as_deref(), Some(WORK_SIG));
    // the other setting kept its own value (0.1.0 put the whole object back)
    assert_eq!(a.settings.mark_read, "open");
    assert_eq!(writes(&demo).len(), 2);
}

#[test]
fn the_page_reads_the_accounts_and_opens_ewe_sync() {
    let (mut a, demo, mut run, core) = on_settings(Params::parse("scene=scope"));
    demo.take();
    run.send(&mut a, &core, Message::RefreshAccounts);
    run.send(&mut a, &core, Message::OpenSync("google".into()));
    run.settle(&mut a, &core, Duration::from_millis(300));
    let calls = demo.calls();
    assert!(calls.iter().any(|(n, _)| n == "refresh_accounts"));
    assert!(
        calls
            .iter()
            .any(|(n, args)| n == "open_sync" && args == &json!({ "pane": "google" }))
    );
    assert!(!calls.iter().any(|(n, _)| n == "set_setting"));
    // the words of the rows (stateWord)
    let gmail = a.account(G).unwrap();
    assert_eq!(state_word(gmail), "Read-only — reconnect to send");
    let work = a.account(W).unwrap();
    assert_eq!(state_word(work), "Connected");
}

#[test]
fn leaving_a_signature_field_is_seen() {
    let (a, _demo, _run, core) = on_settings(Params::default());
    let left = |msgs: &[Message], email: &str| {
        msgs.iter()
            .filter(|m| matches!(m, Message::SettingsPage(Msg::SigLeft(e)) if e == email))
            .count()
    };
    // typed in, then a click elsewhere on the page
    let mut ui = ewe::test::dark().app(&a, &core);
    ui.click_id(sig_id(GMAIL));
    ui.type_text("Ana");
    ui.click_id(sig_id(GMAIL));
    ui.click_text("Reading");
    let msgs = ui.messages();
    let typed = msgs
        .iter()
        .filter(|m| matches!(m, Message::SettingsPage(Msg::Sig(e, _)) if e == GMAIL))
        .count();
    assert!(typed >= 3, "the letters reach the page ({typed})");
    assert_eq!(left(&msgs, GMAIL), 1, "left once, by the click elsewhere");
    assert_eq!(left(&msgs, WORK), 0);

    // Esc
    let mut ui = ewe::test::dark().app(&a, &core);
    ui.click_id(sig_id(WORK));
    ui.press(ewe::iced::keyboard::key::Named::Escape);
    assert_eq!(left(&ui.messages(), WORK), 1);

    // from one field to the other
    let mut ui = ewe::test::dark().app(&a, &core);
    ui.click_id(sig_id(WORK));
    ui.click_id(sig_id(GMAIL));
    let msgs = ui.messages();
    assert_eq!((left(&msgs, WORK), left(&msgs, GMAIL)), (1, 0));

    // the window loses the focus
    let mut ui = ewe::test::dark().app(&a, &core);
    ui.click_id(sig_id(GMAIL));
    ui.simulate([ewe::iced::Event::Window(
        ewe::iced::window::Event::Unfocused,
    )]);
    assert_eq!(left(&ui.messages(), GMAIL), 1);
}

#[test]
fn the_keys_are_0_1_0s() {
    let words: Vec<&str> = KEYS.iter().map(|(_, w)| *w).collect();
    assert_eq!(
        words,
        [
            "Compose",
            "Search",
            "Next",
            "Previous",
            "Open",
            "Archive",
            "Delete",
            "Reply",
            "Reply all",
            "Forward",
            "Star",
            "Read / unread",
            "Back",
            "Send"
        ]
    );
    assert_eq!(KEYS[13].0, "Ctrl+Enter");
}

#[test]
fn debug_prints_no_signature_text() {
    let (mut a, _demo, mut run, core) = on_settings(Params::default());
    run.send(&mut a, &core, paste(GMAIL, "Private line 0423"));
    run.send(&mut a, &core, page(Msg::SigLeft(GMAIL.into())));
    run.send(
        &mut a,
        &core,
        page(Msg::Sig(
            GMAIL.into(),
            Typed(Action::Edit(Edit::Insert('Z'))),
        )),
    );
    run.send(&mut a, &core, Message::ToggleSettings);
    run.run(&mut a, &core, SOON, idle);
    let mut all = run
        .log
        .iter()
        .map(|m| format!("{m:?}"))
        .collect::<Vec<_>>()
        .join("\n");
    all.push_str(&format!("{a:?} {:?}", a.settings_page));
    all.push_str(&format!("{:?}", paste(GMAIL, "Private line 0423")));
    all.push_str(&format!("{:?}", a.settings));
    for secret in ["Private line", "0423", "Lomidze Studio", "'Z'"] {
        assert!(!all.contains(secret), "{secret} in {{:?}}");
    }
}

// ── the real engine, a fake ewe-conf ────────────────────────────────────

const CHILD: &str = "EWE_MAIL_SETTINGS_CHILD";

/// Run as its own process (the environment is the throwaway home's; no
/// `set_var` in a test binary whose other tests run alongside).
#[test]
fn every_write_goes_through_ewe_conf_as_0_1_0_wrote_it() {
    if std::env::var_os(CHILD).is_some() {
        return engine_child();
    }
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("ewe-mail-settings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = dir.join("repo/bin");
    let fakebin = dir.join("fakebin");
    let home = dir.join("home");
    for d in [&bin, &fakebin, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    // ewe-conf (found as $EWE_REPO/bin/ewe-conf, run as `python3 <path>`):
    // writes its arguments down; `set` prints nothing, as the real one
    script(
        &bin.join("ewe-conf"),
        "import json, os, sys\n\
         with open(os.environ['FAKE_EWE_CONF_LOG'], 'a') as f:\n\
         \x20   f.write(json.dumps(sys.argv[1:]) + '\\n')\n\
         if sys.argv[1:3] == ['get', 'mail']:\n\
         \x20   print(json.dumps({'remote_images': 'ask', 'mark_read': 'open', 'signatures': {}}))\n",
    );
    // the keyring: a secret-tool that only writes down that it was asked
    script(
        &fakebin.join("secret-tool"),
        "#!/bin/sh\necho \"$@\" >> \"$FAKE_SECRET_LOG\"\nexit 1\n",
    );
    let conf_log = dir.join("ewe-conf.log");
    let secret_log = dir.join("secret-tool.log");
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "every_write_goes_through_ewe_conf_as_0_1_0_wrote_it",
            "--nocapture",
            "--test-threads=1",
        ])
        .env_clear()
        .env(CHILD, "1")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_STATE_HOME", home.join(".local/state"))
        .env("EWE_REPO", dir.join("repo"))
        .env("PATH", format!("{}:/usr/bin:/bin", fakebin.display()))
        .env("LANG", "C.UTF-8")
        .env("FAKE_EWE_CONF_LOG", &conf_log)
        .env("FAKE_SECRET_LOG", &secret_log)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "the child: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let log = std::fs::read_to_string(&conf_log).unwrap_or_default();
    let mut lines: Vec<Vec<String>> = log
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    lines.sort();
    let sig = "Ana Beridze\n\"Lomidze\" Studio";
    let mut want = vec![
        vec!["get", "mail"],
        vec!["set", "--no-hooks", "mail.remote_images", "always"],
        vec!["set", "--no-hooks", "mail.mark_read", "manual"],
    ]
    .into_iter()
    .map(|v| v.into_iter().map(String::from).collect::<Vec<_>>())
    .collect::<Vec<_>>();
    // the address lower-cased, the text JSON-encoded (it stays a string
    // whatever it looks like): mail_core::settings::validate, unchanged
    want.push(vec![
        "set".into(),
        "--no-hooks".into(),
        "mail.signatures.\"ana@example.org\"".into(),
        serde_json::to_string(sig).unwrap(),
    ]);
    want.sort();
    assert_eq!(lines, want, "ewe-conf's command lines");
    assert!(
        !secret_log.exists(),
        "the keyring was asked: {}",
        std::fs::read_to_string(&secret_log).unwrap_or_default()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// In the child: the window on the real engine (an in-memory cache), the
/// settings read through ewe-conf, three writes from the page.
fn engine_child() {
    let core = core();
    let mut run = Runner::new();
    let cache = mail_core::cache::Cache::in_memory().unwrap();
    let api = Api::new(mail_core::sync::Mail::new(cache));
    let mut a = ewe_mail::MailApp::new(Launch::default(), None, Size::new(1180.0, 760.0));
    a.api = Some(api.clone());
    a.settings = mail_core::rt::block_on(api.settings()).unwrap();
    let email = "Ana@Example.org";
    a.accounts = vec![Account {
        id: "imap:ana@example.org".into(),
        kind: "imap".into(),
        email: email.into(),
        name: "Ana Beridze".into(),
        state: "ok".into(),
        message: String::new(),
        can_send: true,
        unread: 0,
    }];
    a.boot = Boot::Ready;
    run.send(&mut a, &core, Message::ToggleSettings);
    run.send(&mut a, &core, page(Msg::Pictures(true)));
    run.send(&mut a, &core, page(Msg::MarkRead(false)));
    run.send(
        &mut a,
        &core,
        paste(email, "Ana Beridze\n\"Lomidze\" Studio"),
    );
    run.send(&mut a, &core, page(Msg::SigLeft(email.into())));
    let key = format!("signatures.{email}");
    let done = run.run(&mut a, &core, Duration::from_secs(20), |a| {
        !a.settings_page.busy("remote_images")
            && !a.settings_page.busy("mark_read")
            && !a.settings_page.busy(&key)
    });
    assert!(done, "the writes answered");
    // leaving the page: nothing more
    run.send(&mut a, &core, Message::ToggleSettings);
    run.settle(&mut a, &core, Duration::from_millis(300));
    assert!(a.toasts.is_empty(), "every write worked");
    assert_eq!(a.settings.remote_images, "always");
    assert_eq!(a.settings.mark_read, "manual");
    assert_eq!(
        signature(&a.settings, email),
        "Ana Beridze\n\"Lomidze\" Studio"
    );
}
