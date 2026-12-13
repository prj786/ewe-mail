//! The painter: Blitz (Stylo styles, Taffy lays out, Parley shapes text)
//! painting through anyrender_vello_cpu into RGBA tiles — the spike's engine
//! (`spikes/html-body/src/engine.rs` on `spike/html-body`), made to stream:
//! the layout and the first screen go out first, the rest of the tiles after.
//!
//! A Blitz document holds raw pointers (it is not `Send`), so one call does
//! everything on the calling thread — parse, answer requests (the [`Gate`]),
//! lay out, paint, collect the links — and hands back plain data. It runs on
//! the painter's own thread ([`super::worker`]), which keeps one font context
//! for every message (the system-font scan and an emoji face load once, not
//! per message: ~25 ms + ~140 ms).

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

/// The most tiles one body paints (about 48 000 CSS px): a body longer than
/// that ends there rather than taking hundreds of megabytes.
pub const MAX_TILES: usize = 48;

/// One tile of a painted body: `width` × `height` physical pixels, RGBA8.
#[derive(Clone)]
pub struct Tile {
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
        write!(f, "Tile({}×{} at {})", self.width, self.height, self.top)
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

/// What a paint sends, in order: the layout, the tiles (in one or more
/// batches, top first), then what the gate did.
#[derive(Clone)]
pub enum Piece {
    Laid {
        css_height: f32,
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
}

impl std::fmt::Debug for Piece {
    // the links and the pictures' URLs are the mail's: counts only
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Piece::Laid {
                css_height,
                links,
                ms,
            } => write!(f, "Laid({css_height}, {} links, {ms:.1} ms)", links.len()),
            Piece::Tiles(t) => write!(f, "Tiles({})", t.len()),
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
    /// Send the tiles covering this much first (the first screen).
    pub first_css: f32,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("body", &self.body.len())
            .field("show", &self.show)
            .field("css_width", &self.css_width)
            .field("scale", &self.scale)
            .field("pictures", &self.pictures)
            .finish_non_exhaustive()
    }
}

thread_local! {
    static FONTS: blitz_dom::FontContext = blitz_dom::FontContext::default();
}

/// Paint `job`, sending the pieces as they are ready. `send` answers false
/// when nobody wants the rest (the message closed, a newer paint started):
/// the paint stops there.
pub fn paint(job: &Job, mut send: impl FnMut(Piece) -> bool) {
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
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    if !send(Piece::Laid {
        css_height,
        links,
        ms,
    }) {
        return;
    }

    let mut renderer: Option<VelloCpuImageRenderer> = None;
    let mut batch = Vec::new();
    let mut first_sent = false;
    let mut top = 0.0f32;
    let mut count = 0;
    while top < css_height && count < MAX_TILES {
        let h_css = job.tile_css.min(css_height - top);
        let ph = (h_css * scale).round().max(1.0) as u32;
        base.set_viewport_scroll(blitz_dom::Point {
            x: 0.0,
            y: f64::from(top),
        });
        let r = renderer.get_or_insert_with(|| VelloCpuImageRenderer::new(pw, ph));
        r.resize(pw, ph);
        let mut rgba = Vec::with_capacity((pw * ph * 4) as usize);
        r.render_to_vec(
            |scene| blitz_paint::paint_scene(scene, base, f64::from(scale), pw, ph, 0, 0),
            &mut rgba,
        );
        batch.push(Tile {
            top,
            css_height: h_css,
            width: pw,
            height: ph,
            rgba,
        });
        top += h_css;
        count += 1;
        if !first_sent && (top >= job.first_css || top >= css_height) {
            first_sent = true;
            if !send(Piece::Tiles(std::mem::take(&mut batch))) {
                return;
            }
        }
    }
    if !batch.is_empty() && !send(Piece::Tiles(batch)) {
        return;
    }
    let truncated = top < css_height;
    let log = gate.log();
    let mut fetch = prepared.pictures.clone();
    for w in &log.wanted {
        if !fetch.contains(w) && !prepared.trackers.contains(w) && !prepared.fonts.contains(w) {
            fetch.push(w.clone());
        }
    }
    fetch.retain(|u| mail_core::pictures::fetchable(u) && !prepared.trackers.contains(u));
    send(Piece::Done {
        fetch,
        log,
        ms: t0.elapsed().as_secs_f64() * 1000.0,
        truncated,
    });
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
