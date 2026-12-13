//! An HTML mail body (decision 2026-12-13): Blitz paints the cleaned
//! document onto Mail's white paper in tiles off the UI thread; the window
//! shows the tiles in the conversation's scroll, finds links by their boxes,
//! and asks the network for pictures only through the app's one gate once
//! the person allows them.
//!
//! - [`prepare`]: the paper document, pictures blanked to their declared
//!   boxes, tracking pixels never fetched;
//! - [`gate`]: the only way out of a document;
//! - [`engine`]: lay out, paint a tile, collect links (the spike's), the
//!   [`engine::Live`] document;
//! - [`text`]: what a live document answers about its words — hit tests,
//!   selection, the selected text, find;
//! - [`worker`]: the painter's thread, an actor keeping a few live documents
//!   (one warm font context);
//! - [`view`]: the paper on screen — the tiles in view, the find's matches
//!   and the selection drawn over them, the pointer's presses and drags;
//! - this module: one body's state in the window.
//!
//! The flow: a body opens → laid out with blanks, its first screen painted
//! (fast) → the rest of its tiles painted as they scroll into view, the ones
//! far from view dropped when the tiles of every body pass [`TILE_BUDGET`]
//! → when pictures are allowed (Show, Always for a sender,
//! `remote_images = always`), fetch the wanted ones through the back end
//! ([`mail_core::api::Api::pictures`]) → lay out and paint again with them.
//! Every answer carries its paint's generation (unique for the app's life):
//! a late piece of an older paint never lands on a newer one.

pub mod engine;
pub mod gate;
pub mod prepare;
pub mod text;
pub mod view;
pub mod worker;

use std::collections::HashMap;

use ewe::iced::Point;
use ewe::iced::widget::image::Handle;
use mail_core::pictures::Pictures;

pub use engine::Why;
use engine::{LinkBox, Piece, Tile};
use text::Rect;
use worker::Cancel;

pub use view::{Event, Marks, view};

/// CSS px per tile (the spike's 1024).
pub const TILE_CSS: f32 = 1024.0;
/// Tiles are painted this far beyond the view, above and below (CSS px), so
/// a scroll finds them ready.
pub const MARGIN_CSS: f32 = 512.0;
/// The painted tiles every body keeps together, at most (bytes of RGBA); the
/// ones in view (and the margin) are never dropped. Six 1024-px tiles of a
/// 640-px paper at 2×.
pub const TILE_BUDGET: usize = 64 << 20;

/// Where a body is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    /// Nothing asked yet (or to be laid out again).
    #[default]
    Idle,
    Painting,
    Ready,
}

/// One tile's place in the document and its pixels once painted.
#[derive(Clone)]
pub struct Slot {
    /// CSS px from the document's top.
    pub top: f32,
    /// CSS px tall.
    pub height: f32,
    /// Painted (`None`: not yet, or dropped to stay within the budget).
    pub image: Option<Handle>,
    /// The painted pixels' size in bytes.
    pub bytes: usize,
    /// Asked of the painter and not answered yet.
    pub asked: bool,
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Slot({} +{}{})",
            self.top,
            self.height,
            if self.image.is_some() { " painted" } else { "" }
        )
    }
}

fn slots(css_height: f32, count: usize) -> Vec<Slot> {
    (0..count)
        .map(|i| {
            let top = i as f32 * TILE_CSS;
            Slot {
                top,
                height: TILE_CSS.min(css_height - top).max(0.0),
                image: None,
                bytes: 0,
                asked: false,
            }
        })
        .collect()
}

/// A new paint's layout, waiting for its first tiles (the old ones stay on
/// screen until then, so a repaint never flashes empty).
struct Fresh {
    css_height: f32,
    links: Vec<LinkBox>,
    slots: Vec<Slot>,
}

