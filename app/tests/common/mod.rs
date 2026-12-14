//! What the app's tests share: the window over the demo's mail with every
//! call written down (`Demo::calls`, the recording fake back end), and the
//! window's task loop without a window ([`Runner`]: iced's task streams on a
//! tokio runtime, the messages fed back to `update` as they come). Nothing
//! reaches the network, the keyring, ewe.conf or the desktop: the demo
//! answers everything and opens nothing.

#![allow(dead_code)]

use std::time::Duration;

use ewe::app::{App, Core};
use ewe::iced::futures::StreamExt;
use ewe::iced::futures::stream::{BoxStream, SelectAll};
use ewe::iced::{Size, Task};
use ewe_mail::demo::{Demo, Params};
use ewe_mail::launch::Launch;
use ewe_mail::{MailApp, Message};
use iced_runtime::Action;

pub const SOON: Duration = Duration::from_secs(10);

pub fn core() -> Core {
    ewe::test::core_sized::<MailApp>(Size::new(1180.0, 760.0))
}

/// The window's task loop, without the window.
pub struct Runner {
    rt: tokio::runtime::Runtime,
    streams: SelectAll<BoxStream<'static, Action<Message>>>,
    pub log: Vec<Message>,
}

impl Default for Runner {
    fn default() -> Self {
        Runner::new()
    }
}

impl Runner {
    pub fn new() -> Runner {
        Runner {
            rt: tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("a runtime"),
            streams: SelectAll::new(),
            log: Vec::new(),
        }
    }

    pub fn push(&mut self, t: Task<Message>) {
        if let Some(s) = iced_runtime::task::into_stream(t) {
            self.streams.push(s);
        }
    }

    /// `m` through `update`, its tasks queued.
    pub fn send(&mut self, a: &mut MailApp, core: &Core, m: Message) {
        let t = a.update(core, m);
        self.push(t);
    }

    /// Run until `until(a)` holds (true) or `limit` passes (false).
    pub fn run(
        &mut self,
        a: &mut MailApp,
        core: &Core,
        limit: Duration,
        until: impl Fn(&MailApp) -> bool,
    ) -> bool {
        let Runner { rt, streams, log } = self;
        rt.block_on(async {
            let deadline = tokio::time::Instant::now() + limit;
            loop {
                if until(a) {
                    return true;
                }
                match tokio::time::timeout_at(deadline, streams.next()).await {
                    Ok(Some(Action::Output(m))) => {
                        log.push(m.clone());
                        let t = a.update(core, m);
                        if let Some(s) = iced_runtime::task::into_stream(t) {
                            streams.push(s);
                        }
                    }
                    Ok(Some(_)) => {}
                    Ok(None) | Err(_) => return until(a),
                }
            }
        })
    }

    /// Run everything queued to its end (or `limit`).
    pub fn settle(&mut self, a: &mut MailApp, core: &Core, limit: Duration) {
        self.run(a, core, limit, |_| false);
    }
}

/// The window on the demo (`params`), started: the accounts, the settings,
/// the folders and the first page of the list read.
pub fn started(params: Params, run: &mut Runner, core: &Core) -> (MailApp, Demo) {
    started_with(params, Launch::default(), run, core)
}

pub fn started_with(
    params: Params,
    launch: Launch,
    run: &mut Runner,
    core: &Core,
) -> (MailApp, Demo) {
    let demo = Demo::new(params);
    let mut a = MailApp::new(launch, Some(demo.clone()), Size::new(1180.0, 760.0));
    let t = a.boot();
    run.push(t);
    run.run(&mut a, core, SOON, |a| {
        a.list_ready && !a.list_busy && a.accounts.iter().all(|x| a.folders.contains_key(&x.id))
    });
    (a, demo)
}

/// The key of a row of Gmail's inbox.
pub fn gmail(thread: &str) -> String {
    format!("{}|INBOX|{thread}", ewe_mail::demo::G)
}
