//! The backend end to end against the stand-ins (docs/PLAN.md §7): accounts
//! → folders → conversations (cache then live) → thread → mark → move_to +
//! undo → send (SMTP + APPEND; Gmail raw + threadId) → new mail by IDLE and
//! by history. `tests/mail.sh` starts the stand-ins and sets the sandbox;
//! without `EWE_MAIL_E2E` this test only says so and passes.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use mail_core::sync::{Event, Mail};
use mail_core::types::{Draft, Person, ReplyRef, Row};
use serde_json::{json, Value};
use tokio::sync::broadcast::Receiver;

const IMAP: &str = "imap:tester@example.org";
const GMAIL: &str = "google:me@gmail.example";

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("{k} must be set — run tests/mail.sh"))
}

/// One line to the IMAP stand-in's control port → its JSON answer.
fn imap_ctl(line: &str) -> Value {
    let mut s = TcpStream::connect((
        "127.0.0.1",
        env("EWE_STANDIN_IMAP_CTL").parse::<u16>().unwrap(),
    ))
    .unwrap();
    s.write_all(format!("{line}\n").as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    serde_json::from_str(out.trim()).unwrap()
}

/// A control call to the fake Gmail.
fn gmail_ctl(method: &str, path: &str) -> Value {
    let base = env("EWE_MAIL_GMAIL_API");
    let port: u16 = base.rsplit(':').next().unwrap().parse().unwrap();
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())
        .unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let text = String::from_utf8_lossy(&out);
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("{}");
    serde_json::from_str(body.trim()).unwrap_or(Value::Null)
}

fn rows(v: &Value) -> Vec<Row> {
    serde_json::from_value(v["rows"].clone()).unwrap()
}

async fn wait_for(rx: &mut Receiver<Event>, secs: u64, pred: impl Fn(&Event) -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < until {
        match tokio::time::timeout(until - Instant::now(), rx.recv()).await {
            Ok(Ok(e)) => {
                if pred(&e) {
                    return true;
                }
            }
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            _ => return false,
        }
    }
    false
}

