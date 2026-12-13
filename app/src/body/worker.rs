//! The painter's thread: an actor that owns the live HTML bodies. Bodies are
//! laid out here, one job after the other, off the UI thread; each stays
//! alive as a [`Live`] document (a few at most: the oldest one is dropped)
//! so the window can ask it for more tiles as they scroll into view, and for
//! hit tests, selection, copy and find. The thread keeps one Blitz font
//! context for its whole life (warmed at start-up), so only the first body
//! pays for the system-font scan.
//!
//! Every document is known by its paint's generation (unique for the app's
//! life: [`next_generation`]), so an answer for an older paint — of this
//! message or of another message with the same id — can never land on a
//! newer one. Questions queue in order; a drag or a find that a newer one of
//! the same document already replaces is skipped (its asker hears nothing).
//!
//! **Nothing a body does can take the window down.** The thread has a
//! [`STACK`] of its own (Blitz's layout recurses per nesting level; prepare
//! also flattens what nests deeper than `MAX_DEPTH`), every command runs
//! under `catch_unwind` (the release profile unwinds: `Cargo.toml`), and a
//! command that panicked answers `Failed` — that body is shown as its text,
//! never laid out again — after which the thread hands its queue to a fresh
//! painter (a fresh font context) and ends. A painter that is gone for any
//! other reason is started again by the next command.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ewe::iced::futures::Stream;
use tokio::sync::{mpsc as tmpsc, oneshot};

use super::engine::{Job, Live, Piece, Why};
use super::text::{self, Rect, SelectOp};

/// How many laid-out bodies the painter keeps (the open conversation's
/// expanded HTML messages, usually one or two; a body that closes lets its
/// document go at once). Beyond this the one used longest ago is dropped;
/// asking it again lays it out again.
pub const MAX_DOCS: usize = 6;

/// What the kept documents may weigh together ([`Live::weight`]); the
/// newest is kept whatever it weighs.
pub const DOCS_BUDGET: usize = 384 << 20;

/// The painter thread's stack: Blitz lays out (and Stylo styles) by
/// recursion, one frame chain per nesting level. Virtual memory: only the
/// pages a deep body touches are ever made.
pub const STACK: usize = 256 << 20;

/// A generation no paint had before (for the app's life).
pub fn next_generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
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

/// What the window asks a live body.
#[derive(Clone, PartialEq)]
pub enum Ask {
    Select(SelectOp),
    /// Select from the start of the n-th match of one text to the end of
    /// the m-th match of another (the find's current match on close).
    SelectText((String, usize), (String, usize)),
    /// The selected text (Ctrl+C).
    Copy,
    /// Every match of this text.
    Find(String),
}

impl std::fmt::Debug for Ask {
    // a find's text is the person's: its length only
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ask::Select(op) => write!(f, "Select({op:?})"),
            Ask::SelectText(a, b) => write!(
                f,
                "SelectText({}#{}, {}#{})",
                a.0.chars().count(),
                a.1,
                b.0.chars().count(),
                b.1
            ),
            Ask::Copy => write!(f, "Copy"),
            Ask::Find(q) => write!(f, "Find({})", q.chars().count()),
        }
    }
}

/// A live body's answer.
#[derive(Clone, PartialEq)]
pub enum Answer {
    /// The selection's boxes after a [`Ask::Select`].
    Selection(Vec<Rect>),
    /// The selected text (none selected: `None`).
    Text(Option<String>),
    /// Each match's boxes, in document order.
    Found(Vec<Vec<Rect>>),
    /// The painter no longer keeps this paint's document.
    Gone,
    /// The painter failed on this document (show the text).
    Failed,
}

impl std::fmt::Debug for Answer {
    // the copied text is the mail's: its length only
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Answer::Selection(r) => write!(f, "Selection({} boxes)", r.len()),
            Answer::Text(t) => write!(f, "Text({:?})", t.as_ref().map(|t| t.chars().count())),
            Answer::Found(m) => write!(f, "Found({})", m.len()),
            Answer::Gone => write!(f, "Gone"),
            Answer::Failed => write!(f, "Failed"),
        }
    }
}

enum Cmd {
    Paint {
        job: Job,
        generation: u64,
        out: tmpsc::UnboundedSender<Piece>,
        cancel: Cancel,
    },
    Tiles {
        generation: u64,
        indices: Vec<usize>,
        out: oneshot::Sender<Piece>,
    },
    Ask {
        generation: u64,
        ask: Ask,
        out: oneshot::Sender<Answer>,
    },
    Forget(u64),
    Warm(Job),
    Count(oneshot::Sender<usize>),
    /// Panic inside the painter (the tests: a painter survives).
    Panic(oneshot::Sender<()>),
}

impl Cmd {
    fn generation(&self) -> Option<u64> {
        match self {
            Cmd::Paint { generation, .. }
            | Cmd::Tiles { generation, .. }
            | Cmd::Ask { generation, .. } => Some(*generation),
            Cmd::Forget(g) => Some(*g),
            _ => None,
        }
    }
}

