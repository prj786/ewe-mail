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
    /// What the link shows (its text, whitespace folded, at most 200
    /// characters): a text that is itself an address is held to the href's
    /// host before it opens ([`super::deceptive`]).
    pub text: String,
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
    link_box_at(links, x, y).map(|l| l.href.as_str())
}

/// The link box under a point.
pub fn link_box_at(links: &[LinkBox], x: f32, y: f32) -> Option<&LinkBox> {
    links
        .iter()
        .find(|l| x >= l.x && x < l.x + l.w && y >= l.y && y < l.y + l.h)
}

/// The largest cleaned body laid out (bytes; `data:` pictures included):
/// beyond it the window shows the message's text.
pub const MAX_BODY_BYTES: usize = 32 << 20;

/// Why a body is shown as its text instead of as designed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// More than [`super::prepare::MAX_ELEMENTS`] elements, more than
    /// [`super::prepare::MAX_TEXT_BYTES`] of text, or more than
    /// [`MAX_BODY_BYTES`]: never laid out.
    TooBig,
    /// The painter failed on it (a panic in Blitz, caught): not tried again
    /// while the window lives.
    Broke,
    /// Laying it out (or painting it) took longer than the painter may
    /// spend on one body ([`super::worker::SLOW`]): given up on, not tried
    /// again while the window lives.
    Slow,
}

/// Hold the next layout this long before it starts (the tests: a body too
/// slow to lay out, without spending the time on a real one).
static STALL_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Make the next layout take at least `d` (the tests only).
#[doc(hidden)]
pub fn stall_next_layout(d: std::time::Duration) {
    STALL_MS.store(
        d.as_millis().min(u128::from(u64::MAX)) as u64,
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// What a paint sends, in order: the layout, the first screen's tiles, then
/// what the gate did. Later tiles come one request at a time
/// ([`super::worker::tiles`]); `Gone` answers a request for a document the
/// painter no longer keeps (lay it out again); `Failed`: this body is not
/// laid out (show its text).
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
        /// The gate saw the document ask the web for something (a picture
        /// to fetch, or a font or stylesheet it refused): the bar shows.
        asked: bool,
    },
    Gone,
    Failed(Why),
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
                ..
            } => {
                write!(
                    f,
                    "Done({} to fetch, {log:?}, {ms:.1} ms, truncated {truncated})",
                    fetch.len()
                )
            }
            Piece::Gone => write!(f, "Gone"),
            Piece::Failed(w) => write!(f, "Failed({w:?})"),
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
    /// the layout's piece goes with it. A body too big to lay out safely is
    /// not parsed at all: `(None, Piece::Failed(Why::TooBig))`.
    pub fn lay_out(job: &Job) -> (Option<Live>, Piece) {
        let t0 = Instant::now();
        let stall = STALL_MS.swap(0, std::sync::atomic::Ordering::Relaxed);
        if stall > 0 {
            std::thread::sleep(std::time::Duration::from_millis(stall));
        }
        if job.body.len() > MAX_BODY_BYTES {
            return (None, Piece::Failed(Why::TooBig));
        }
        let prepared = super::prepare::prepare(&job.body, &job.paper, job.show);
        if prepared.elements > super::prepare::MAX_ELEMENTS
            || prepared.text > super::prepare::MAX_TEXT_BYTES
        {
            return (None, Piece::Failed(Why::TooBig));
        }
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
        let tile_css = job.tile_css.max(1.0);
        // `height: calc(1px / 0)` lays out as infinity: never past the
        // tiles a body may have
        let most = MAX_TILES as f32 * tile_css;
        let h = base.root_element().final_layout().size.height;
        let css_height = if h.is_nan() { 1.0 } else { h.clamp(1.0, most) };
        let links = collect_links(base);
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
        (Some(live), piece)
    }

    /// About what this document holds in memory (bytes): its decoded
    /// pictures twice (Blitz's copy and the painter's), its elements, its
    /// laid-out text. The painter keeps documents within a budget of these.
    pub fn weight(&self) -> usize {
        weigh(self.gate.pixels(), &self.prepared)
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

    /// What the gate did and what to fetch once pictures are allowed: the
    /// document's own pictures — its `<img>`s (prepare's list, less those
    /// whose laid-out box is 3 × 3 px or less) and the CSS backgrounds of its
    /// elements larger than that — never what else the gate saw asked for
    /// (a font behind a CSS escape is a request, not a picture).
    pub fn done(&self, ms: f64) -> Piece {
        let log = self.gate.log();
        let p = &self.prepared;
        let laid = laid_pictures(&self.doc, p.pictures.len());
        let mut fetch: Vec<String> = p
            .pictures
            .iter()
            .enumerate()
            .filter(|(i, _)| !laid.tiny.contains(i))
            .map(|(_, u)| u.clone())
            .collect();
        for u in laid.backgrounds {
            if !fetch.contains(&u) {
                fetch.push(u);
            }
        }
        fetch.retain(|u| {
            mail_core::pictures::fetchable(u) && !p.trackers.contains(u) && !p.fonts.contains(u)
        });
        let asked = !fetch.is_empty()
            || !log.wanted.is_empty()
            || log.refused.iter().any(|r| r.starts_with("http"));
        Piece::Done {
            fetch,
            log,
            ms,
            truncated: (self.tiles as f32) * self.tile_css < self.css_height,
            asked,
        }
    }
}

