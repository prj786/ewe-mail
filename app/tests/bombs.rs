//! The phase-3 review's crash and resource findings, as regression tests
//! (the review probe's inputs): bodies built to run the painter's stack
//! out, to overflow Parley, to decode to gigabytes, to lay out forever or
//! to infinity — none may take the window down, and each is either painted
//! within bounds or shown as its text.

mod common;

use std::time::{Duration, Instant};

use common::*;
use ewe::iced::futures::StreamExt;
use ewe_mail::Message;
use ewe_mail::body::engine::{self, Job, MAX_TILES, Piece, Why};
use ewe_mail::body::prepare::{self, MAX_RULES, MAX_TEXT_BYTES, Paper};
use ewe_mail::body::worker::{self, Cancel};
use ewe_mail::body::{Stage, TILE_CSS};
use ewe_mail::demo::Params;
use ewe_mail::find::plain::{SHOWN_TEXT, TOO_LONG, shown_text};

/// One test at a time: the painter is the process's.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn job(body: String, show: bool) -> Job {
    Job {
        body,
        paper: Paper {
            paper: "#ffffff".into(),
            ink: "#111111".into(),
            pad: 16.0,
        },
        show,
        css_width: 640.0,
        scale: 1.0,
        pictures: Default::default(),
        tile_css: TILE_CSS,
        first: vec![0],
    }
}

/// Paint on the real painter thread; every piece until the paint ends.
fn paint(body: String) -> Vec<Piece> {
    paint_job(job(body, false))
}

fn paint_job(job: Job) -> Vec<Piece> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(async {
        let s = worker::paint(job, worker::next_generation(), Cancel::default());
        tokio::time::timeout(Duration::from_secs(120), s.collect::<Vec<_>>())
            .await
            .expect("the painter answered")
    })
}

/// Bytes as a `data:` URL's percent-encoded payload.
fn pct(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("%{b:02X}")).collect()
}

/// The header of a PNG that says `w` × `h` (all the checks read; the
/// review's real files were 62 KB and 470 KB).
fn png_header(w: u32, h: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&w.to_be_bytes());
    png.extend_from_slice(&h.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    png
}

fn ended(p: &[Piece]) -> &Piece {
    p.last().expect("a piece")
}

/// A body's text as clean() gives it, like the engine's.
fn cleaned(raw: &str) -> String {
    mail_core::clean::clean(raw, &Default::default()).html
}

#[test]
fn ten_thousand_levels_of_nesting_lay_out() {
    let _one = serial();
    let n = 10_000;
    for (what, open, close) in [
        ("div", "<div>", "</div>"),
        ("table", "<table><tr><td>", "</td></tr></table>"),
        (
            "inline-block",
            "<span style=\"display:inline-block\">",
            "</span>",
        ),
    ] {
        let raw = format!("{}x{}", open.repeat(n), close.repeat(n));
        let t = Instant::now();
        let pieces = paint(cleaned(&raw));
        assert!(
            matches!(
                ended(&pieces),
                Piece::Done { .. } | Piece::Failed(Why::TooBig)
            ),
            "{what}: {:?}",
            ended(&pieces)
        );
        eprintln!("{what} ×{n}: {:?} in {:?}", ended(&pieces), t.elapsed());
    }
    // the painter is still there
    assert!(matches!(
        ended(&paint("<p>after</p>".into())),
        Piece::Done { .. }
    ));
}

#[test]
fn seventy_thousand_styled_runs_are_shown_as_text() {
    let _one = serial();
    let raw = "<span>a </span>".repeat(70_000);
    assert!(matches!(
        ended(&paint(cleaned(&raw))),
        Piece::Failed(Why::TooBig)
    ));
    // under the limit, one paragraph of many runs lays out (Parley's style
    // table holds 65 536)
    let raw = format!("<p>{}</p>", "<span>a </span>".repeat(24_000));
    assert!(matches!(ended(&paint(cleaned(&raw))), Piece::Done { .. }));
    // as do a 600 × 600 table refused before layout, and many words
    let cells: String = (0..600)
        .map(|_| format!("<tr>{}</tr>", "<td>x</td>".repeat(600)))
        .collect();
    let t = Instant::now();
    assert!(matches!(
        ended(&paint(cleaned(&format!("<table>{cells}</table>")))),
        Piece::Failed(Why::TooBig)
    ));
    assert!(t.elapsed() < Duration::from_secs(30), "{:?}", t.elapsed());
}

