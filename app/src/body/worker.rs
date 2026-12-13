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

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use ewe::iced::futures::Stream;
use tokio::sync::{mpsc as tmpsc, oneshot};

use super::engine::{Job, Live, Piece};
use super::text::{self, Rect, SelectOp};

/// How many laid-out bodies the painter keeps (the open conversation's
/// expanded HTML messages, usually one or two; a body that closes lets its
/// document go at once). Beyond this the one used longest ago is dropped;
/// asking it again lays it out again.
pub const MAX_DOCS: usize = 6;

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
}

impl std::fmt::Debug for Answer {
    // the copied text is the mail's: its length only
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Answer::Selection(r) => write!(f, "Selection({} boxes)", r.len()),
            Answer::Text(t) => write!(f, "Text({:?})", t.as_ref().map(|t| t.chars().count())),
            Answer::Found(m) => write!(f, "Found({})", m.len()),
            Answer::Gone => write!(f, "Gone"),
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
}

impl Cmd {
    fn generation(&self) -> Option<u64> {
        match self {
            Cmd::Paint { generation, .. }
            | Cmd::Tiles { generation, .. }
            | Cmd::Ask { generation, .. } => Some(*generation),
            Cmd::Forget(g) => Some(*g),
            Cmd::Warm(_) | Cmd::Count(_) => None,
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
        while self.0.len() > MAX_DOCS {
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

fn run(rx: mpsc::Receiver<Cmd>) {
    let mut docs = Docs::default();
    let mut queue: VecDeque<Cmd> = VecDeque::new();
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
        handle(cmd, &mut docs);
    }
}

fn handle(cmd: Cmd, docs: &mut Docs) {
    match cmd {
        Cmd::Paint {
            job,
            generation,
            out,
            cancel,
        } => {
            let t0 = Instant::now();
            let (live, laid) = Live::lay_out(&job);
            if cancel.is_set() || out.send(laid).is_err() {
                return;
            }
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
        }
        Cmd::Tiles {
            generation,
            indices,
            out,
        } => {
            let piece = match docs.get(generation) {
                Some(d) => {
                    let t = indices.into_iter().filter_map(|i| d.live.tile(i)).collect();
                    d.live.rest();
                    Piece::Tiles(t)
                }
                None => Piece::Gone,
            };
            let _ = out.send(piece);
        }
        Cmd::Ask {
            generation,
            ask,
            out,
        } => {
            let answer = match docs.get(generation) {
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
            };
            let _ = out.send(answer);
        }
        Cmd::Forget(generation) => docs.forget(generation),
        Cmd::Count(out) => {
            let _ = out.send(docs.0.len());
        }
        Cmd::Warm(job) => {
            // lays out and drops: the thread's font context is filled
            let _ = Live::lay_out(&job);
        }
    }
}

fn queue() -> &'static Mutex<mpsc::Sender<Cmd>> {
    static Q: OnceLock<Mutex<mpsc::Sender<Cmd>>> = OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Cmd>();
        std::thread::Builder::new()
            .name("ewe-mail-paint".into())
            .spawn(move || run(rx))
            .expect("ewe-mail: the painter's thread");
        Mutex::new(tx)
    })
}

fn send(cmd: Cmd) {
    if let Ok(q) = queue().lock() {
        let _ = q.send(cmd);
    }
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

/// How many documents the painter keeps now (never more than [`MAX_DOCS`]).
pub async fn kept() -> usize {
    let (out, rx) = oneshot::channel();
    send(Cmd::Count(out));
    rx.await.unwrap_or_default()
}