/// One message's painted body in the window.
#[derive(Default)]
pub struct Body {
    /// The paint the shown or coming layout is of (unique for the app's
    /// life; 0: none yet).
    pub generation: u64,
    pub stage: Stage,
    /// What the last paint was for.
    pub width: f32,
    pub scale: f32,
    pub show: bool,
    pub css_height: f32,
    /// The shown layout's tiles, top to bottom.
    pub tiles: Vec<Slot>,
    fresh: Option<Fresh>,
    pub links: Vec<LinkBox>,
    /// The link under the pointer: where it goes (shown at the reader's
    /// bottom left) and what it says.
    pub hover: Option<String>,
    pub hover_text: Option<String>,
    /// The web pictures fetched for this body (kept for repaints).
    pub pictures: Option<Pictures>,
    /// Asked of the fetcher and not answered yet.
    pub fetching: bool,
    /// The web pictures the last paint found (`<img>`s and the gate's
    /// asked-for backgrounds; trackers and fonts never): what is fetched once
    /// pictures are allowed.
    pub wanted: Vec<String>,
    /// The gate saw this body ask the web for anything (the bar).
    pub asked: bool,
    /// Not laid out, shown as its text: too big, or the painter failed on
    /// it. Never painted again while the window lives.
    pub failed: Option<Why>,
    pub truncated: bool,
    cancel: Cancel,
    /// Milliseconds the last paint took to its layout and to its first screen.
    pub first_ms: f64,
    pub total_ms: f64,
    /// The document's part in view, CSS px (top, bottom), as the view last
    /// said; `bottom <= top`: out of view. `None`: not drawn yet.
    pub visible: Option<(f32, f32)>,
    /// The selection's boxes (the painter's answer to the last step).
    pub selection: Vec<Rect>,
    /// The last selection step asked (only its answer lands).
    pub sel_seq: u64,
    /// The find's matches in this body: (the find's sequence, each match's
    /// boxes in document order).
    pub found: Option<(u64, Vec<Vec<Rect>>)>,
}

impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Body")
            .field("generation", &self.generation)
            .field("stage", &self.stage)
            .field("width", &self.width)
            .field("tiles", &self.tiles.len())
            .field("painted", &self.painted().count())
            .field("links", &self.links.len())
            .field("selection", &self.selection.len())
            .field("found", &self.found.as_ref().map(|f| f.1.len()))
            .field("pictures", &self.pictures)
            .finish_non_exhaustive()
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        if self.generation > 0 {
            worker::forget(self.generation);
        }
    }
}

/// What a paint asks.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub width: f32,
    pub scale: f32,
    pub show: bool,
}

/// What a piece did to a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Took {
    /// Of an older paint: dropped.
    Stale,
    /// The new layout is known (its tiles are next).
    Laid,
    /// The new layout's first tiles are in: it is the one on screen now
    /// (the selection and the find's boxes of the old one are gone).
    Shown,
    Tiles,
    /// The paint is done (pictures may be fetched now).
    Done,
    /// The painter no longer keeps this paint: lay it out again.
    Gone,
    /// Shown as its text from now on ([`Body::failed`]).
    Failed,
}

impl Body {
    /// Is a paint needed for `want` (nothing yet, another width, scale or
    /// pictures)?
    pub fn needs(&self, want: &Want) -> bool {
        if self.failed.is_some() {
            return false;
        }
        self.stage == Stage::Idle
            || (self.width - want.width).abs() > 0.5
            || (self.scale - want.scale).abs() > f32::EPSILON
            || self.show != want.show
    }

    /// Start a paint: the job for the painter, and the generation its pieces
    /// must carry. The old paint's document is let go.
    pub fn start(
        &mut self,
        html: &str,
        want: &Want,
        paper: &prepare::Paper,
    ) -> (engine::Job, Cancel, u64) {
        self.cancel.set();
        self.cancel = Cancel::default();
        if self.generation > 0 {
            worker::forget(self.generation);
        }
        self.generation = worker::next_generation();
        self.stage = Stage::Painting;
        self.width = want.width;
        self.scale = want.scale;
        self.show = want.show;
        self.fresh = None;
        let job = engine::Job {
            body: html.to_string(),
            paper: paper.clone(),
            show: want.show && self.pictures.is_some(),
            css_width: want.width,
            scale: want.scale,
            pictures: if want.show {
                self.pictures.clone().unwrap_or_default()
            } else {
                Pictures::default()
            },
            tile_css: TILE_CSS,
            first: self.first_tiles(),
        };
        (job, self.cancel.clone(), self.generation)
    }