#[test]
fn a_panic_in_the_painter_is_caught_and_the_painter_starts_again() {
    let _one = serial();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(worker::panic_once());
    // a fresh painter answers the next paint
    assert!(matches!(
        ended(&paint("<p>after a panic</p>".into())),
        Piece::Done { .. }
    ));
    rt.block_on(worker::panic_once());
    rt.block_on(worker::panic_once());
    assert!(matches!(
        ended(&paint("<p>and again</p>".into())),
        Piece::Done { .. }
    ));
}

#[test]
fn a_picture_that_would_decode_to_gigabytes_stays_blank() {
    let _one = serial();
    // the header of a PNG of 11 000 × 11 000 (a 470 KB file says this)
    let png = png_header(11_000, 11_000);
    // four different pictures (one URL is asked for once)
    let imgs: String = (0..4u8)
        .map(|i| {
            let mut b = png.clone();
            b.push(i);
            format!(
                "<img src=\"data:image/png,{}\" width=\"100\" height=\"100\" alt=\"{i}\">",
                pct(&b)
            )
        })
        .collect();
    let t = Instant::now();
    let pieces = paint(cleaned(&imgs));
    let Piece::Done { log, .. } = ended(&pieces) else {
        panic!("{:?}", ended(&pieces));
    };
    assert_eq!(log.refused.len(), 4, "every bomb refused before decoding");
    assert!(t.elapsed() < Duration::from_secs(10));
}

#[test]
fn an_infinite_height_is_held_to_the_tiles_a_body_may_have() {
    let _one = serial();
    let pieces = paint(cleaned("<div style=\"height:calc(1px / 0)\">x</div>"));
    let laid = pieces
        .iter()
        .find_map(|p| match p {
            Piece::Laid { css_height, .. } => Some(*css_height),
            _ => None,
        })
        .expect("laid out");
    assert!(
        laid.is_finite() && laid >= 1.0 && laid <= MAX_TILES as f32 * TILE_CSS,
        "{laid}"
    );
    // the probe's whole body: Taffy's own checks may trip on it (they do in
    // a debug build) — caught: its text is shown, the painter lives on
    let pieces = paint(cleaned(
        "<div style=\"width:-1e38px;height:calc(1px / 0);margin:1e38px\">x</div><div style=\"transform:scale(1e30)\">y</div>",
    ));
    assert!(
        matches!(
            ended(&pieces),
            Piece::Done { .. } | Piece::Failed(Why::Broke)
        ),
        "{:?}",
        ended(&pieces)
    );
    assert!(matches!(
        ended(&paint("<p>after</p>".into())),
        Piece::Done { .. }
    ));
}

#[test]
fn fonts_and_tracker_boxes_are_never_on_the_fetch_list() {
    let _one = serial();
    let u = "http://img.example";
    let raw = format!(
        "<style>@font-face{{font-family:F;src:url(HTTP://img.example/F.woff2)}}@font-face{{font-family:G;src:url(\\68ttp://img.example/g.woff2)}}.px{{width:1px;height:1px}}</style>\
         <p style=\"font-family:F\">x</p><p style=\"font-family:G\">y</p>\
         <img src=\"{u}/t1.gif\" width=\"1\" height=\"1\"><img src=\"{u}/t2.gif\" style=\"width:2px;height:2px\">\
         <img src=\"{u}/t3.gif\" width=\"3\" height=\"3\"><div style=\"width:1px;height:1px;background:url({u}/t4.gif)\"></div>\
         <img class=\"px\" src=\"{u}/t6.gif\" width=\"40\" height=\"40\">\
         <img src=\"{u}/t5.gif\"><div style=\"width:200px;height:50px;background:url({u}/bg.png)\">z</div>"
    );
    let pieces = paint(cleaned(&raw));
    let Piece::Done { fetch, asked, .. } = ended(&pieces) else {
        panic!("{:?}", ended(&pieces));
    };
    let mut fetch = fetch.clone();
    fetch.sort();
    assert_eq!(fetch, vec![format!("{u}/bg.png"), format!("{u}/t5.gif")]);
    assert!(asked);
}

