//! An HTML mail body (decision 2026-12-13): Blitz paints the cleaned
//! document onto Mail's white paper in tiles off the UI thread; the window
//! shows the tiles as images in the conversation's scroll, finds links by
//! their boxes, and asks the network for pictures only through the app's one
//! gate once the person allows them.
//!
//! - [`prepare`]: the paper document, pictures blanked to their declared
//!   boxes, tracking pixels never fetched;
//! - [`gate`]: the only way out of a document;
//! - [`engine`]: parse, lay out, paint tiles, collect links (the spike's);
//! - [`worker`]: the painter's thread (one warm font context);
//! - this module: one body's state in the window, its messages and its view.
//!
//! The flow: a body opens → paint with blanks (fast) → when pictures are
//! allowed (Show, Always for a sender, `remote_images = always`), fetch the
//! wanted ones through the back end ([`mail_core::api::Api::pictures`]) →
//! paint again with them. Every answer carries the body's generation: a
//! late piece of an older paint never lands on a newer one.

pub mod engine;
pub mod gate;
pub mod prepare;
pub mod worker;

use ewe::iced::widget::image::Handle;
use ewe::iced::widget::{column, container, image, mouse_area};
use ewe::iced::{Length, Point, mouse};
use ewe::prelude::*;
use mail_core::pictures::Pictures;

use engine::{LinkBox, Piece, Tile};
use worker::Cancel;

/// CSS px per tile (the spike's 1024).
pub const TILE_CSS: f32 = 1024.0;

/// Where a body is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    /// Nothing asked yet.
    #[default]
    Idle,
    Painting,
    Ready,
}

/// One message's painted body in the window.
#[derive(Default)]
pub struct Body {
    /// Bumped by every paint: pieces of an older one are dropped.
    pub generation: u64,
    pub stage: Stage,
    /// What the last paint was for.
    pub width: f32,
    pub scale: f32,
    pub show: bool,
    pub css_height: f32,
    pub tiles: Vec<(Handle, f32)>,
    /// Tiles of the paint in progress (they replace `tiles` once its first
    /// screen is in, so a repaint never flashes empty).
    fresh: Vec<(Handle, f32)>,
    fresh_height: f32,
    fresh_links: Vec<LinkBox>,
    pub links: Vec<LinkBox>,
    pub hover: Option<String>,
    /// The web pictures fetched for this body (kept for repaints).
    pub pictures: Option<Pictures>,
    /// Asked of the fetcher and not answered yet.
    pub fetching: bool,
    /// What the last finished paint's gate saw wanted (pictures to fetch).
    pub wanted: Vec<String>,
    pub truncated: bool,
    cancel: Cancel,
    /// Milliseconds the last paint took to its first screen and to the end.
    pub first_ms: f64,
    pub total_ms: f64,
}

impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Body")
            .field("generation", &self.generation)
            .field("stage", &self.stage)
            .field("width", &self.width)
            .field("tiles", &self.tiles.len())
            .field("links", &self.links.len())
            .field("pictures", &self.pictures)
            .finish_non_exhaustive()
    }
}

/// What one paint asks.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub width: f32,
    pub scale: f32,
    pub show: bool,
}

impl Body {
    /// Is a paint needed for `want` (nothing yet, another width, scale or
    /// pictures)?
    pub fn needs(&self, want: &Want) -> bool {
        self.stage == Stage::Idle
            || (self.width - want.width).abs() > 0.5
            || (self.scale - want.scale).abs() > f32::EPSILON
            || self.show != want.show
    }

