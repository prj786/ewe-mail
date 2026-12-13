//! The find slice on the recording demo: find in a message (counts, where
//! the matches are, next/previous), the pointer's selection and Ctrl+C's
//! text (across inline elements and table cells, as far as Blitz lays text
//! out), the plain text's, the tiles painted only near the view, the
//! painter's bounded documents — and nothing ever asked of the web by any of
//! it (the gate unchanged).

mod common;

use std::time::Duration;

use common::*;
use ewe::iced::Task;
use ewe::iced::futures::StreamExt;
use ewe_mail::Message;
use ewe_mail::app::{BodyMsg, Quiet};
use ewe_mail::body::text::SelectOp;
use ewe_mail::body::worker::{self, Answer, Ask};
use ewe_mail::body::{Stage, TILE_CSS};
use ewe_mail::demo::Params;
use ewe_mail::find::{self, Msg, PlainOp, Sel};
use ewe_mail::{MailApp, body};
use iced_runtime::Action;

/// One test at a time: they share the one painter (the app's for its
/// life), and a test that fills its documents would evict another's.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Open a conversation of Gmail's inbox and wait for its newest body (HTML:
/// painted; plain: read).
fn open(thread: &str, run: &mut Runner, core: &ewe::app::Core) -> (MailApp, ewe_mail::demo::Demo) {
    let (mut a, demo) = started(Params::default(), run, core);
    run.send(&mut a, core, Message::Open(gmail(thread)));
    run.run(&mut a, core, SOON, |a| {
        a.open.as_ref().is_some_and(|o| !o.loading)
            && newest(a).is_some_and(|m| {
                m.html.is_none() || a.bodies.get(&m.id).is_some_and(|b| b.stage == Stage::Ready)
            })
    });
    (a, demo)
}

fn newest(a: &MailApp) -> Option<&mail_core::types::Message> {
    a.open.as_ref()?.messages.last()
}

fn newest_id(a: &MailApp) -> String {
    newest(a).unwrap().id.clone()
}

fn find(a: &mut MailApp, run: &mut Runner, core: &ewe::app::Core, q: &str) {
    run.send(a, core, Message::Find(Msg::Open));
    run.send(a, core, Message::Find(Msg::Query(q.into())));
    let seq = a.find.seq;
    run.run(a, core, SOON, |a| {
        a.bodies
            .values()
            .filter(|b| b.generation > 0)
            .all(|b| b.found.as_ref().is_some_and(|f| f.0 == seq))
    });
}

/// What a task writes to the clipboard (run to its end).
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
                Ok(Some(Action::Clipboard(iced_runtime::clipboard::Action::Write {
                    contents,
                    ..
                }))) => return Some(contents),
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return None,
            }
        }
    })
}

fn copy(a: &mut MailApp, core: &ewe::app::Core) -> Option<String> {
    clipboard(<MailApp as ewe::app::App>::update(
        a,
        core,
        Message::Find(Msg::Copy),
    ))
}

fn wait_selection(a: &mut MailApp, run: &mut Runner, core: &ewe::app::Core, id: &str) {
    run.run(a, core, SOON, |a| {
        a.bodies.get(id).is_some_and(|b| !b.selection.is_empty())
    });
    run.settle(a, core, Duration::from_millis(100));
}