/// The window: a bomb in the newest message is shown as its text with a
/// note, the conversation stays open, the find still finds in it.
#[test]
fn the_window_shows_a_body_too_big_to_lay_out_as_its_text() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, Message::Open(gmail("t-gh")));
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    let raw = format!("<p>{}</p>", "<span>needle </span>".repeat(70_000));
    {
        let o = a.open.as_mut().unwrap();
        let m = o.messages.last_mut().unwrap();
        m.html = Some(cleaned(&raw));
        m.text = "needle needle".into();
        m.id = "991".into();
    }
    let t = a.paint_bodies();
    run.push(t);
    run.run(&mut a, &core, SOON, |a| {
        a.bodies.get("991").is_some_and(|b| b.failed.is_some())
    });
    let b = &a.bodies["991"];
    assert_eq!(b.failed, Some(Why::TooBig));
    assert_eq!(b.stage, Stage::Ready);
    let m = a.open.as_ref().unwrap().messages.last().unwrap().clone();
    assert!(!a.shows_html(&m), "its text is shown");
    // never laid out again (a resize, a theme change)
    run.push(a.paint_bodies());
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert_eq!(a.bodies["991"].failed, Some(Why::TooBig));
    // the find counts its text
    run.send(&mut a, &core, Message::Find(ewe_mail::find::Msg::Open));
    run.send(
        &mut a,
        &core,
        Message::Find(ewe_mail::find::Msg::Query("needle".into())),
    );
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert_eq!(ewe_mail::find::count(&a).1, 2);
    assert!(demo.pictures_asked().is_empty());
}