    /// Start a paint: the job for the painter, and the generation its pieces
    /// must carry.
    pub fn start(
        &mut self,
        html: &str,
        want: &Want,
        paper: &prepare::Paper,
    ) -> (engine::Job, Cancel, u64) {
        self.cancel.set();
        self.cancel = Cancel::default();
        self.generation += 1;
        self.stage = Stage::Painting;
        self.width = want.width;
        self.scale = want.scale;
        self.show = want.show;
        self.fresh.clear();
        self.fresh_links.clear();
        let prepared = prepare::prepare(html, paper, want.show && self.pictures.is_some());
        let job = engine::Job {
            html: prepared.html,
            css_width: want.width,
            scale: want.scale,
            pictures: if want.show {
                self.pictures.clone().unwrap_or_default()
            } else {
                Pictures::default()
            },
            fonts: prepared.fonts,
            tile_css: TILE_CSS,
            first_css: TILE_CSS,
        };
        (job, self.cancel.clone(), self.generation)
    }

    /// The paint in progress has shown nothing yet (its first tiles are next).
    pub fn tiles_pending(&self) -> bool {
        self.stage == Stage::Painting && self.fresh.is_empty()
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
    }

    /// A piece of the paint `generation`. Answers true when the paint is done.
    pub fn take(&mut self, generation: u64, piece: Piece) -> bool {
        if generation != self.generation {
            return false;
        }
        match piece {
            Piece::Laid {
                css_height,
                links,
                ms,
            } => {
                self.fresh_height = css_height;
                self.fresh_links = links;
                self.first_ms = ms;
                false
            }
            Piece::Tiles(tiles) => {
                let first = self.fresh.is_empty();
                self.fresh.extend(tiles.into_iter().map(handle));
                if first {
                    // the first screen is in: show the new paint from here on
                    self.tiles = std::mem::take(&mut self.fresh);
                    self.css_height = self.fresh_height;
                    self.links = std::mem::take(&mut self.fresh_links);
                    self.hover = None;
                } else {
                    self.tiles.append(&mut self.fresh);
                }
                false
            }
            Piece::Done { log, ms, truncated } => {
                self.tiles.append(&mut self.fresh);
                self.stage = Stage::Ready;
                self.total_ms = ms;
                self.truncated = truncated;
                self.wanted = log.wanted;
                true
            }
        }
    }

    /// The pointer moved over the paper (CSS px from its top left).
    pub fn moved(&mut self, p: Point) -> bool {
        let h = engine::link_at(&self.links, p.x, p.y).map(str::to_string);
        let changed = h != self.hover;
        self.hover = h;
        changed
    }
}

fn handle(t: Tile) -> (Handle, f32) {
    (Handle::from_rgba(t.width, t.height, t.rgba), t.css_height)
}

/// The paper: the tiles, one under the other, at their CSS size, with the
/// links under the pointer. `None` while there is nothing to show yet (the
/// caller keeps the paper's place).
pub fn view<'a, M: Clone + 'a>(
    body: &'a Body,
    on_move: impl Fn(Point) -> M + 'a,
    on_exit: M,
    on_press: M,
) -> Element<'a, M> {
    let tiles = column(
        body.tiles
            .iter()
            .map(|(h, css_h)| image(h.clone()).width(body.width).height(*css_h).into()),
    );
    let interaction = if body.hover.is_some() {
        mouse::Interaction::Pointer
    } else {
        mouse::Interaction::Text
    };
    mouse_area(container(tiles).width(Length::Fixed(body.width)))
        .on_move(on_move)
        .on_exit(on_exit)
        .on_press(on_press)
        .interaction(interaction)
        .into()
}

/// The URLs a painted body still wants from the web (its gate's list, the
/// trackers taken out) — what [`mail_core::api::Api::pictures`] is asked for.
pub fn to_fetch(body: &Body, html: &str, paper: &prepare::Paper) -> Vec<String> {
    let p = prepare::prepare(html, paper, false);
    let mut out = p.pictures;
    for w in &body.wanted {
        if !out.contains(w) && !p.trackers.contains(w) && !p.fonts.contains(w) {
            out.push(w.clone());
        }
    }
    out.retain(|u| mail_core::pictures::fetchable(u) && !p.trackers.contains(u));
    out
}