#[test]
fn find_counts_the_matches_of_an_html_body_and_moves_through_them() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = open("t-wool", &mut run, &core);
    let id = newest_id(&a);
    find(&mut a, &mut run, &core, "omalo");
    // "a mill above Omalo" and "The mill above Omalo." (in <b>)
    assert_eq!(find::count(&a), (0, 2));
    let hits = a.bodies[&id].found.as_ref().unwrap().1.clone();
    assert_eq!(hits.len(), 2);
    let (r0, r1) = (hits[0][0], hits[1][0]);
    assert!(r0.y < r1.y, "in document order: {r0:?} {r1:?}");
    for r in [r0, r1] {
        assert!(
            r.w > 20.0 && r.h > 10.0 && r.x >= 0.0,
            "a word's box: {r:?}"
        );
        assert!(r.x + r.w <= a.bodies[&id].width + 0.5, "{r:?}");
    }
    let marks = find::marks(&a, &id);
    assert_eq!(marks.found.len(), 2);
    assert_eq!(marks.current, Some(0));

    // next, next (wraps), previous
    run.send(&mut a, &core, Message::Find(Msg::Next));
    assert_eq!(find::count(&a), (1, 2));
    assert_eq!(find::marks(&a, &id).current, Some(1));
    run.send(&mut a, &core, Message::Find(Msg::Next));
    assert_eq!(find::count(&a).0, 0);
    run.send(&mut a, &core, Message::Find(Msg::Previous));
    assert_eq!(find::count(&a).0, 1);

    // a match sits where Blitz drew it: "Read the issue" inside its link's box
    find(&mut a, &mut run, &core, "read the issue");
    assert_eq!(find::count(&a).1, 1);
    let m = a.bodies[&id].found.as_ref().unwrap().1[0][0];
    let l = a.bodies[&id]
        .links
        .iter()
        .find(|l| l.href.ends_with("/issue/42"))
        .unwrap()
        .clone();
    assert!(
        m.x >= l.x - 1.0
            && m.x + m.w <= l.x + l.w + 1.0
            && m.y >= l.y - 1.0
            && m.y + m.h <= l.y + l.h + 1.0,
        "the match {m:?} in the link {l:?}"
    );

    // case folded, every one: "wool" in "Tushetian wool" and "woolweekly.example"
    find(&mut a, &mut run, &core, "WOOL");
    assert_eq!(find::count(&a).1, 2);
    // nothing
    find(&mut a, &mut run, &core, "zzzz");
    assert_eq!(find::count(&a), (0, 0));
    // Esc closes the bar and leaves the conversation open
    run.send(&mut a, &core, Message::Key(ewe_mail::app::Key::Back));
    assert!(!a.find.shown(&a) && a.open.is_some());
    assert!(
        demo.pictures_asked().is_empty(),
        "find asked nothing of the web"
    );
}

#[test]
fn find_in_a_plain_text() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = open("t-long", &mut run, &core);
    let id = newest_id(&a);
    find(&mut a, &mut run, &core, "corner");
    assert_eq!(find::count(&a), (0, 2));
    let text = newest(&a).unwrap().text.clone();
    let (m, cur) = find::plain_marks(&a, &id, &text);
    assert_eq!(m.len(), 2);
    assert_eq!(&text[m[0].clone()], "corner");
    assert_eq!(&text[m[1].clone()], "corner");
    assert_eq!(cur, Some(0));
    // closing the bar makes the current match the selection: Ctrl+C copies it
    run.send(&mut a, &core, Message::Find(Msg::Next));
    run.send(&mut a, &core, Message::Find(Msg::Close));
    assert!(matches!(a.find.sel, Some(Sel::Plain { .. })));
    assert_eq!(copy(&mut a, &core).as_deref(), Some("corner"));
}

#[test]
fn a_selection_copies_its_text_across_inline_elements_and_table_cells() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = open("t-order", &mut run, &core);
    let id = newest_id(&a);
    // across the receipt's table: two rows, two cells each
    run.send(
        &mut a,
        &core,
        Message::Find(Msg::SelectText(
            id.clone(),
            (Quiet::from("Chikhirtma"), 0),
            (Quiet::from("6.50"), 0),
        )),
    );
    wait_selection(&mut a, &mut run, &core, &id);
    assert!(a.bodies[&id].selection.len() >= 4, "a box per cell line");
    assert_eq!(
        copy(&mut a, &core).as_deref(),
        Some("Chikhirtma kit, 2 servings\t24.00 ₾\nSvan salt, 200 g\t6.50")
    );

    // inline elements run on: "The mill above Omalo." is in <b>
    let (mut a, _demo) = open("t-wool", &mut run, &core);
    let id = newest_id(&a);
    run.send(
        &mut a,
        &core,
        Message::Find(Msg::SelectText(
            id.clone(),
            (Quiet::from("one carding"), 0),
            (Quiet::from("We spent"), 0),
        )),
    );
    wait_selection(&mut a, &mut run, &core, &id);
    assert_eq!(
        copy(&mut a, &core).as_deref(),
        Some(
            "one carding machine from 1961, and a view the owners say they never get tired of. We spent"
        )
    );
    run.send(
        &mut a,
        &core,
        Message::Find(Msg::SelectText(
            id.clone(),
            (Quiet::from("Good morning"), 0),
            (Quiet::from("Three generations"), 0),
        )),
    );
    wait_selection(&mut a, &mut run, &core, &id);
    let text = copy(&mut a, &core).unwrap();
    assert!(text.starts_with("Good morning. This week:"), "{text}");
    assert!(
        text.ends_with("issue 40.\nThe mill above Omalo. Three generations"),
        "paragraphs on their own lines, <b> runs on: {text:?}"
    );
    assert!(demo.pictures_asked().is_empty());
}