/// Re-review 1 (HIGH): an SVG whose `<image>` hides behind a namespace
/// prefix (`<svg:image>`) passed a string search, and Blitz decoded the
/// 8000 × 8000 PNG inside it (523 MB from a 60 KB mail, charged to no
/// budget). The SVG is parsed now: refused as an `<img>`'s `data:` and as a
/// picture fetched from the web; an SVG of shapes is still drawn.
#[test]
fn an_svg_whose_picture_hides_behind_a_prefix_stays_blank() {
    let _one = serial();
    let bomb = format!(
        r#"<svg:svg xmlns:svg="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="100" height="100"><svg:image width="100" height="100" xlink:href="data:image/png,{}"/></svg:svg>"#,
        pct(&png_header(8000, 8000))
    );
    let shapes = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><rect width="100" height="100" fill="red"/></svg>"#;
    let img = |svg: &str| {
        format!(
            r#"<img src="data:image/svg+xml,{}" width="100" height="100">"#,
            pct(svg.as_bytes())
        )
    };
    let pieces = paint(cleaned(&format!("{}{}", img(&bomb), img(shapes))));
    let Piece::Done { log, .. } = ended(&pieces) else {
        panic!("{:?}", ended(&pieces));
    };
    assert_eq!(
        log.refused,
        vec!["data:…"],
        "the bomb refused, the shapes drawn"
    );

    // the same SVG fetched (pictures shown): the gate refuses it too
    let u = "https://img.example/bomb.svg";
    let mut j = job(
        cleaned(&format!(r#"<img src="{u}" width="100" height="100">"#)),
        true,
    );
    j.pictures
        .0
        .insert(u.into(), std::sync::Arc::new(bomb.into_bytes()));
    let pieces = paint_job(j);
    let Piece::Done { log, .. } = ended(&pieces) else {
        panic!("{:?}", ended(&pieces));
    };
    assert_eq!(log.refused, vec![u]);
    assert!(log.answered.is_empty());
}

/// Re-review 2 (MED): a 4 MB `<style>` of 200 000 rules over 5 000 `<div>`s
/// held the painter 37.8 s (the queue — a Forget, the next message —
/// waited behind it). Its stylesheet keeps MAX_RULES whole rules now; the
/// body is laid out, its text and its first rules kept.
#[test]
fn two_hundred_thousand_css_rules_are_cut_to_the_budget() {
    let _one = serial();
    let rules: String = (0..200_000)
        .map(|i| format!("div.c{i}{{color:red}}"))
        .collect();
    let divs: String = (0..5_000)
        .map(|i| format!("<div class=\"c{i}\">x</div>"))
        .collect();
    let body = cleaned(&format!("<style>{rules}</style>{divs}"));
    let p = prepare::prepare(&body, &job(String::new(), false).paper, false);
    assert!(p.css_dropped > 3 << 20, "{p:?}");
    // the page's own stylesheet's rules aside
    assert!(p.html.matches("{color:red}").count() == MAX_RULES);
    let t = Instant::now();
    let pieces = paint(body);
    assert!(
        matches!(ended(&pieces), Piece::Done { .. }),
        "{:?}",
        ended(&pieces)
    );
    eprintln!("200 000 rules × 5 000 divs: {:?}", t.elapsed());
    assert!(t.elapsed() < worker::SLOW, "{:?}", t.elapsed());
}

/// Re-review 2 (MED), the backstop: a layout that runs past the limit is
/// given up on — its asker answered `Failed(Slow)` at once, the queue (a
/// Forget, the next body) handed to a fresh painter while the slow thread
/// runs on; when it ends, nothing it made arrives anywhere.
#[test]
fn a_layout_past_the_limit_is_given_up_on_and_the_queue_moves_on() {
    let _one = serial();
    let was = worker::set_slow_limit(Duration::from_millis(300));
    let stall = Duration::from_secs(3);
    engine::stall_next_layout(stall);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let t = Instant::now();
    let (slow, after) = rt.block_on(async {
        let slow_gen = worker::next_generation();
        let slow = worker::paint(
            job("<p>slow</p>".into(), false),
            slow_gen,
            Cancel::default(),
        );
        // queued behind it
        worker::forget(slow_gen + 1_000_000);
        let after = worker::paint(
            job("<p>after</p>".into(), false),
            worker::next_generation(),
            Cancel::default(),
        );
        let slow = tokio::time::timeout(Duration::from_secs(30), slow.collect::<Vec<_>>())
            .await
            .expect("answered");
        let after = tokio::time::timeout(Duration::from_secs(30), after.collect::<Vec<_>>())
            .await
            .expect("answered");
        (slow, after)
    });
    let waited = t.elapsed();
    assert!(
        matches!(slow.as_slice(), [Piece::Failed(Why::Slow)]),
        "{slow:?}"
    );
    assert!(matches!(ended(&after), Piece::Done { .. }), "{after:?}");
    assert!(
        waited < stall,
        "the queue waited for the slow layout: {waited:?}"
    );
    assert_eq!(worker::stuck(), 1);
    // the slow thread ends by itself, and what it laid out lands nowhere:
    // the fresh painter keeps only the body painted after
    let t = Instant::now();
    while worker::stuck() > 0 {
        assert!(t.elapsed() < Duration::from_secs(60), "still stuck");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(rt.block_on(worker::kept()), 1);
    worker::set_slow_limit(was);
    // the painter is as before
    assert!(matches!(
        ended(&paint("<p>and on</p>".into())),
        Piece::Done { .. }
    ));
}

/// The window: a body given up on is shown as its text with a note, and is
/// never laid out again.
#[test]
fn the_window_shows_a_body_too_slow_to_lay_out_as_its_text() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, Message::Open(gmail("t-gh")));
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    {
        let o = a.open.as_mut().unwrap();
        let m = o.messages.last_mut().unwrap();
        m.html = Some("<p>slow</p>".into());
        m.text = "slow".into();
        m.id = "992".into();
    }
    let was = worker::set_slow_limit(Duration::from_millis(300));
    engine::stall_next_layout(Duration::from_secs(2));
    let t = a.paint_bodies();
    run.push(t);
    run.run(&mut a, &core, SOON, |a| {
        a.bodies.get("992").is_some_and(|b| b.failed.is_some())
    });
    worker::set_slow_limit(was);
    assert_eq!(a.bodies["992"].failed, Some(Why::Slow));
    let m = a.open.as_ref().unwrap().messages.last().unwrap().clone();
    assert!(!a.shows_html(&m), "its text is shown");
    run.push(a.paint_bodies());
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert_eq!(a.bodies["992"].failed, Some(Why::Slow));
    let t = Instant::now();
    while worker::stuck() > 0 {
        assert!(t.elapsed() < Duration::from_secs(60), "still stuck");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Re-review 3 (MED): 8 M words (24 MB, under the 32 MB body limit) were
/// laid out — 3.6 GB at the peak — while the painter weighed the document
/// at 96 MB. A body with more than MAX_TEXT_BYTES of text is shown as its
/// text now, before Blitz parses it (the body is already clean's shape).
#[test]
fn eight_million_words_are_shown_as_text() {
    let _one = serial();
    let t = Instant::now();
    let raw = format!("<p>{}</p>", "ab ".repeat(8_000_000));
    assert!(matches!(ended(&paint(raw)), Piece::Failed(Why::TooBig)));
    // one word just past the limit, the same
    let raw = format!("<p>{}</p>", "a".repeat(MAX_TEXT_BYTES + 1));
    assert!(matches!(ended(&paint(raw)), Piece::Failed(Why::TooBig)));
    assert!(t.elapsed() < Duration::from_secs(30), "{:?}", t.elapsed());
    // a long letter is laid out as before
    let raw = format!("<p>{}</p>", "word ".repeat(20_000));
    assert!(matches!(ended(&paint(raw)), Piece::Done { .. }));
}

/// Re-review 4 (LOW): the blank went into the first place the src's URL
/// appeared — an `alt` or a `title` holding the same URL took it, the web
/// URL stayed in `src`, and the painter asked the web for it with pictures
/// off (the gate's blank and its "wanted" list caught it). The src is
/// replaced by its own place in the tag now: nothing is asked.
#[test]
fn an_alt_holding_the_src_url_does_not_take_its_blank() {
    let _one = serial();
    let u = "http://127.0.0.1:1";
    let raw = format!(
        r#"<img alt="{u}/d.png" src="{u}/d.png" width="300" height="100"><img title="{u}/t.gif" src="{u}/t.gif" width="1" height="1">"#
    );
    let pieces = paint(cleaned(&raw));
    let Piece::Done {
        fetch, log, asked, ..
    } = ended(&pieces)
    else {
        panic!("{:?}", ended(&pieces));
    };
    assert!(log.wanted.is_empty(), "the painter asked the web: {log:?}");
    assert!(log.answered.is_empty() && log.refused.is_empty());
    // the picture is still known (the bar, and what Show fetches); the
    // tracking pixel never
    assert_eq!(fetch, &vec![format!("{u}/d.png")]);
    assert!(asked);
}

/// Re-review 5 (LOW): a 1 × 400 picture was a tracker but a 400 × 1 was not
/// — the paper's `img{height:auto}` drops the height attribute, so only
/// the width was judged. An axis left `auto` beside a length is judged by
/// the laid-out box now (pictures off: the blank keeps the declared box).
#[test]
fn a_thin_picture_is_judged_alike_either_way_up() {
    let _one = serial();
    let u = "http://127.0.0.1:1";
    // the review's thin.html, and pixels made by a stylesheet on one axis
    let raw = format!(
        r#"<style>.px{{width:1px}}.bar{{height:1px}}</style><img src="{u}/thin2.png" width="1" height="400"><img src="{u}/wide.png" width="400" height="1"><img src="{u}/ok.png" width="40" height="40"><img class="px" src="{u}/px.png" width="40" height="40"><div class="bar" style="background:url({u}/bar.png)"></div><div style="width:2px;background:url({u}/dot.png)"></div>"#
    );
    let pieces = paint(cleaned(&raw));
    let Piece::Done { fetch, .. } = ended(&pieces) else {
        panic!("{:?}", ended(&pieces));
    };
    let mut fetch = fetch.clone();
    fetch.sort();
    let mut want: Vec<String> = ["bar.png", "ok.png", "thin2.png", "wide.png"]
        .iter()
        .map(|f| format!("{u}/{f}"))
        .collect();
    want.sort();
    // 1 × 400 and 400 × 1 alike (lines, fetched once allowed); a picture a
    // stylesheet makes 1 px wide is 1 × 1 as laid out (a tracker), as is an
    // empty 2 px block; a full-width 1 px bar is a line like the others
    assert_eq!(fetch, want);
}

/// Re-review 6 (LOW): "Sign in at paypal.com" going to another site opened
/// at once — only a text that was itself an address was held to the href.
/// An address among words asks first now (through the window, as a
/// person's press); the bubble's site part of a long host is whole.
#[test]
fn an_address_among_words_asks_before_it_opens() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, Message::Open(gmail("t-gh")));
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    let evil = "https://paypal.com.secure-login.account-verify.billing-update.evil.example/signin?session=1";
    {
        let o = a.open.as_mut().unwrap();
        let m = o.messages.last_mut().unwrap();
        m.html = Some(cleaned(&format!(
            r#"<p><a href="{evil}">Sign in at paypal.com</a> to keep your account.</p>"#
        )));
        m.id = "993".into();
    }
    run.push(a.paint_bodies());
    run.run(&mut a, &core, SOON, |a| {
        a.bodies.get("993").is_some_and(|b| b.stage == Stage::Ready)
    });
    let l = a.bodies["993"].links.first().cloned().expect("a link box");
    let at = ewe::iced::Point::new(l.x + l.w / 2.0, l.y + l.h / 2.0);
    let body = |m| Message::Body("993".into(), m);
    use ewe_mail::app::BodyMsg;
    run.send(&mut a, &core, body(BodyMsg::Moved(at)));
    assert_eq!(a.bodies["993"].hover.as_deref(), Some(evil));
    let (site, rest) = ewe_mail::body::link::site_and_rest(evil);
    assert_eq!(
        site,
        "https://paypal.com.secure-login.account-verify.billing-update.evil.example"
    );
    assert_eq!(rest, "/signin?session=1");
    assert_eq!(
        ewe_mail::body::link::bubble(evil),
        evil,
        "short enough: all of it"
    );
    run.send(&mut a, &core, body(BodyMsg::Press));
    let ask = a.link_ask.clone().expect("asked");
    assert_eq!(ask.said, "paypal.com");
    assert_eq!(
        ask.goes,
        "paypal.com.secure-login.account-verify.billing-update.evil.example"
    );
    run.settle(&mut a, &core, Duration::from_millis(100));
    assert!(
        !run.log.iter().any(|m| matches!(m, Message::Link(_))),
        "nothing opened before the answer"
    );
}

/// A plain body of 10 MB (or a body shown as its text: the same widget) was
/// shaped and wrapped whole on the UI thread, and a folded message's line
/// read all of its words on every frame. The window shows the first
/// SHOWN_TEXT of it and a line saying the rest is left out; the find sees
/// what is shown.
#[test]
fn a_ten_megabyte_text_shows_its_first_part() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = started(Params::default(), &mut run, &core);
    run.send(&mut a, &core, Message::Open(gmail("t-gh")));
    run.run(&mut a, &core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
    });
    let line = "a line of a very long letter, as plain as it gets\n";
    let text = format!(
        "early bird\n{}late bird\n",
        line.repeat(10 * 1024 * 1024 / line.len())
    );
    {
        let o = a.open.as_mut().unwrap();
        let m = o.messages.last_mut().unwrap();
        m.html = None;
        m.text = text.clone();
        m.id = "993".into();
        // an older message, folded to its line, as long
        let mut older = m.clone();
        older.id = "994".into();
        older.unread = false;
        o.messages.insert(0, older);
    }
    let m = a.open.as_ref().unwrap().messages.last().unwrap().clone();
    let shown = shown_text(&m);
    assert!(shown.len() <= SHOWN_TEXT && shown.ends_with('\n'));
    assert!(shown.starts_with("early bird\n"));

    let t = Instant::now();
    let mut ui = ewe::test::dark().app(&a, &core);
    assert!(ui.has_text(TOO_LONG), "the line under the text");
    drop(ui);
    let took = t.elapsed();
    eprintln!("laid out in {took:?}");
    assert!(took < Duration::from_secs(60), "{took:?}");

    // the find sees what is shown: "bird" once, never the one past the cut
    run.send(&mut a, &core, Message::Find(ewe_mail::find::Msg::Open));
    run.send(
        &mut a,
        &core,
        Message::Find(ewe_mail::find::Msg::Query("bird".into())),
    );
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert_eq!(ewe_mail::find::count(&a).1, 1);

    // a body shown as its text (too big to lay out) is cut the same way
    {
        let o = a.open.as_mut().unwrap();
        let m = o.messages.last_mut().unwrap();
        m.html = Some(format!("<p>{}</p>", "a".repeat(MAX_TEXT_BYTES + 1)));
    }
    let t = a.paint_bodies();
    run.push(t);
    run.run(&mut a, &core, SOON, |a| {
        a.bodies.get("993").is_some_and(|b| b.failed.is_some())
    });
    assert_eq!(a.bodies["993"].failed, Some(Why::TooBig));
    let mut ui = ewe::test::dark().app(&a, &core);
    assert!(ui.has_text("Shown as text"));
    assert!(ui.has_text(TOO_LONG));
    drop(ui);
    assert!(demo.pictures_asked().is_empty());
}
