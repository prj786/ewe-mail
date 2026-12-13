//! The painter: Blitz (Stylo styles, Taffy lays out, Parley shapes text)
//! painting through anyrender_vello_cpu into RGBA tiles — the spike's engine
//! (`spikes/html-body/src/engine.rs` on `spike/html-body`), kept alive: a
//! body is laid out once into a [`Live`] document that stays on the painter's
//! thread, and its tiles are painted from it when the window asks for them
//! (the first screen at once, the rest as they scroll into view). The same
//! document answers hit tests, selection, copy and find ([`super::text`]).
//!
//! A Blitz document holds raw pointers (it is not `Send`), so it is made,
//! used and dropped on the painter's own thread ([`super::worker`]), which
//! keeps one font context for every message (the system-font scan and an
//! emoji face load once, not per message: ~25 ms + ~140 ms). Only plain data
//! leaves it: pixels, boxes, text.

use std::sync::Arc;
use std::time::Instant;

use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{BaseDocument, DocumentConfig};
use blitz_html::HtmlDocument;
use blitz_traits::net::NetProvider;
use blitz_traits::shell::{ColorScheme, Viewport};
use mail_core::pictures::Pictures;

use super::gate::{Gate, Log};
use super::prepare::Prepared;

/// The most tiles one body has (about 256 000 CSS px): a body longer than
/// that ends there. Only the tiles in view are painted and kept, so this
/// bounds the layout, not the memory.
pub const MAX_TILES: usize = 256;

/// One tile of a painted body: `width` × `height` physical pixels, RGBA8.
#[derive(Clone)]
pub struct Tile {
    /// Which tile (from the top).
    pub index: usize,
    /// CSS px from the top of the document.
    pub top: f32,
    /// CSS px tall.
    pub css_height: f32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Tile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Tile({} {}×{} at {})",
            self.index, self.width, self.height, self.top
        )
    }
}

/// A link's box in CSS px from the top of the document.
#[derive(Clone, PartialEq)]
pub struct LinkBox {
    pub href: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl std::fmt::Debug for LinkBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LinkBox({},{} {}×{})", self.x, self.y, self.w, self.h)
    }
}

/// The link under a point (CSS px from the document's top left).
pub fn link_at(links: &[LinkBox], x: f32, y: f32) -> Option<&str> {
    links
        .iter()
        .find(|l| x >= l.x && x < l.x + l.w && y >= l.y && y < l.y + l.h)
        .map(|l| l.href.as_str())
}

/// What a paint sends, in order: the layout, the first screen's tiles, then
/// what the gate did. Later tiles come one request at a time
/// ([`super::worker::tiles`]); `Gone` answers a request for a document the
/// painter no longer keeps (lay it out again).
#[derive(Clone)]
pub enum Piece {
    Laid {
        css_height: f32,
        /// How many tiles the document is cut into.
        tiles: usize,
        links: Vec<LinkBox>,
        ms: f64,
    },
    Tiles(Vec<Tile>),
    Done {
        /// The web pictures this body would show once allowed: its `<img>`s
        /// and what the gate saw asked for (CSS backgrounds) — trackers and
        /// fonts never.
        fetch: Vec<String>,
        log: Log,
        ms: f64,
        truncated: bool,
    },
    Gone,
}

impl std::fmt::Debug for Piece {
    // the links and the pictures' URLs are the mail's: counts only
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Piece::Laid {
                css_height,
                tiles,
                links,
                ms,
            } => write!(
                f,
                "Laid({css_height}, {tiles} tiles, {} links, {ms:.1} ms)",
                links.len()
            ),
            Piece::Tiles(t) => write!(f, "Tiles({:?})", t),
            Piece::Done {
                fetch,
                log,
                ms,
                truncated,
            } => {
                write!(
                    f,
                    "Done({} to fetch, {log:?}, {ms:.1} ms, truncated {truncated})",
                    fetch.len()
                )
            }
            Piece::Gone => write!(f, "Gone"),
        }
    }
}