/// One live body and what the painter keeps beside it.
struct Doc {
    generation: u64,
    live: Live,
    anchor: text::Anchor,
}

/// The painter's documents, the one used last at the end.
#[derive(Default)]
struct Docs(VecDeque<Doc>);

impl Docs {
    fn get(&mut self, generation: u64) -> Option<&mut Doc> {
        let i = self.0.iter().position(|d| d.generation == generation)?;
        let d = self.0.remove(i)?;
        self.0.push_back(d);
        self.0.back_mut()
    }

    fn put(&mut self, doc: Doc) {
        self.0.retain(|d| d.generation != doc.generation);
        self.0.push_back(doc);
        // by count and by weight: the one used longest ago goes first, the
        // newest stays
        while self.0.len() > MAX_DOCS
            || (self.0.len() > 1
                && self.0.iter().map(|d| d.live.weight()).sum::<usize>() > DOCS_BUDGET)
        {
            self.0.pop_front();
        }
    }

    fn forget(&mut self, generation: u64) {
        self.0.retain(|d| d.generation != generation);
    }
}

/// Is `cmd` replaced by a later one in `rest` (a newer drag or find of the
/// same document, or the document forgotten)?
fn superseded(cmd: &Cmd, rest: &VecDeque<Cmd>) -> bool {
    let Some(g) = cmd.generation() else {
        return false;
    };
    let later = rest.iter().filter(|c| c.generation() == Some(g));
    match cmd {
        Cmd::Paint { cancel, .. } => cancel.is_set(),
        Cmd::Tiles { .. } => rest.iter().any(|c| matches!(c, Cmd::Forget(x) if *x == g)),
        Cmd::Ask {
            ask: Ask::Select(SelectOp::Drag(..)),
            ..
        } => {
            let mut later = later;
            later.any(|c| {
                matches!(
                    c,
                    Cmd::Ask {
                        ask: Ask::Select(_),
                        ..
                    } | Cmd::Forget(_)
                )
            })
        }
        Cmd::Ask {
            ask: Ask::Find(_), ..
        } => {
            let mut later = later;
            later.any(|c| {
                matches!(
                    c,
                    Cmd::Ask {
                        ask: Ask::Find(_),
                        ..
                    } | Cmd::Forget(_)
                )
            })
        }
        _ => false,
    }
}

/// Run `f`, catching a panic (the painter's documents are let go after
/// one: [`run`]).
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, ()> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|_| ())
}

fn run(rx: mpsc::Receiver<Cmd>, mut queue: VecDeque<Cmd>) {
    let mut docs = Docs::default();
    loop {
        if queue.is_empty() {
            match rx.recv() {
                Ok(c) => queue.push_back(c),
                Err(_) => return,
            }
        }
        while let Ok(c) = rx.try_recv() {
            queue.push_back(c);
        }
        let Some(cmd) = queue.pop_front() else {
            continue;
        };
        if superseded(&cmd, &queue) {
            continue;
        }
        if handle(cmd, &mut docs).is_err() {
            // a document panicked: what this thread holds may be half made
            // (its documents, its font context). Let it all go and hand the
            // rest of the queue to a fresh painter.
            let _ = guarded(move || drop(docs));
            start(rx, queue);
            return;
        }
    }
}

/// One command; `Err` when it panicked (its asker was told `Failed`).
fn handle(cmd: Cmd, docs: &mut Docs) -> Result<(), ()> {
    match cmd {
        Cmd::Paint {
            job,
            generation,
            out,
            cancel,
        } => {
            let t0 = Instant::now();
            let painted = guarded(|| {
                let (live, laid) = Live::lay_out(&job);
                if cancel.is_set() || out.send(laid).is_err() {
                    return;
                }
                let Some(live) = live else { return };
                docs.put(Doc {
                    generation,
                    live,
                    anchor: None,
                });
                let Some(d) = docs.get(generation) else {
                    return;
                };
                let mut first = job.first.clone();
                first.sort_unstable();
                first.dedup();
                let tiles: Vec<_> = first.into_iter().filter_map(|i| d.live.tile(i)).collect();
                d.live.rest();
                if cancel.is_set() || out.send(Piece::Tiles(tiles)).is_err() {
                    return;
                }
                let _ = out.send(d.live.done(t0.elapsed().as_secs_f64() * 1000.0));
            });
            if painted.is_err() {
                let _ = out.send(Piece::Failed(Why::Broke));
            }
            painted
        }
        Cmd::Tiles {
            generation,
            indices,
            out,
        } => {
            let piece = guarded(|| match docs.get(generation) {
                Some(d) => {
                    let t = indices.into_iter().filter_map(|i| d.live.tile(i)).collect();
                    d.live.rest();
                    Piece::Tiles(t)
                }
                None => Piece::Gone,
            });
            let _ = out.send(piece.clone().unwrap_or(Piece::Failed(Why::Broke)));
            piece.map(|_| ())
        }
        Cmd::Ask {
            generation,
            ask,
            out,
        } => {
            let answer = guarded(|| match docs.get(generation) {
                None => Answer::Gone,
                Some(d) => {
                    let Doc { live, anchor, .. } = d;
                    let doc = live.base();
                    match ask {
                        Ask::Select(op) => Answer::Selection(text::select(doc, anchor, op)),
                        Ask::SelectText(a, b) => Answer::Selection(text::select_text(
                            doc,
                            anchor,
                            (&a.0, a.1),
                            (&b.0, b.1),
                        )),
                        Ask::Copy => Answer::Text(text::selected_text(doc)),
                        Ask::Find(q) => Answer::Found(text::find(doc, &q)),
                    }
                }
            });
            let _ = out.send(answer.clone().unwrap_or(Answer::Failed));
            answer.map(|_| ())
        }
        Cmd::Forget(generation) => guarded(|| docs.forget(generation)),
        Cmd::Count(out) => {
            let _ = out.send(docs.0.len());
            Ok(())
        }
        Cmd::Warm(job) => {
            // lays out and drops: the thread's font context is filled
            guarded(|| drop(Live::lay_out(&job)))
        }
        Cmd::Panic(out) => {
            let r = guarded(|| panic!("a painter test"));
            let _ = out.send(());
            r
        }
    }
}

