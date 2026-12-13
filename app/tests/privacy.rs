//! The phase-3 review's findings on remote content, held as regression
//! tests (the review's probe inputs): a body never reaches the web until the
//! person allows pictures — however its URLs are spelled — and the "Pictures
//! are hidden" bar shows whenever the painter's gate saw a web picture
//! wanted. A 127.0.0.1 listener stands where every crafted URL points: it
//! must never hear a connection.

mod common;

use std::io::ErrorKind;
use std::net::TcpListener;
use std::time::Duration;

use common::*;
use ewe_mail::body::Stage;
use ewe_mail::demo::Params;
use ewe_mail::{MailApp, Message};

/// One test at a time: the painter is the process's.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Open a plain conversation, put `raw` (cleaned by the engine's own
/// `clean`, its `remote` flag as the engine sets it) in its newest message
/// and let the painter lay it out as the window would on open.
fn open_with(
    raw: &str,
    run: &mut Runner,
    core: &ewe::app::Core,
) -> (MailApp, ewe_mail::demo::Demo) {
    let (mut a, demo) = started(Params::default(), run, core);
    run.send(&mut a, core, Message::Open(gmail("t-gh")));
    run.run(&mut a, core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    let cleaned = mail_core::clean::clean(raw, &Default::default());
    {
        let o = a.open.as_mut().unwrap();
        let m = o.messages.last_mut().unwrap();
        m.html = Some(cleaned.html);
        m.remote = cleaned.remote;
        m.id = "990".into();
    }
    let t = a.paint_bodies();
    run.push(t);
    run.run(&mut a, core, SOON, |a| {
        a.bodies.get("990").is_some_and(|b| b.stage == Stage::Ready)
    });
    run.settle(&mut a, core, Duration::from_millis(300));
    (a, demo)
}

fn newest(a: &MailApp) -> &mail_core::types::Message {
    a.open.as_ref().unwrap().messages.last().unwrap()
}

#[test]
fn no_picture_is_fetched_on_open_however_its_url_is_spelled() {
    let _one = serial();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let u = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let host = u.trim_start_matches("http://").to_string();
    let variants = [
        (
            "a CSS escape",
            format!(
                "<style>div{{background:url(\\68ttp://{host}/a.png)}}</style><div style=\"width:50px;height:50px\">x</div>"
            ),
        ),
        (
            "a space before an <img> URL",
            format!("<p>hi</p><img src=\" {u}/b.gif\" width=\"300\" height=\"100\">"),
        ),
        (
            "a space inside url('…')",
            format!("<div style=\"width:50px;height:50px;background:url(' {u}/c.png')\">x</div>"),
        ),
        (
            "a CSS line continuation",
            format!(
                "<style>div{{background:url(\"\\\n{u}/d.png\")}}</style><div style=\"width:50px;height:50px\">x</div>"
            ),
        ),
        (
            "backslashes for slashes",
            format!("<img src=\"http:\\\\{host}\\e.gif\" width=\"300\" height=\"100\">"),
        ),
        (
            "an @import without url()",
            format!("<style>@import '{u}/f.css';</style><p>x</p>"),
        ),
        (
            "a web font behind an escape",
            format!(
                "<style>@font-face{{font-family:F;src:url(\\68ttp://{host}/g.woff2) format('woff2')}}</style><p style=\"font-family:F\">x</p>"
            ),
        ),
        (
            "a web font in capitals",
            format!(
                "<style>@font-face{{font-family:F;src:url(HTTP://{host}/F.woff2) format('woff2')}}</style><p style=\"font-family:F\">x</p>"
            ),
        ),
    ];
    let core = core();
    for (what, raw) in variants {
        let mut run = Runner::new();
        let (a, demo) = open_with(&raw, &mut run, &core);
        let m = newest(&a);
        assert!(!a.pictures_allowed(m), "{what}: nothing allowed yet");
        assert!(
            demo.pictures_asked().is_empty(),
            "{what}: asked {:?} on open",
            demo.pictures_asked().len()
        );
        assert!(
            a.asks_for_pictures(m),
            "{what}: the bar must say the message asks for pictures"
        );
        match listener.accept() {
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            other => panic!("{what}: something reached the listener: {other:?}"),
        }
    }
}

#[test]
fn show_fetches_through_the_back_end_only_what_the_gate_saw() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let raw = "<style>div{background:url(\\68ttp://img.example/a.png)}</style><div style=\"width:50px;height:50px\">x</div><img src=\" http://img.example/b.png\" width=\"30\" height=\"10\">";
    let (mut a, demo) = open_with(raw, &mut run, &core);
    assert!(demo.pictures_asked().is_empty());
    run.send(&mut a, &core, Message::Show("990".into()));
    run.run(&mut a, &core, SOON, |a| {
        a.bodies
            .get("990")
            .is_some_and(|b| b.pictures.is_some() && b.stage == Stage::Ready && b.show)
    });
    let mut asked = demo.pictures_asked();
    asked.sort();
    assert_eq!(
        asked,
        vec![
            "http://img.example/a.png".to_string(),
            "http://img.example/b.png".to_string()
        ]
    );
}

