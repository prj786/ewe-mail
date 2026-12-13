//! The text of a live HTML body (docs/MAIL-LIBEWE.md, phase 2 "find"): what
//! the painter's document answers about its words — where a point falls in
//! the text, the selection the pointer makes (a press, a drag, a double click
//! for a word, a triple click for a paragraph, Shift+click to extend), the
//! selected text for Ctrl+C, and the boxes of every match of a find.
//!
//! Text in Blitz is laid out per *inline root* (a paragraph, a table cell, a
//! heading: one Parley layout each). A position is (inline root, byte offset
//! in its text); Blitz's own selection (`set_text_selection`,
//! `get_text_selection_ranges`) holds the anchor and the focus, and the boxes
//! come from Parley's selection geometry, moved to the root's content box —
//! all in CSS px from the document's top left (the document scrolled to its
//! top: [`super::engine::Live::base`]).

use blitz_dom::{BaseDocument, Node, NodeId};
use parley::{Affinity, Cursor, Selection};

use crate::find;

/// A box in CSS px from the document's top left.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// What the pointer does to the selection (CSS px from the document's top
/// left).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SelectOp {
    /// A press: a caret (1), the word under it (2), its paragraph (3).
    Start(f32, f32, u8),
    /// Shift+press: the selection's far end moves here.
    Extend(f32, f32),
    /// The pointer dragged here, the button held.
    Drag(f32, f32),
    /// Everything in the body.
    All,
    Clear,
}

/// The most matches one find answers (a find for "e" in a long mail).
pub const MAX_MATCHES: usize = 1000;

/// Every inline root in document order (Blitz's own walk: block children in
/// layout order, an inline root's inline content is its text).
pub fn inline_roots(doc: &BaseDocument) -> Vec<NodeId> {
    let mut out = Vec::new();
    let Some(root) = doc.try_root_element() else {
        return out;
    };
    walk(doc, root, &mut out);
    out
}

fn walk(doc: &BaseDocument, node: &Node, out: &mut Vec<NodeId>) {
    if node.flags.is_inline_root() {
        // its inline content is its text; an inline-block in it (a
        // newsletter's button) is an inline root of its own, after it
        out.push(node.id);
    }
    let children = node.layout_children.borrow();
    let ids: Vec<NodeId> = match children.as_ref() {
        Some(c) => c.iter().copied().collect(),
        None => return,
    };
    drop(children);
    for id in ids {
        if let Some(n) = doc.get_node(id) {
            walk(doc, n, out);
        }
    }
}

/// The text an inline root lays out.
pub fn root_text(doc: &BaseDocument, root: NodeId) -> Option<&str> {
    let el = doc.get_node(root)?.element_data()?;
    Some(el.inline_layout_data.as_ref()?.text.as_str())
}

/// The boxes of `start..end` of an inline root's text (one per line).
pub fn range_rects(doc: &BaseDocument, root: NodeId, start: usize, end: usize) -> Vec<Rect> {
    let mut out = Vec::new();
    let Some(node) = doc.get_node(root) else {
        return out;
    };
    let Some(tl) = node
        .element_data()
        .and_then(|e| e.inline_layout_data.as_ref())
    else {
        return out;
    };
    let Some(bb) = doc.get_client_bounding_rect(root) else {
        return out;
    };
    let l = node.unrounded_layout();
    let ox = bb.x as f32 + l.padding.left + l.border.left;
    let oy = bb.y as f32 + l.padding.top + l.border.top + tl.block_offset;
    let layout = &tl.layout;
    let scale = layout.scale().max(0.01);
    let (a, b) = (start.min(end), start.max(end).min(tl.text.len()));
    if a >= b {
        return out;
    }
    let sel = Selection::new(
        Cursor::from_byte_index(layout, a, Affinity::Downstream),
        Cursor::from_byte_index(layout, b, Affinity::Downstream),
    );
    sel.geometry_with(layout, |r, _| {
        let w = (r.x1 - r.x0) as f32 / scale;
        let h = (r.y1 - r.y0) as f32 / scale;
        if w > 0.0 && h > 0.0 {
            out.push(Rect {
                x: ox + r.x0 as f32 / scale,
                y: oy + r.y0 as f32 / scale,
                w,
                h,
            });
        }
    });
    out
}