/// One paint of one body.
#[derive(Clone)]
pub struct Job {
    /// The cleaned body (the engine's `clean.rs` ran); the painter puts it
    /// on paper (`prepare`), on its own thread.
    pub body: String,
    pub paper: super::prepare::Paper,
    /// The web pictures keep their URLs (allowed and fetched).
    pub show: bool,
    pub css_width: f32,
    /// The window's scale: tiles are painted in physical pixels.
    pub scale: f32,
    /// The fetched web pictures (empty while pictures are off).
    pub pictures: Pictures,
    /// CSS px per tile.
    pub tile_css: f32,
    /// Paint these tiles at once (the first screen, or what was in view
    /// before a repaint); the rest wait until they are asked for.
    pub first: Vec<usize>,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("body", &self.body.len())
            .field("show", &self.show)
            .field("css_width", &self.css_width)
            .field("scale", &self.scale)
            .field("pictures", &self.pictures)
            .field("first", &self.first)
            .finish_non_exhaustive()
    }
}

thread_local! {
    static FONTS: blitz_dom::FontContext = blitz_dom::FontContext::default();
}

/// A laid-out body, alive on the painter's thread: it paints its tiles when
/// asked and answers hit tests, selection, copy and find.
pub struct Live {
    pub doc: HtmlDocument,
    renderer: Option<VelloCpuImageRenderer>,
    pw: u32,
    scale: f32,
    tile_css: f32,
    pub css_height: f32,
    /// How many tiles (at most [`MAX_TILES`]).
    pub tiles: usize,
    gate: Arc<Gate>,
    prepared: Prepared,
}

impl Live {
    /// Parse, answer the requests (the [`Gate`]), resolve and lay out `job`;
    /// the layout's piece goes with it.
    pub fn lay_out(job: &Job) -> (Live, Piece) {
        let t0 = Instant::now();
        let prepared = super::prepare::prepare(&job.body, &job.paper, job.show);
        let gate = Arc::new(Gate::new(job.pictures.clone(), prepared.fonts.clone()));
        let scale = job.scale.max(0.5);
        let pw = (job.css_width * scale).round().max(1.0) as u32;
        let view_h = (job.tile_css * scale).round().max(1.0) as u32;
        let mut doc = HtmlDocument::from_html(
            &prepared.html,
            DocumentConfig {
                // mail is paper in both themes: the document is always light
                viewport: Some(Viewport::new(pw, view_h, scale, ColorScheme::Light)),
                base_url: Some("about:blank".into()),
                net_provider: Some(gate.clone() as Arc<dyn NetProvider>),
                font_ctx: Some(FONTS.with(|f| f.clone())),
                ..Default::default()
            },
        );
        // the gate answers at once, so the resources are queued: resolving
        // handles them and lays out with the pictures' sizes
        let base: &mut BaseDocument = &mut doc;
        base.resolve_at_time_origin();
        base.handle_messages();
        base.resolve_at_frame_time();
        let css_height = base.root_element().final_layout().size.height.max(1.0);
        let links = collect_links(base);
        let tile_css = job.tile_css.max(1.0);
        let tiles = ((css_height / tile_css).ceil() as usize).clamp(1, MAX_TILES);
        let live = Live {
            doc,
            renderer: None,
            pw,
            scale,
            tile_css,
            css_height,
            tiles,
            gate,
            prepared,
        };
        let piece = Piece::Laid {
            css_height,
            tiles,
            links,
            ms: t0.elapsed().as_secs_f64() * 1000.0,
        };
        (live, piece)
    }

    /// The document (for hit tests, selection, find), scrolled to its top:
    /// every box it gives is in CSS px from the document's top left.
    pub fn base(&mut self) -> &mut BaseDocument {
        let base: &mut BaseDocument = &mut self.doc;
        base.set_viewport_scroll(blitz_dom::Point { x: 0.0, y: 0.0 });
        base
    }