/// Poll a folder's list until it holds `n` rows (the refresh behind a
/// move or a send lands in its own time).
async fn until_rows(mail: &Mail, account: &str, folder: &str, n: usize, secs: u64) -> bool {
    let until = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < until {
        let v = mail
            .conversations(Some(account), folder, "", None)
            .await
            .unwrap();
        if rows(&v).len() == n {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

fn person(email: &str) -> Person {
    Person::new("", email)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn end_to_end() {
    if std::env::var("EWE_MAIL_E2E").is_err() {
        eprintln!("e2e: skipped — tests/mail.sh starts the stand-ins and runs it");
        return;
    }
    let mail = Mail::open().expect("a cache under XDG_CACHE_HOME");
    let mut rx = mail.subscribe();

    // ── accounts ────────────────────────────────────────────────────────
    let a = mail.accounts().await;
    eprintln!("accounts: {a}");
    let list = a["accounts"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{a}");
    assert_eq!(list[0]["id"], GMAIL);
    assert_eq!(list[0]["kind"], "gmail");
    assert_eq!(list[0]["can_send"], true);
    assert_eq!(list[1]["id"], IMAP);
    assert_eq!(list[1]["email"], "tester@example.org");
    assert_eq!(list[1]["name"], "Tester");
    assert_eq!(list[1]["can_send"], true);
    assert_eq!(a["google"]["mail"], "full");
    assert_eq!(a["google"]["signed_in"], true);

    // ── folders ─────────────────────────────────────────────────────────
    let f = mail.folders(IMAP).await.unwrap();
    let roles: Vec<&str> = f.iter().map(|f| f.role.as_str()).collect();
    assert_eq!(roles[0], "inbox");
    for r in ["sent", "drafts", "archive", "spam", "trash"] {
        assert!(roles.contains(&r), "{roles:?}");
    }
    let inbox = f.iter().find(|f| f.role == "inbox").unwrap();
    assert_eq!(inbox.id, "INBOX");
    assert_eq!(inbox.name, "Inbox");
    assert_eq!(inbox.total, 3);
    assert_eq!(inbox.unread, 2);
    let lists = f.iter().find(|f| f.id == "Lists/ewe").unwrap();
    assert_eq!((lists.name.as_str(), lists.depth), ("ewe", 1));

    let g = mail.folders(GMAIL).await.unwrap();
    assert_eq!(g[0].role, "inbox");
    assert_eq!(g[0].id, "INBOX");
    assert!(g.iter().any(|f| f.id == "ALL" && f.role == "all"));
    assert!(g
        .iter()
        .any(|f| f.id == "Label_1" && f.name == "ewe" && f.depth == 1));
    assert!(!g
        .iter()
        .any(|f| f.id == "UNREAD" || f.id.starts_with("CATEGORY_")));

    // ── conversations: live, then the cache ─────────────────────────────
    let c1 = mail
        .conversations(Some(IMAP), "INBOX", "", None)
        .await
        .unwrap();
    assert_eq!(c1["source"], "live");
    assert_eq!(c1["offline"], false);
    let r1 = rows(&c1);
    assert_eq!(r1.len(), 2, "{c1}");
    let lunch = &r1[0];
    assert_eq!(lunch.thread, "<lunch-1@example.org>");
    assert_eq!(lunch.key, format!("{IMAP}|INBOX|<lunch-1@example.org>"));
    assert_eq!(lunch.ids, vec!["101", "103"]);
    assert_eq!(lunch.count, 2);
    assert!(lunch.unread && lunch.attachments && !lunch.starred);
    assert_eq!(lunch.subject, "Lunch on Friday?");
    assert!(lunch.snippet.contains("noon"), "{}", lunch.snippet);
    assert_eq!(lunch.people[0].email, "ops@example.org");
    assert_eq!(
        lunch.people[1],
        Person::new("Nino Berað", "nino@example.org")
    );
    let news = &r1[1];
    assert_eq!(news.subject, "Seen already");
    assert!(!news.unread);
    assert_eq!(news.snippet, "Plain words.");
    let c2 = mail
        .conversations(Some(IMAP), "inbox", "", None)
        .await
        .unwrap();
    assert_eq!(c2["source"], "cache");
    assert_eq!(rows(&c2), r1);

    // every inbox at once
    let all = mail.conversations(None, "inbox", "", None).await.unwrap();
    let ra = rows(&all);
    assert!(ra.len() >= 4, "{all}");
    assert!(ra.windows(2).all(|w| w[0].date >= w[1].date));
    assert!(ra.iter().any(|r| r.account == GMAIL) && ra.iter().any(|r| r.account == IMAP));

    // ── thread and message ──────────────────────────────────────────────
    let t = mail
        .thread(IMAP, "INBOX", "<lunch-1@example.org>")
        .await
        .unwrap();
    let ms = t["messages"].as_array().unwrap();
    assert_eq!(ms.len(), 2);
    assert_eq!(ms[0]["id"], "101");
    assert!(ms[0]["text"].as_str().unwrap().contains("Are we still"));
    assert_eq!(ms[0]["from"]["name"], "Nino Berað");
    assert_eq!(ms[0]["html"], Value::Null);
    assert_eq!(ms[1]["attachments"][0]["name"], "notes.pdf");
    assert_eq!(ms[1]["attachments"][0]["mime"], "application/pdf");
    assert_eq!(ms[1]["in_reply_to"], "<lunch-1@example.org>");
    assert_eq!(ms[1]["trusted"], false);

    let m = mail.message(IMAP, "INBOX", "102").await.unwrap();
    let html = m["html"].as_str().unwrap();
    assert!(html.contains("<style>"), "{html}");
    assert!(!html.contains("script"));
    assert_eq!(m["remote"], true);
    assert_eq!(m["trusted"], false);
    assert!(
        m["text"].as_str().unwrap().contains("Plain words"),
        "the plain part is the text"
    );
    assert!(html.contains("Rich <b>words</b>"));
    assert_eq!(m["thread"], "<news-1@example.org>");
    mail.trust_sender("news@example.org").unwrap();
    let m = mail.message(IMAP, "INBOX", "102").await.unwrap();
    assert_eq!(m["trusted"], true);

    let (name, mime, bytes) = mail.attachment(IMAP, "INBOX", "103", 0).await.unwrap();
    assert_eq!(
        (name.as_str(), mime.as_str()),
        ("notes.pdf", "application/pdf")
    );
    assert_eq!(bytes, b"%PDF-1.4\n");

    // ids are checked
    assert!(mail.message(IMAP, "INBOX", "1 FLAGS").await.is_err());
    assert!(mail
        .mark(GMAIL, "INBOX", &["ZZ".into()], "read")
        .await
        .is_err());
    assert!(mail.thread(IMAP, "INBOX\" (X)", "<x>").await.is_err());

    // ── mark ────────────────────────────────────────────────────────────
    mail.mark(IMAP, "INBOX", &["101".into()], "read")
        .await
        .unwrap();
    let dump = imap_ctl("DUMP");
    assert!(dump["INBOX"]["101"]
        .as_array()
        .unwrap()
        .contains(&json!("\\Seen")));
    let c = mail
        .conversations(Some(IMAP), "INBOX", "", None)
        .await
        .unwrap();
    assert!(rows(&c)[0].unread, "103 is still unread");
    mail.mark(IMAP, "INBOX", &["103".into()], "read")
        .await
        .unwrap();
    let c = mail
        .conversations(Some(IMAP), "INBOX", "", None)
        .await
        .unwrap();
    assert!(!rows(&c)[0].unread);
    mail.mark(IMAP, "INBOX", &["101".into()], "star")
        .await
        .unwrap();
    assert!(
        rows(
            &mail
                .conversations(Some(IMAP), "INBOX", "", None)
                .await
                .unwrap()
        )[0]
        .starred
    );

    // ── move_to and undo ────────────────────────────────────────────────
    let mv = mail
        .move_to(IMAP, "INBOX", &["102".into()], "trash")
        .await
        .unwrap();
    assert_eq!(mv["ok"], true);
    assert_eq!(mv["undo"]["folder"], "Trash");
    let moved: Vec<String> = serde_json::from_value(mv["undo"]["ids"].clone()).unwrap();
    assert_eq!(moved.len(), 1);
    let dump = imap_ctl("DUMP");
    assert!(dump["INBOX"].get("102").is_none());
    assert!(dump["Trash"].get(&moved[0]).is_some());
    assert_eq!(
        rows(
            &mail
                .conversations(Some(IMAP), "INBOX", "", None)
                .await
                .unwrap()
        )
        .len(),
        1
    );
    let back = mail.move_to(IMAP, "Trash", &moved, "INBOX").await.unwrap();
    assert_eq!(back["undo"]["folder"], "INBOX");
    let dump = imap_ctl("DUMP");
    assert_eq!(dump["INBOX"].as_object().unwrap().len(), 3);
    assert!(dump["Trash"].as_object().unwrap().is_empty());
    // the list shows it again once the refresh the move triggered lands
    assert!(
        until_rows(&mail, IMAP, "INBOX", 2, 10).await,
        "the moved-back message returns to the list"
    );
    assert!(mail
        .move_to(IMAP, "INBOX", &["101".into()], "Nowhere")
        .await
        .is_err());

    // ── send over SMTP, filed in Sent ───────────────────────────────────
    let draft = Draft {
        account: IMAP.into(),
        to: vec![Person::new("Nino Berað", "nino@example.org")],
        cc: vec![],
        bcc: vec![person("hidden@example.org")],
        subject: "Re: Lunch on Friday?".into(),
        text: "Yes!\n\n> Are we still on for lunch?\n".into(),
        html: "<html><body><div><b>Yes!</b></div></body></html>".into(),
        reply: Some(ReplyRef {
            account: IMAP.into(),
            folder: "INBOX".into(),
            id: "101".into(),
        }),
        forward: false,
        attachments: vec![],
    };
    mail.send(&draft).await.unwrap();
    let out = std::path::PathBuf::from(env("EWE_STANDIN_SMTP_OUT"));
    let eml = std::fs::read_to_string(out.join("1.eml")).unwrap();
    assert!(eml.contains("In-Reply-To: <lunch-1@example.org>"), "{eml}");
    assert!(eml.contains("References: <lunch-1@example.org>"));
    assert!(eml.contains("Subject: Re: Lunch on Friday?"));
    assert!(eml.contains("multipart/alternative") && eml.contains("<b>Yes!</b>"));
    assert!(
        !eml.contains("hidden@example.org"),
        "Bcc stays out of the bytes"
    );
    let envelope: Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("1.json")).unwrap()).unwrap();
    assert_eq!(envelope["from"], "tester@example.org");
    assert_eq!(
        envelope["to"],
        json!(["nino@example.org", "hidden@example.org"])
    );
    let dump = imap_ctl("DUMP");
    let sent = dump["Sent"].as_object().unwrap();
    assert_eq!(sent.len(), 1, "APPEND filed the copy");
    assert!(sent
        .values()
        .next()
        .unwrap()
        .as_array()
        .unwrap()
        .contains(&json!("\\Seen")));
    // the reply shows in the thread, from Sent
    let t = mail
        .thread(IMAP, "INBOX", "<lunch-1@example.org>")
        .await
        .unwrap();
    let ms = t["messages"].as_array().unwrap();
    assert_eq!(ms.len(), 3, "{t}");
    assert_eq!(ms[2]["folder"], "Sent");
    assert_eq!(ms[2]["subject"], "Re: Lunch on Friday?");
    assert!(ms[2]["text"].as_str().unwrap().starts_with("Yes!"));

    // ── new mail by IDLE ────────────────────────────────────────────────
    while rx.try_recv().is_ok() {} // events of the moves above are not the news
    let fresh = imap_ctl("NEW");
    assert_eq!(fresh["ok"], true);
    assert!(
        wait_for(
            &mut rx,
            20,
            |e| matches!(e, Event::New { account, count } if account == IMAP && *count == 1)
        )
        .await,
        "IDLE should wake the watcher"
    );
    assert!(until_rows(&mail, IMAP, "INBOX", 3, 10).await);
    let c = mail
        .conversations(Some(IMAP), "INBOX", "", None)
        .await
        .unwrap();
    let r = rows(&c);
    assert_eq!(r[0].subject, "New mail 1");
    assert!(r[0].unread);
    let acc = mail.accounts().await;
    assert_eq!(acc["accounts"][1]["unread"], 1, "{acc}");
    assert_eq!(acc["accounts"][1]["state"], "ok");

    // search is live
    let s = mail
        .conversations(Some(IMAP), "INBOX", "noon", None)
        .await
        .unwrap();
    assert_eq!(s["source"], "live");
    assert_eq!(rows(&s).len(), 1);
    assert_eq!(rows(&s)[0].thread, "<lunch-1@example.org>");

    // ── Gmail ───────────────────────────────────────────────────────────
    let gc = mail
        .conversations(Some(GMAIL), "INBOX", "", None)
        .await
        .unwrap();
    let gr = rows(&gc);
    assert_eq!(gr.len(), 2, "{gc}");
    let dinner = &gr[0];
    assert_eq!(dinner.subject, "Dinner on Friday");
    assert_eq!(dinner.count, 2);
    assert!(dinner.unread && !dinner.starred);
    assert_eq!(dinner.people[0].email, "gio@example.org");
    assert_eq!(dinner.people[1].email, "nino@example.org");
    let order = &gr[1];
    assert!(order.starred);
    assert_eq!(order.snippet, "It shipped & it's on the way.");
    assert_eq!(
        mail.conversations(Some(GMAIL), "INBOX", "", None)
            .await
            .unwrap()["source"],
        "cache"
    );

    let t = mail.thread(GMAIL, "INBOX", &dinner.thread).await.unwrap();
    let ms = t["messages"].as_array().unwrap();
    assert_eq!(ms.len(), 2);
    assert_eq!(ms[0]["from"]["email"], "nino@example.org");
    assert_eq!(ms[0]["unread"], true);
    assert_eq!(ms[1]["unread"], false);
    assert_eq!(ms[0]["thread"], dinner.thread);

    mail.mark(GMAIL, "INBOX", &dinner.ids, "read")
        .await
        .unwrap();
    let d = gmail_ctl("GET", "/_control/dump");
    for id in &dinner.ids {
        assert!(!d[id]["labels"]
            .as_array()
            .unwrap()
            .contains(&json!("UNREAD")));
    }
    let mv = mail
        .move_to(GMAIL, "INBOX", &order.ids, "archive")
        .await
        .unwrap();
    assert_eq!(mv["undo"]["folder"], "ALL");
    let d = gmail_ctl("GET", "/_control/dump");
    assert!(!d[&order.ids[0]]["labels"]
        .as_array()
        .unwrap()
        .contains(&json!("INBOX")));
    assert_eq!(
        rows(
            &mail
                .conversations(Some(GMAIL), "INBOX", "", None)
                .await
                .unwrap()
        )
        .len(),
        1
    );
    mail.move_to(GMAIL, "ALL", &order.ids, "inbox")
        .await
        .unwrap();
    let d = gmail_ctl("GET", "/_control/dump");
    assert!(d[&order.ids[0]]["labels"]
        .as_array()
        .unwrap()
        .contains(&json!("INBOX")));
    let mv = mail
        .move_to(GMAIL, "INBOX", &order.ids, "trash")
        .await
        .unwrap();
    assert_eq!(mv["undo"]["folder"], "TRASH");
    mail.move_to(GMAIL, "TRASH", &order.ids, "inbox")
        .await
        .unwrap();
    let d = gmail_ctl("GET", "/_control/dump");
    let labels = d[&order.ids[0]]["labels"].as_array().unwrap();
    assert!(labels.contains(&json!("INBOX")) && !labels.contains(&json!("TRASH")));

    // send through Gmail: raw with Bcc, threadId of the reply
    let draft = Draft {
        account: GMAIL.into(),
        to: vec![person("nino@example.org")],
        cc: vec![],
        bcc: vec![person("hidden@example.org")],
        subject: "Re: Dinner on Friday".into(),
        text: "Seven then.".into(),
        html: String::new(),
        reply: Some(ReplyRef {
            account: GMAIL.into(),
            folder: "INBOX".into(),
            id: dinner.ids[0].clone(),
        }),
        forward: false,
        attachments: vec![],
    };
    mail.send(&draft).await.unwrap();
    let sent = gmail_ctl("GET", "/_control/sent");
    assert_eq!(sent.as_array().unwrap().len(), 1, "{sent}");
    assert_eq!(sent[0]["threadId"], dinner.thread);
    let raw = sent[0]["raw"].as_str().unwrap();
    assert!(raw.contains("Bcc: hidden@example.org"), "{raw}");
    assert!(raw.contains("In-Reply-To: <g-dinner-1@example.org>"));
    assert!(
        raw.contains("From: \"Me Myself\" <me@gmail.example>")
            || raw.contains("From: Me Myself <me@gmail.example>"),
        "{raw}"
    );

    // new mail by history
    while rx.try_recv().is_ok() {}
    let fresh = gmail_ctl("POST", "/_control/new");
    assert_eq!(fresh["ok"], true);
    assert!(
        wait_for(
            &mut rx,
            20,
            |e| matches!(e, Event::New { account, count } if account == GMAIL && *count == 1)
        )
        .await,
        "history.list should find the new message"
    );
    let gr = rows(
        &mail
            .conversations(Some(GMAIL), "INBOX", "", None)
            .await
            .unwrap(),
    );
    assert_eq!(gr.len(), 3);
    assert_eq!(gr[0].subject, "New Gmail 1");

    // ── people, settings ────────────────────────────────────────────────
    let s = mail.suggest("ni");
    assert!(s.iter().any(|p| p.email == "nino@example.org"), "{s:?}");
    let s = mail.suggest("hid");
    assert_eq!(s[0].email, "hidden@example.org");
    assert!(mail.suggest("").is_empty());

    let st = mail.settings().await;
    assert_eq!(st["remote_images"], "ask");
    assert_eq!(st["mark_read"], "open");
    mail.set_setting("remote_images", &json!("always"))
        .await
        .unwrap();
    mail.set_setting("signatures.Tester@example.org", &json!("-- \nTester"))
        .await
        .unwrap();
    assert!(mail
        .set_setting("remote_images", &json!("never"))
        .await
        .is_err());
    let st = mail.settings().await;
    assert_eq!(st["remote_images"], "always");
    assert_eq!(st["signatures"]["tester@example.org"], "-- \nTester");

    assert!(mail.open_link("javascript:alert(1)").is_err());
    assert!(mail.open_sync("nowhere").is_err());

    // ── the shipped (old) ewe-mail: one account, no SMTP ────────────────
    std::env::set_var("EWE_STANDIN_OLD_CLI", "1");
    let a = mail.load_accounts().await;
    std::env::remove_var("EWE_STANDIN_OLD_CLI");
    let imap_acc = a["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "imap")
        .unwrap();
    assert_eq!(imap_acc["id"], IMAP);
    assert_eq!(imap_acc["can_send"], false);
    assert!(
        imap_acc["message"].as_str().unwrap().contains("ewe Sync"),
        "{imap_acc}"
    );
    let a = mail.load_accounts().await;
    assert_eq!(a["accounts"][1]["can_send"], true);
    eprintln!("e2e: all good");
}