/// The text position under a point, or the nearest one on its line (the
/// paper's padding, the gap beside a short line), or the document's start
/// or end above or below all text.
fn position(doc: &BaseDocument, x: f32, y: f32) -> Option<(NodeId, usize)> {
    if let Some(p) = doc.find_text_position(x, y) {
        return Some(p);
    }
    let roots = inline_roots(doc);
    // the line under the point: the nearest end of the root whose box holds y
    for &r in &roots {
        let Some(bb) = doc.get_client_bounding_rect(r) else {
            continue;
        };
        let (top, bottom) = (bb.y as f32, (bb.y + bb.height) as f32);
        if y >= top && y < bottom {
            let len = root_text(doc, r).map_or(0, str::len);
            // try the root's own lines at its left and right edges
            let l = (bb.x as f32 + 1.0).max(0.0);
            let rr = (bb.x + bb.width) as f32 - 1.0;
            for px in [l, rr] {
                if let Some(p) = doc.find_text_position(px, y)
                    && p.0 == r
                {
                    return Some(p);
                }
            }
            return Some((r, if x < l { 0 } else { len }));
        }
    }
    // above everything: the start; below: the end
    let first = *roots.first()?;
    let last = *roots.last()?;
    let first_top = doc.get_client_bounding_rect(first).map_or(0.0, |b| b.y) as f32;
    if y < first_top {
        return Some((first, 0));
    }
    Some((last, root_text(doc, last).map_or(0, str::len)))
}

/// Where a selection started: Blitz keeps its anchor to itself, and a press
/// with no drag yet (a caret) has no ranges to read it back from.
pub type Anchor = Option<(NodeId, usize)>;

/// Apply a pointer's selection step; the boxes of the selection after it.
pub fn select(doc: &mut BaseDocument, anchor: &mut Anchor, op: SelectOp) -> Vec<Rect> {
    match op {
        SelectOp::Clear => {
            *anchor = None;
            doc.clear_text_selection();
        }
        SelectOp::All => {
            let roots = inline_roots(doc);
            match (roots.first(), roots.last()) {
                (Some(&a), Some(&b)) => {
                    let end = root_text(doc, b).map_or(0, str::len);
                    *anchor = Some((a, 0));
                    doc.set_text_selection(a, 0, b, end);
                }
                _ => {
                    *anchor = None;
                    doc.clear_text_selection();
                }
            }
        }
        SelectOp::Start(x, y, clicks) => match position(doc, x, y) {
            None => {
                *anchor = None;
                doc.clear_text_selection();
            }
            Some((root, at)) => {
                let text = root_text(doc, root).unwrap_or_default();
                let (a, b) = match clicks {
                    0 | 1 => (at, at),
                    2 => find::word_at(text, at),
                    _ => (0, text.len()),
                };
                *anchor = Some((root, a));
                doc.set_text_selection(root, a, root, b);
            }
        },
        SelectOp::Extend(x, y) | SelectOp::Drag(x, y) => {
            if let Some((root, at)) = position(doc, x, y) {
                match *anchor {
                    Some((ar, aa)) => doc.set_text_selection(ar, aa, root, at),
                    None => {
                        // pressed where there was no text: it starts here
                        *anchor = Some((root, at));
                        doc.set_text_selection(root, at, root, at);
                    }
                }
            }
        }
    }
    selection_rects(doc)
}

/// The boxes of the current selection.
pub fn selection_rects(doc: &BaseDocument) -> Vec<Rect> {
    let mut out = Vec::new();
    for (root, a, b) in doc.get_text_selection_ranges() {
        out.extend(range_rects(doc, root, a, b));
    }
    out
}

/// The nearest table cell (`td`/`th`) and its row above a node.
fn cell_of(doc: &BaseDocument, id: NodeId) -> (Option<NodeId>, Option<NodeId>) {
    let mut cur = doc.get_node(id);
    let mut cell = None;
    while let Some(n) = cur {
        if let Some(el) = n.element_data() {
            match &*el.name.local {
                "td" | "th" if cell.is_none() => cell = Some(n.id),
                "tr" if cell.is_some() => return (cell, Some(n.id)),
                "table" => return (cell, None),
                _ => {}
            }
        }
        cur = n.parent.and_then(|p| doc.get_node(p));
    }
    (cell, None)
}