    /// The part of the document to keep painted: the view and its margin
    /// (before the view said anything: the first screen).
    fn keep(&self) -> Option<(f32, f32)> {
        match self.visible {
            None => Some((0.0, TILE_CSS)),
            Some((t, b)) if b > t => Some((t - MARGIN_CSS, b + MARGIN_CSS)),
            Some(_) => None,
        }
    }

    /// The tiles a new paint paints at once: those of the part in view (the
    /// new layout's are near the old's), the first screen when nothing was
    /// shown yet.
    fn first_tiles(&self) -> Vec<usize> {
        let Some((t, b)) = self.keep() else {
            return vec![0];
        };
        let a = (t.max(0.0) / TILE_CSS).floor() as usize;
        // the tiles the range reaches into (a range ending on a tile's top
        // does not reach that tile)
        let z = ((b.max(0.0) / TILE_CSS).ceil() as usize).saturating_sub(1);
        (a..=z.max(a)).collect()
    }

    /// The shown layout's tiles near the view that are neither painted nor
    /// asked for — marked as asked.
    pub fn wanted_tiles(&mut self) -> Vec<usize> {
        if self.fresh.is_some() || self.stage == Stage::Idle {
            return Vec::new();
        }
        let Some((t, b)) = self.keep() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, s) in self.tiles.iter_mut().enumerate() {
            if s.image.is_none() && !s.asked && s.top < b && s.top + s.height > t {
                s.asked = true;
                out.push(i);
            }
        }
        out
    }

    /// Tiles painted now.
    pub fn painted(&self) -> impl Iterator<Item = &Slot> {
        self.tiles.iter().filter(|s| s.image.is_some())
    }

    /// The painted tiles' bytes.
    pub fn bytes(&self) -> usize {
        self.painted().map(|s| s.bytes).sum()
    }

    /// Stop whatever is painting (the message closed or folded).
    pub fn stop(&mut self) {
        self.cancel.set();
        if self.stage == Stage::Painting {
            self.stage = if self.tiles.is_empty() {
                Stage::Idle
            } else {
                Stage::Ready
            };
        }
        for s in &mut self.tiles {
            s.asked = false;
        }
    }

    fn store(slots: &mut [Slot], tiles: Vec<Tile>) {
        for t in tiles {
            if let Some(s) = slots.get_mut(t.index) {
                s.bytes = t.rgba.len();
                s.image = Some(Handle::from_rgba(t.width, t.height, t.rgba));
                s.asked = false;
            }
        }
    }

    /// A piece of the paint `generation`.
    pub fn take(&mut self, generation: u64, piece: Piece) -> Took {
        if generation != self.generation {
            return Took::Stale;
        }
        match piece {
            Piece::Laid {
                css_height,
                tiles,
                links,
                ms,
            } => {
                self.first_ms = ms;
                self.fresh = Some(Fresh {
                    css_height,
                    links,
                    slots: slots(css_height, tiles),
                });
                Took::Laid
            }
            Piece::Tiles(tiles) => match self.fresh.take() {
                Some(fresh) => {
                    // the first screen is in: show the new paint from here on
                    self.tiles = fresh.slots;
                    self.css_height = fresh.css_height;
                    self.links = fresh.links;
                    self.hover = None;
                    self.hover_text = None;
                    self.selection.clear();
                    self.found = None;
                    Self::store(&mut self.tiles, tiles);
                    Took::Shown
                }
                None => {
                    Self::store(&mut self.tiles, tiles);
                    Took::Tiles
                }
            },
            Piece::Done {
                fetch,
                log,
                ms,
                truncated,
                asked,
            } => {
                let _ = log;
                self.stage = Stage::Ready;
                self.total_ms = ms;
                self.truncated = truncated;
                self.wanted = fetch;
                self.asked = asked;
                Took::Done
            }
            Piece::Failed(why) => self.fail(why),
            Piece::Gone => {
                self.stage = Stage::Idle;
                self.fresh = None;
                for s in &mut self.tiles {
                    s.asked = false;
                }
                Took::Gone
            }
        }
    }

    /// Show this body as its text from now on: its tiles, selection and
    /// matches go.
    pub fn fail(&mut self, why: Why) -> Took {
        self.cancel.set();
        self.failed = Some(why);
        self.stage = Stage::Ready;
        self.fresh = None;
        self.tiles.clear();
        self.links.clear();
        self.hover = None;
        self.hover_text = None;
        self.selection.clear();
        self.found = None;
        Took::Failed
    }

    /// The pointer moved over the paper (CSS px from its top left).
    pub fn moved(&mut self, p: Point) -> bool {
        let l = engine::link_box_at(&self.links, p.x, p.y);
        let h = l.map(|l| l.href.clone());
        self.hover_text = l.map(|l| l.text.clone());
        let changed = h != self.hover;
        self.hover = h;
        changed
    }
}