#[test]
fn a_body_with_no_web_picture_shows_no_bar_and_asks_nothing() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (a, demo) = open_with("<p>Hello <b>there</b></p>", &mut run, &core);
    assert!(!a.asks_for_pictures(newest(&a)));
    assert!(demo.pictures_asked().is_empty());
}

/// Review finding 5: the real address shows while the pointer is on a
/// link, and a link whose text is another address asks before it opens.
#[test]
fn a_link_that_says_one_host_and_goes_to_another_asks_first() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let raw = r#"<p><a href="https://evil.example/login">paypal.com</a></p><p><a href="https://shop.example/sale">Shop the sale</a></p>"#;
    let (mut a, _demo) = open_with(raw, &mut run, &core);
    let mut links = a.bodies["990"].links.clone();
    assert_eq!(links.len(), 2);
    links.sort_by(|x, y| x.y.total_cmp(&y.y));
    let at = |l: &ewe_mail::body::engine::LinkBox| {
        ewe::iced::Point::new(l.x + l.w / 2.0, l.y + l.h / 2.0)
    };
    let body = |m| Message::Body("990".into(), m);
    use ewe_mail::app::BodyMsg;

    // the pointer on the deceptive link: its real address is up
    run.send(&mut a, &core, body(BodyMsg::Moved(at(&links[0]))));
    assert_eq!(
        a.bodies["990"].hover.as_deref(),
        Some("https://evil.example/login")
    );
    run.send(&mut a, &core, body(BodyMsg::Press));
    let ask = a.link_ask.clone().expect("asked");
    assert_eq!(
        (ask.said.as_str(), ask.goes.as_str()),
        ("paypal.com", "evil.example")
    );
    run.settle(&mut a, &core, Duration::from_millis(100));
    assert!(
        !run.log.iter().any(|m| matches!(m, Message::Link(_))),
        "nothing opened before the answer"
    );
    // Cancel (Esc) opens nothing; asked again and opened, it goes
    run.send(&mut a, &core, Message::Key(ewe_mail::app::Key::Back));
    assert!(a.link_ask.is_none());
    assert!(
        a.open.is_some(),
        "Esc closed the question, not the conversation"
    );
    run.send(&mut a, &core, body(BodyMsg::Press));
    run.send(&mut a, &core, Message::LinkAnswer(true));
    run.settle(&mut a, &core, Duration::from_millis(100));
    assert!(run.log.iter().any(
        |m| matches!(m, Message::Link(ewe_mail::app::Quiet(h)) if h == "https://evil.example/login")
    ));

    // a link of words opens at once
    run.log.clear();
    run.send(&mut a, &core, body(BodyMsg::Moved(at(&links[1]))));
    run.send(&mut a, &core, body(BodyMsg::Press));
    assert!(a.link_ask.is_none());
    run.settle(&mut a, &core, Duration::from_millis(100));
    assert!(run.log.iter().any(
        |m| matches!(m, Message::Link(ewe_mail::app::Quiet(h)) if h == "https://shop.example/sale")
    ));
    // the pointer off the links: no address shown
    run.send(&mut a, &core, body(BodyMsg::Left));
    assert!(a.bodies["990"].hover.is_none());
}