/// What a laid-out text costs a byte: ~100 bytes measured resident (3 MB
/// of words: 290 MB), ~150 at the peak while a tile is painted; counted at
/// 200. The DOM's own strings are a few bytes a byte of HTML.
pub const TEXT_WEIGHT: usize = 200;

/// The weight of a document whose pictures decode to `pixels`.
pub fn weigh(pixels: u64, p: &Prepared) -> usize {
    let pictures = pixels.saturating_mul(8) as usize;
    pictures
        .saturating_add(p.elements.saturating_mul(2048))
        .saturating_add(p.html.len().saturating_mul(4))
        .saturating_add(p.text.saturating_mul(TEXT_WEIGHT))
}

/// What the laid-out document says about its pictures.
struct Laid {
    /// Indices into prepare's list whose `<img>` is 3 × 3 px or less by its
    /// computed style.
    tiny: Vec<usize>,
    /// Web URLs of CSS backgrounds (and masks) on elements shown and larger
    /// than that.
    backgrounds: Vec<String>,
}

/// Walk the laid-out document: the boxes of the listed `<img>`s (a picture
/// prepare hid, having no size of its own, is not judged by its hidden box)
/// and the backgrounds Stylo resolved, with their elements' boxes.
fn laid_pictures(doc: &BaseDocument, listed: usize) -> Laid {
    let mut out = Laid {
        tiny: Vec::new(),
        backgrounds: Vec::new(),
    };
    let mut stack = vec![doc.root_node().id];
    while let Some(id) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        stack.extend(node.children.iter().copied());
        let Some(el) = node.element_data() else {
            continue;
        };
        // judged by the computed width and height (a stylesheet's
        // `width:1px`), never by a box that came out small for another
        // reason (a percentage in a shrinking cell, a picture prepare hid);
        // an axis left `auto` beside a length takes the laid-out box's (the
        // paper's `img{height:auto}` drops the height attribute: 1 × 400
        // and 400 × 1 are judged alike, both by their boxes)
        let small = node.primary_styles().is_some() && {
            let style = node.layout_style();
            let size = taffy::CoreStyle::size(&style);
            let boxed = &*el.name.local == "img"
                || node.display_style().is_some_and(|d| !d.is_inline_flow());
            let laid = node.final_layout().size;
            let (w, h) = match (size.width.into_option(), size.height.into_option()) {
                (Some(w), None) if boxed && size.height.is_auto() => (Some(w), Some(laid.height)),
                (None, Some(h)) if boxed && size.width.is_auto() => (Some(laid.width), Some(h)),
                wh => wh,
            };
            taffy::CoreStyle::box_generation_mode(&style) == taffy::BoxGenerationMode::None
                || super::prepare::tiny(w, h)
        };
        if &*el.name.local == "img" {
            let attr = |n: &str| {
                el.attrs()
                    .iter()
                    .find(|a| &*a.name.local == n)
                    .map(|a| a.value.to_string())
            };
            if let Some(i) = attr(super::prepare::PIC_ATTR).and_then(|v| v.parse::<usize>().ok())
                && i < listed
                && attr("hidden").is_none()
                && small
            {
                out.tiny.push(i);
            }
        }
        for img in el
            .background_images
            .iter()
            .chain(el.mask_images.iter())
            .flatten()
        {
            let u = img.url.as_str();
            if !small
                && matches!(img.url.scheme(), "http" | "https")
                && !out.backgrounds.iter().any(|b| b == u)
            {
                out.backgrounds.push(u.to_string());
            }
        }
    }
    out
}

/// Lay out `job` and paint all of it, sending the pieces as they are ready
/// (the tests' and the measuring's way; the window asks tile by tile).
/// `send` answers false when nobody wants the rest: the paint stops there.
pub fn paint(job: &Job, mut send: impl FnMut(Piece) -> bool) {
    let t0 = Instant::now();
    let (live, laid) = Live::lay_out(job);
    if !send(laid) {
        return;
    }
    let Some(mut live) = live else { return };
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
        let text: String = node
            .text_content()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(200)
            .collect();
        let mut rects = doc.node_client_rects(id);
        // a block link around a picture: its own box may be empty, its child's is not
        if rects.iter().all(|r| r.width <= 0.0 || r.height <= 0.0) {
            for c in node.children.iter() {
                rects.extend(doc.node_client_rects(*c));
            }
        }
        for r in rects {
            let finite = [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite());
            if finite && r.width > 0.0 && r.height > 0.0 {
                out.push(LinkBox {
                    href: href.clone(),
                    text: text.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_weighs_its_laid_out_text() {
        let paper = super::super::prepare::Paper {
            paper: "#ffffff".into(),
            ink: "#111111".into(),
            pad: 16.0,
        };
        // the review's 8 M words weighed 96 MB and peaked at 3.6 GB; a
        // tenth of them must weigh at least what it holds (~100 B a byte)
        let words = format!("<p>{}</p>", "ab ".repeat(800_000));
        let p = super::super::prepare::prepare(&words, &paper, false);
        assert_eq!(p.text, 2_400_000);
        assert!(weigh(0, &p) >= 2_400_000 * 150, "{}", weigh(0, &p));
        // two such documents pass the painter's budget: the older goes
        assert!(2 * weigh(0, &p) > super::super::worker::DOCS_BUDGET);
        // a newsletter weighs a few MB
        let mail = include_str!("../../demo/marketing.html");
        let p = super::super::prepare::prepare(mail, &paper, false);
        assert!(p.text < 64 << 10, "{}", p.text);
        assert!(weigh(0, &p) < 16 << 20, "{}", weigh(0, &p));
    }
}