#[test]
fn the_pointer_selects_a_word_a_paragraph_and_a_drag() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = open("t-wool", &mut run, &core);
    let id = newest_id(&a);
    find(&mut a, &mut run, &core, "Tushetian");
    let r = a.bodies[&id].found.as_ref().unwrap().1[0][0];
    run.send(&mut a, &core, Message::Find(Msg::Close));
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);

    // a double click: the word
    run.send(
        &mut a,
        &core,
        Message::Body(id.clone(), BodyMsg::Select(SelectOp::Start(cx, cy, 2))),
    );
    wait_selection(&mut a, &mut run, &core, &id);
    assert_eq!(copy(&mut a, &core).as_deref(), Some("Tushetian"));
    let s = a.bodies[&id].selection[0];
    assert!(
        (s.x - r.x).abs() < 1.0 && (s.w - r.w).abs() < 1.0,
        "{s:?} vs {r:?}"
    );

    // a triple click: the paragraph
    run.send(
        &mut a,
        &core,
        Message::Body(id.clone(), BodyMsg::Select(SelectOp::Start(cx, cy, 3))),
    );
    run.settle(&mut a, &core, Duration::from_millis(200));
    let p = copy(&mut a, &core).unwrap();
    assert!(
        p.starts_with("Good morning.") && p.ends_with("after issue 40."),
        "{p}"
    );

    // a press at the word's start, a drag to its end
    run.send(
        &mut a,
        &core,
        Message::Body(
            id.clone(),
            BodyMsg::Select(SelectOp::Start(r.x + 0.5, cy, 1)),
        ),
    );
    for k in 1..=4 {
        let x = r.x + r.w * k as f32 / 4.0 - 0.5;
        run.send(
            &mut a,
            &core,
            Message::Body(id.clone(), BodyMsg::Select(SelectOp::Drag(x, cy))),
        );
    }
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert_eq!(copy(&mut a, &core).as_deref(), Some("Tushetian"));

    // Shift+click extends it to the next word's end
    run.send(
        &mut a,
        &core,
        Message::Body(
            id.clone(),
            BodyMsg::Select(SelectOp::Extend(r.x + r.w + 30.0, cy)),
        ),
    );
    run.settle(&mut a, &core, Duration::from_millis(200));
    let t = copy(&mut a, &core).unwrap();
    assert!(t.starts_with("Tushetian wo"), "{t}");

    // a click: nothing selected, nothing to copy
    run.send(
        &mut a,
        &core,
        Message::Body(id.clone(), BodyMsg::Select(SelectOp::Start(cx, cy, 1))),
    );
    run.settle(&mut a, &core, Duration::from_millis(200));
    assert!(a.bodies[&id].selection.is_empty());
    assert_eq!(copy(&mut a, &core), None);
}