/// The painter's queue (`None` until the first command; a sender whose
/// thread is gone is replaced by the next [`send`]).
static QUEUE: Mutex<Option<mpsc::Sender<Cmd>>> = Mutex::new(None);

/// A painter thread over `rx`, `queue` first.
fn start(rx: mpsc::Receiver<Cmd>, queue: VecDeque<Cmd>) {
    let spawned = std::thread::Builder::new()
        .name("ewe-mail-paint".into())
        .stack_size(STACK)
        .spawn(move || run(rx, queue));
    if spawned.is_err() {
        // no thread to be had: every asker's channel closes, and each body
        // stays as it is (the next command tries again)
        if let Ok(mut q) = QUEUE.lock() {
            *q = None;
        }
    }
}

fn send(cmd: Cmd) {
    let Ok(mut q) = QUEUE.lock() else { return };
    let cmd = match q.as_ref() {
        Some(tx) => match tx.send(cmd) {
            Ok(()) => return,
            // the painter is gone: another one starts with this command
            Err(mpsc::SendError(cmd)) => cmd,
        },
        None => cmd,
    };
    let (tx, rx) = mpsc::channel::<Cmd>();
    let _ = tx.send(cmd);
    *q = Some(tx);
    drop(q);
    start(rx, VecDeque::new());
}

/// Lay out `job` as paint `generation` and keep it; the pieces arrive on the
/// stream: the layout, the tiles of `job.first`, then what the gate did.
pub fn paint(
    job: Job,
    generation: u64,
    cancel: Cancel,
) -> impl Stream<Item = Piece> + Send + 'static {
    let (out, rx) = tmpsc::unbounded_channel();
    send(Cmd::Paint {
        job,
        generation,
        out,
        cancel,
    });
    ewe::iced::futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|p| (p, rx)) })
}

/// Paint these tiles of paint `generation` ([`Piece::Tiles`], or
/// [`Piece::Gone`]); `None` if the painter skipped the question.
pub async fn tiles(generation: u64, indices: Vec<usize>) -> Option<Piece> {
    let (out, rx) = oneshot::channel();
    send(Cmd::Tiles {
        generation,
        indices,
        out,
    });
    rx.await.ok()
}

/// Ask paint `generation`'s document; `None` if a newer question of the
/// same kind replaced this one before it was answered.
pub async fn ask(generation: u64, ask: Ask) -> Option<Answer> {
    let (out, rx) = oneshot::channel();
    send(Cmd::Ask {
        generation,
        ask,
        out,
    });
    rx.await.ok()
}

/// Drop paint `generation`'s document (its message closed or repainted).
pub fn forget(generation: u64) {
    send(Cmd::Forget(generation));
}

/// Warm the painter's font context off the UI thread (start-up, after the
/// first frame): the first mail opened then paints in ~20 ms, not ~50.
pub fn warm() {
    send(Cmd::Warm(Job {
        body: "<p>ewe <b>Mail</b> <i>warm</i></p>".into(),
        paper: super::prepare::Paper::from_tokens(),
        show: false,
        css_width: 64.0,
        scale: 1.0,
        pictures: Default::default(),
        tile_css: 16.0,
        first: vec![],
    }));
}

/// Make the painter panic (the tests: it must survive and keep answering).
#[doc(hidden)]
pub async fn panic_once() {
    let (out, rx) = oneshot::channel();
    send(Cmd::Panic(out));
    let _ = rx.await;
}

/// How many documents the painter keeps now (never more than [`MAX_DOCS`]).
pub async fn kept() -> usize {
    let (out, rx) = oneshot::channel();
    send(Cmd::Count(out));
    rx.await.unwrap_or_default()
}