/// Does a link's text name another web host than the one it goes to (`<a
/// href="https://evil.example">paypal.com</a>`)? `Some((said, goes))` — the
/// host its text names and the one it opens — when the text is itself an
/// address (one word with a host in it) and the href's host is neither that
/// host nor under it (`www.` aside). A link of words ("Read the issue")
/// says nothing to compare.
pub fn deceptive(text: &str, href: &str) -> Option<(String, String)> {
    let goes = url::Url::parse(href.trim()).ok()?;
    if !matches!(goes.scheme(), "http" | "https") {
        return None;
    }
    let host = |u: &url::Url| {
        u.host_str()
            .map(|h| h.trim_start_matches("www.").to_ascii_lowercase())
    };
    let real = host(&goes)?;
    let t = text
        .trim()
        .trim_end_matches(['.', ',', ';', ':', ')', '!', '?']);
    if t.is_empty() || t.contains(char::is_whitespace) || t.contains('@') && !t.contains('/') {
        return None;
    }
    let said = if t.contains("://") {
        url::Url::parse(t).ok()
    } else {
        url::Url::parse(&format!("http://{t}")).ok()
    };
    let said = said.as_ref().and_then(host)?;
    // a host: a dot and a top level of letters ("Click", "v1.2" are not)
    let tld = said.rsplit('.').next().unwrap_or("");
    if !said.contains('.')
        || tld.len() < 2
        || !tld.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
    {
        return None;
    }
    let same = real == said || real.ends_with(&format!(".{said}"));
    (!same).then_some((said, real))
}

