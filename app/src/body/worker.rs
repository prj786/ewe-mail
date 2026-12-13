//! The painter's thread. Bodies are painted here, one after the other, off
//! the UI thread; the thread keeps one Blitz font context for its whole life
//! (warmed at start-up), so only the first body pays for the system-font scan.
//! A paint answers as a stream of [`Piece`]s; dropping interest (the
//! [`Cancel`]) stops it between tiles.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};

use ewe::iced::futures::Stream;
use tokio::sync::mpsc as tmpsc;

use super::engine::{self, Job, Piece};

struct Work {
    job: Job,
    out: tmpsc::UnboundedSender<Piece>,
    cancel: Cancel,
}

/// Stop a paint that is no longer wanted (cheap to clone; set it once).
#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl std::fmt::Debug for Cancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cancel({})", self.is_set())
    }
}

impl Cancel {
    pub fn set(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

fn queue() -> &'static Mutex<mpsc::Sender<Work>> {
    static Q: OnceLock<Mutex<mpsc::Sender<Work>>> = OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Work>();
        std::thread::Builder::new()
            .name("ewe-mail-paint".into())
            .spawn(move || {
                while let Ok(w) = rx.recv() {
                    if w.cancel.is_set() {
                        continue;
                    }
                    engine::paint(&w.job, |p| !w.cancel.is_set() && w.out.send(p).is_ok());
                }
            })
            .expect("ewe-mail: the painter's thread");
        Mutex::new(tx)
    })
}

/// Paint `job` on the painter's thread; the pieces arrive on the stream.
pub fn paint(job: Job, cancel: Cancel) -> impl Stream<Item = Piece> + Send + 'static {
    let (out, rx) = tmpsc::unbounded_channel();
    if let Ok(q) = queue().lock() {
        let _ = q.send(Work { job, out, cancel });
    }
    ewe::iced::futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|p| (p, rx)) })
}

/// Warm the painter's font context off the UI thread (start-up, after the
/// first frame): the first mail opened then paints in ~20 ms, not ~50.
pub fn warm() {
    let job = Job {
        html: "<!doctype html><html><body style=\"font-family:system-ui,sans-serif\"><p>ewe <b>Mail</b> <i>warm</i></p></body></html>".into(),
        css_width: 64.0,
        scale: 1.0,
        pictures: Default::default(),
        fonts: Default::default(),
        tile_css: 16.0,
        first_css: 16.0,
    };
    let (out, _rx) = tmpsc::unbounded_channel();
    if let Ok(q) = queue().lock() {
        let _ = q.send(Work {
            job,
            out,
            cancel: Cancel::default(),
        });
    }
}