#[test]
fn a_plain_text_selects_and_copies_its_bytes() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = open("t-long", &mut run, &core);
    let id = newest_id(&a);
    let text = newest(&a).unwrap().text.clone();
    let at = text.find("rosemary").unwrap();
    // a double click on "rosemary"
    run.send(
        &mut a,
        &core,
        Message::Find(Msg::Plain(id.clone(), PlainOp::Start(at + 3, 2))),
    );
    assert_eq!(copy(&mut a, &core).as_deref(), Some("rosemary"));
    // a press and a drag over lines
    let from = text.find("Keep the mint").unwrap();
    let to = text.find("in the corner").unwrap() + "in the corner".len();
    run.send(
        &mut a,
        &core,
        Message::Find(Msg::Plain(id.clone(), PlainOp::Start(from, 1))),
    );
    run.send(
        &mut a,
        &core,
        Message::Find(Msg::Plain(id.clone(), PlainOp::Drag(to))),
    );
    let t = copy(&mut a, &core).unwrap();
    assert!(t.starts_with("Keep the mint") && t.ends_with("in the corner") && t.contains('\n'));
    // Shift+click extends from the same anchor
    run.send(
        &mut a,
        &core,
        Message::Find(Msg::Plain(id.clone(), PlainOp::Extend(from + 4))),
    );
    assert_eq!(copy(&mut a, &core).as_deref(), Some("Keep"));
    // a triple click: the line
    run.send(
        &mut a,
        &core,
        Message::Find(Msg::Plain(id.clone(), PlainOp::Start(from, 3))),
    );
    assert_eq!(
        copy(&mut a, &core).as_deref(),
        Some(
            "Yes — thyme and rosemary will love it there. Keep the mint in a pot or it takes over."
        )
    );
}

#[test]
fn a_long_body_paints_only_the_tiles_near_the_view() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, demo) = open("t-gh", &mut run, &core);
    // a long HTML body (~40 screens) in place of the release mail's text
    let html: String = (0..400)
        .map(|i| format!("<p>Paragraph {i}: the quick brown fox jumps over the lazy dog, again and again and again, until the line wraps at least once or twice.</p>"))
        .collect();
    {
        let o = a.open.as_mut().unwrap();
        let m = o.messages.last_mut().unwrap();
        m.html = Some(mail_core::clean::clean(&html, &Default::default()).html);
        m.id = "999".into();
    }
    let t = a.paint_bodies();
    run.push(t);
    run.run(&mut a, &core, SOON, |a| {
        a.bodies.get("999").is_some_and(|b| b.stage == Stage::Ready)
    });
    let b = &a.bodies["999"];
    let n = b.tiles.len();
    assert!(n > 20, "a long body: {n} tiles, {} px", b.css_height);
    let painted: Vec<usize> = (0..n).filter(|i| b.tiles[*i].image.is_some()).collect();
    assert_eq!(painted, vec![0], "only the first screen at first");

    // scrolled to the middle: the tiles there (and the margin), nothing else
    let mid = 12.0 * TILE_CSS + 100.0;
    run.send(
        &mut a,
        &core,
        Message::Body("999".into(), BodyMsg::Visible(mid, mid + 700.0)),
    );
    run.run(&mut a, &core, SOON, |a| {
        a.bodies["999"].tiles[12].image.is_some()
    });
    run.settle(&mut a, &core, Duration::from_millis(200));
    let b = &a.bodies["999"];
    let painted: Vec<usize> = (0..n).filter(|i| b.tiles[*i].image.is_some()).collect();
    assert!(painted.contains(&12), "{painted:?}");
    assert!(
        painted.iter().all(|i| *i == 0 || (11..=13).contains(i)),
        "only near the view: {painted:?}"
    );

    // scrolled through all of it: the painted tiles stay within the budget
    for i in 0..n {
        let top = i as f32 * TILE_CSS;
        run.send(
            &mut a,
            &core,
            Message::Body("999".into(), BodyMsg::Visible(top, top + 700.0)),
        );
        run.run(&mut a, &core, SOON, |a| {
            a.bodies["999"].tiles[i].image.is_some()
        });
    }
    let b = &a.bodies["999"];
    assert!(
        b.bytes() <= body::TILE_BUDGET + 3 * b.tiles[0].bytes,
        "{} bytes kept",
        b.bytes()
    );
    assert!(
        b.tiles[0].image.is_none() || b.bytes() <= body::TILE_BUDGET,
        "far tiles dropped"
    );
    assert!(demo.pictures_asked().is_empty());
}