/// Keep the painted tiles of all `bodies` within `budget` bytes: the tiles
/// farthest from their body's view go first; those in view and in the
/// margin stay whatever they weigh.
pub fn evict(bodies: &mut HashMap<String, Body>, budget: usize) {
    let mut total: usize = bodies.values().map(Body::bytes).sum();
    if total <= budget {
        return;
    }
    // (distance from the view, body, tile)
    let mut far: Vec<(f32, String, usize)> = Vec::new();
    for (id, b) in bodies.iter() {
        let keep = b.keep();
        for (i, s) in b.tiles.iter().enumerate() {
            if s.image.is_none() {
                continue;
            }
            let d = match keep {
                Some((t, bt)) if s.top < bt && s.top + s.height > t => continue,
                Some((t, bt)) => (t - (s.top + s.height)).max(s.top - bt),
                None => f32::MAX,
            };
            far.push((d, id.clone(), i));
        }
    }
    far.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, id, i) in far {
        if total <= budget {
            break;
        }
        if let Some(s) = bodies.get_mut(&id).and_then(|b| b.tiles.get_mut(i)) {
            total = total.saturating_sub(s.bytes);
            s.image = None;
            s.bytes = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_whose_text_is_another_address_is_found_out() {
        let d = |t: &str, h: &str| deceptive(t, h);
        assert_eq!(
            d("paypal.com", "https://evil.example/login"),
            Some(("paypal.com".into(), "evil.example".into()))
        );
        assert_eq!(
            d(
                "https://www.paypal.com/signin",
                "https://paypal.com.evil.example/x"
            ),
            Some(("paypal.com".into(), "paypal.com.evil.example".into()))
        );
        // a look-alike letter: the text's host is punycode, not the href's
        assert!(d("p\u{0430}ypal.com", "https://paypal.com/").is_some());
        // the same host, a subdomain of it, www., or words: nothing to ask
        assert_eq!(
            d("woolweekly.example", "https://www.woolweekly.example/42"),
            None
        );
        assert_eq!(d("shop.example", "https://links.shop.example/c?u=1"), None);
        assert_eq!(d("Read the issue", "https://evil.example/"), None);
        assert_eq!(d("Unsubscribe", "https://evil.example/"), None);
        assert_eq!(d("v1.2", "https://evil.example/"), None);
        assert_eq!(d("ana@lomidze.studio", "mailto:ana@lomidze.studio"), None);
        assert_eq!(d("paypal.com", "mailto:x@evil.example"), None);
    }

    fn tile(index: usize, bytes: usize) -> Tile {
        Tile {
            index,
            top: index as f32 * TILE_CSS,
            css_height: TILE_CSS,
            width: 1,
            height: (bytes / 4) as u32,
            rgba: vec![0; bytes],
        }
    }

    fn laid(b: &mut Body, height: f32) {
        b.generation = 7;
        b.stage = Stage::Painting;
        let n = (height / TILE_CSS).ceil() as usize;
        assert_eq!(
            b.take(
                7,
                Piece::Laid {
                    css_height: height,
                    tiles: n,
                    links: vec![],
                    ms: 0.0
                }
            ),
            Took::Laid
        );
        assert_eq!(b.take(7, Piece::Tiles(vec![tile(0, 400)])), Took::Shown);
    }

    #[test]
    fn only_the_tiles_near_the_view_are_asked_for() {
        let mut b = Body::default();
        laid(&mut b, 10.0 * TILE_CSS);
        b.stage = Stage::Ready;
        // nothing said yet: the first screen (tile 0 is painted)
        assert!(b.wanted_tiles().is_empty());
        // the view at tile 4.5: tiles 3/4 (margin above), 4, 5 (margin below)
        b.visible = Some((4.5 * TILE_CSS, 4.5 * TILE_CSS + 700.0));
        assert_eq!(b.wanted_tiles(), vec![4, 5]);
        assert!(b.wanted_tiles().is_empty(), "asked once");
        // out of view: nothing
        b.visible = Some((0.0, 0.0));
        assert!(b.wanted_tiles().is_empty());
        // a stale piece never lands
        assert_eq!(b.take(6, Piece::Tiles(vec![tile(4, 400)])), Took::Stale);
        assert!(b.tiles[4].image.is_none());
        b.generation = 0; // no painter to tell in a unit test
    }

    #[test]
    fn the_budget_drops_the_farthest_tiles_first_never_those_in_view() {
        let mut bodies = HashMap::new();
        let mut b = Body::default();
        laid(&mut b, 10.0 * TILE_CSS);
        b.stage = Stage::Ready;
        assert_eq!(
            b.take(7, Piece::Tiles((1..10).map(|i| tile(i, 400)).collect())),
            Took::Tiles
        );
        b.visible = Some((5.0 * TILE_CSS + 10.0, 5.0 * TILE_CSS + 700.0));
        bodies.insert("1".to_string(), b);
        evict(&mut bodies, 1600);
        let b = bodies.get_mut("1").unwrap();
        let kept: Vec<usize> = (0..10).filter(|i| b.tiles[*i].image.is_some()).collect();
        // tile 5 in view, 4 and 5/6 in the margin; 0 and 9 were farthest
        assert!(kept.contains(&5) && kept.contains(&4), "{kept:?}");
        assert!(!kept.contains(&0) && !kept.contains(&9), "{kept:?}");
        assert!(b.bytes() <= 1600 || kept.len() == 3, "{kept:?}");
        b.generation = 0;
    }
}