    /// Paint tile `index` (`None` past the last one).
    pub fn tile(&mut self, index: usize) -> Option<Tile> {
        if index >= self.tiles {
            return None;
        }
        let top = index as f32 * self.tile_css;
        if top >= self.css_height {
            return None;
        }
        let h_css = self.tile_css.min(self.css_height - top);
        let (pw, scale) = (self.pw, self.scale);
        let ph = (h_css * scale).round().max(1.0) as u32;
        let base: &mut BaseDocument = &mut self.doc;
        base.set_viewport_scroll(blitz_dom::Point {
            x: 0.0,
            y: f64::from(top),
        });
        let r = self
            .renderer
            .get_or_insert_with(|| VelloCpuImageRenderer::new(pw, ph));
        r.resize(pw, ph);
        let mut rgba = Vec::with_capacity((pw * ph * 4) as usize);
        r.render_to_vec(
            |scene| blitz_paint::paint_scene(scene, base, f64::from(scale), pw, ph, 0, 0),
            &mut rgba,
        );
        base.set_viewport_scroll(blitz_dom::Point { x: 0.0, y: 0.0 });
        Some(Tile {
            index,
            top,
            css_height: h_css,
            width: pw,
            height: ph,
            rgba,
        })
    }

    /// Let the CPU renderer go (its canvas and buffers: a few MB at a
    /// tile's size) between batches of tiles; the next batch makes it again.
    pub fn rest(&mut self) {
        self.renderer = None;
    }

    /// What the gate did and what to fetch once pictures are allowed.
    pub fn done(&self, ms: f64) -> Piece {
        let log = self.gate.log();
        let p = &self.prepared;
        let mut fetch = p.pictures.clone();
        for w in &log.wanted {
            if !fetch.contains(w) && !p.trackers.contains(w) && !p.fonts.contains(w) {
                fetch.push(w.clone());
            }
        }
        fetch.retain(|u| mail_core::pictures::fetchable(u) && !p.trackers.contains(u));
        Piece::Done {
            fetch,
            log,
            ms,
            truncated: (self.tiles as f32) * self.tile_css < self.css_height,
        }
    }
}

/// Lay out `job` and paint all of it, sending the pieces as they are ready
/// (the tests' and the measuring's way; the window asks tile by tile).
/// `send` answers false when nobody wants the rest: the paint stops there.
pub fn paint(job: &Job, mut send: impl FnMut(Piece) -> bool) {
    let t0 = Instant::now();
    let (mut live, laid) = Live::lay_out(job);
    if !send(laid) {
        return;
    }
    for i in 0..live.tiles {
        let Some(t) = live.tile(i) else { break };
        if !send(Piece::Tiles(vec![t])) {
            return;
        }
    }
    send(live.done(t0.elapsed().as_secs_f64() * 1000.0));
}

/// Every `a[href]`'s boxes (one per line for a link that wraps), in CSS px
/// with the document scrolled to the top.
fn collect_links(doc: &BaseDocument) -> Vec<LinkBox> {
    let mut out = Vec::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(id) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        stack.extend(node.children.iter().copied());
        let Some(el) = node.element_data() else {
            continue;
        };
        if &*el.name.local != "a" {
            continue;
        }
        let Some(href) = el
            .attrs()
            .iter()
            .find(|a| &*a.name.local == "href")
            .map(|a| a.value.to_string())
        else {
            continue;
        };
        let mut rects = doc.node_client_rects(id);
        // a block link around a picture: its own box may be empty, its child's is not
        if rects.iter().all(|r| r.width <= 0.0 || r.height <= 0.0) {
            for c in node.children.iter() {
                rects.extend(doc.node_client_rects(*c));
            }
        }
        for r in rects {
            if r.width > 0.0 && r.height > 0.0 {
                out.push(LinkBox {
                    href: href.clone(),
                    x: r.x as f32,
                    y: r.y as f32,
                    w: r.width as f32,
                    h: r.height as f32,
                });
            }
        }
    }
    out
}