#[test]
fn the_painter_keeps_a_few_documents_and_drops_the_oldest() {
    let _one = serial();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let job = |i: usize| body::engine::Job {
        body: format!("<p>Body {i}</p>"),
        paper: body::prepare::Paper {
            paper: "#ffffff".into(),
            ink: "#111111".into(),
            pad: 16.0,
        },
        show: false,
        css_width: 300.0,
        scale: 1.0,
        pictures: Default::default(),
        tile_css: TILE_CSS,
        first: vec![0],
    };
    let mut gens = Vec::new();
    for i in 0..worker::MAX_DOCS + 3 {
        let g = worker::next_generation();
        gens.push(g);
        let s = worker::paint(job(i), g, Default::default());
        let pieces: Vec<_> = rt.block_on(s.collect());
        assert_eq!(pieces.len(), 3, "laid, the first tiles, done");
    }
    rt.block_on(async {
        assert!(worker::kept().await <= worker::MAX_DOCS);
        assert_eq!(
            worker::ask(gens[0], Ask::Copy).await,
            Some(Answer::Gone),
            "the oldest is gone"
        );
        let last = *gens.last().unwrap();
        match worker::ask(last, Ask::Find("body".into())).await {
            Some(Answer::Found(m)) => assert_eq!(m.len(), 1),
            other => panic!("the newest is kept: {other:?}"),
        }
        worker::forget(last);
        assert_eq!(worker::ask(last, Ask::Copy).await, Some(Answer::Gone));
    });
}

#[test]
fn a_late_answer_never_lands() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = open("t-wool", &mut run, &core);
    let id = newest_id(&a);
    let g = a.bodies[&id].generation;
    let sel_seq = a.bodies[&id].sel_seq;
    let fake = vec![ewe_mail::body::text::Rect {
        x: 1.0,
        y: 1.0,
        w: 9.0,
        h: 9.0,
    }];
    // an older paint's answer
    run.send(
        &mut a,
        &core,
        Message::Body(
            id.clone(),
            BodyMsg::Answer(g - 1, sel_seq, Answer::Selection(fake.clone())),
        ),
    );
    assert!(a.bodies[&id].selection.is_empty());
    // an older selection step's answer
    run.send(
        &mut a,
        &core,
        Message::Body(
            id.clone(),
            BodyMsg::Answer(g, sel_seq + 7, Answer::Selection(fake.clone())),
        ),
    );
    assert!(a.bodies[&id].selection.is_empty());
    // an older find's answer
    find(&mut a, &mut run, &core, "omalo");
    let seq = a.find.seq;
    run.send(
        &mut a,
        &core,
        Message::Body(
            id.clone(),
            BodyMsg::Answer(g, seq - 1, Answer::Found(vec![fake])),
        ),
    );
    assert_eq!(find::count(&a).1, 2);
}

#[test]
fn debug_prints_no_find_or_copied_text() {
    let _one = serial();
    let core = core();
    let mut run = Runner::new();
    let (mut a, _demo) = open("t-wool", &mut run, &core);
    let id = newest_id(&a);
    find(&mut a, &mut run, &core, "Tushetian");
    run.send(&mut a, &core, Message::Find(Msg::Close));
    run.send(
        &mut a,
        &core,
        Message::Find(Msg::SelectText(
            id.clone(),
            (Quiet::from("carding"), 0),
            (Quiet::from("machine"), 0),
        )),
    );
    wait_selection(&mut a, &mut run, &core, &id);
    let mut all = run
        .log
        .iter()
        .map(|m| format!("{m:?}"))
        .collect::<Vec<_>>()
        .join("\n");
    all.push_str(&format!("{a:?} {:?}", a.find));
    for secret in ["Tushetian", "carding", "machine", "Omalo"] {
        assert!(!all.contains(secret), "{secret:?} in a Debug");
    }
}