/// The selected text, as a person expects it pasted: an inline root's text
/// as it reads (inline elements run on), a tab between the cells of one
/// table row, a new line between blocks and rows; the boxes inline pictures
/// stand in for are left out.
pub fn selected_text(doc: &BaseDocument) -> Option<String> {
    let ranges = doc.get_text_selection_ranges();
    let mut out = String::new();
    let mut prev: Option<NodeId> = None;
    for (root, a, b) in ranges {
        let Some(node) = doc.get_node(root) else {
            continue;
        };
        let Some(tl) = node
            .element_data()
            .and_then(|e| e.inline_layout_data.as_ref())
        else {
            continue;
        };
        let Some(text) = tl.text.get(a..b) else {
            continue;
        };
        let piece: String = text
            .char_indices()
            .filter(|&(i, _)| !tl.is_inline_box_char(a + i))
            .map(|(_, c)| c)
            .collect();
        if piece.is_empty() {
            continue;
        }
        if let Some(p) = prev {
            let (c1, r1) = cell_of(doc, p);
            let (c2, r2) = cell_of(doc, root);
            let same_row = r1.is_some() && r1 == r2 && c1 != c2;
            if same_row {
                trim_end_spaces(&mut out);
                out.push('\t');
            } else if !out.ends_with('\n') {
                trim_end_spaces(&mut out);
                out.push('\n');
            }
        }
        out.push_str(&piece);
        prev = Some(root);
    }
    trim_end_spaces(&mut out);
    (!out.is_empty()).then_some(out)
}

fn trim_end_spaces(s: &mut String) {
    while s.ends_with(' ') {
        s.pop();
    }
}

/// Every match of `query` (case folded) in the body's text that someone
/// can see (it has a box: zero-size text is left out), in document order:
/// (inline root, byte range, boxes). At most [`MAX_MATCHES`].
fn found(doc: &BaseDocument, query: &str) -> Vec<(NodeId, std::ops::Range<usize>, Vec<Rect>)> {
    let mut out = Vec::new();
    if query.trim().is_empty() {
        return out;
    }
    for root in inline_roots(doc) {
        let Some(text) = root_text(doc, root) else {
            continue;
        };
        for m in find::matches(text, query) {
            let rects = range_rects(doc, root, m.start, m.end);
            if !rects.is_empty() {
                out.push((root, m, rects));
                if out.len() >= MAX_MATCHES {
                    return out;
                }
            }
        }
    }
    out
}

/// Every match of `query` (case folded) in the body's text, in document
/// order, each as its boxes (one per line it spans).
pub fn find(doc: &BaseDocument, query: &str) -> Vec<Vec<Rect>> {
    found(doc, query).into_iter().map(|(_, _, r)| r).collect()
}

/// Select from the start of the `from.1`-th match of `from.0` to the end of
/// the `to.1`-th match of `to.0` (the find's current match when the bar
/// closes: it becomes the selection, as in a browser).
pub fn select_text(
    doc: &mut BaseDocument,
    anchor: &mut Anchor,
    from: (&str, usize),
    to: (&str, usize),
) -> Vec<Rect> {
    let a = found(doc, from.0).into_iter().nth(from.1);
    let b = found(doc, to.0).into_iter().nth(to.1);
    if let (Some((ar, am, _)), Some((br, bm, _))) = (a, b) {
        *anchor = Some((ar, am.start));
        doc.set_text_selection(ar, am.start, br, bm.end);
    }
    selection_rects(doc)
}

#[cfg(test)]
mod tests {
    use super::super::engine::{Job, Live};
    use super::super::prepare::Paper;
    use super::*;

    fn live(body: &str) -> Live {
        let job = Job {
            body: body.into(),
            paper: Paper {
                paper: "#ffffff".into(),
                ink: "#111111".into(),
                pad: 16.0,
            },
            show: false,
            css_width: 600.0,
            scale: 1.0,
            pictures: Default::default(),
            tile_css: 1024.0,
            first: vec![],
        };
        Live::lay_out(&job).0.expect("laid out")
    }

    #[test]
    fn roots_in_document_order() {
        let mut l = live(
            "<p>one</p><div><p>two</p><table><tr><td>three</td><td>four</td></tr></table></div>",
        );
        let doc = l.base();
        let texts: Vec<String> = inline_roots(doc)
            .into_iter()
            .filter_map(|r| root_text(doc, r).map(|t| t.trim().to_string()))
            .filter(|t| !t.is_empty())
            .collect();
        assert_eq!(texts, ["one", "two", "three", "four"]);
    }

    #[test]
    fn a_word_s_boxes_sit_on_its_line() {
        let mut l = live("<p>alpha beta gamma</p><p>delta</p>");
        let doc = l.base();
        let found = find(doc, "beta");
        assert_eq!(found.len(), 1);
        let r = found[0][0];
        // the paper's padding is 16 px: the first line starts there
        assert!(
            r.x > 16.0 && r.y >= 16.0 && r.h > 10.0 && r.w > 10.0,
            "{r:?}"
        );
        let d = find(doc, "delta")[0][0];
        assert!(
            d.y > r.bottom() - 1.0,
            "the next paragraph is below: {d:?} {r:?}"
        );
    }
}
