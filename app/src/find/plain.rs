//! A plain-text body that can be selected and searched: the text drawn
//! exactly as phase 1's rich text drew it (the same paragraph: size, line
//! height, wrapping, web links in `accent-text`, underlined) with the find's
//! matches and the selection painted behind the words, and the pointer's
//! presses turned into selection steps (byte offsets of the message's text).
//! libewe's rich text has no selection (an ask: `rich_text` selection +
//! copy), so the widget is the app's, over the same `Paragraph` iced lays
//! out — its cosmic-text buffer answers where a point falls and where a
//! range of bytes is drawn.
//!
//! Colours: the selection is a field's (`accent-subtle`, as libewe's text
//! fields select), the find's matches `warning-subtle`, the current one
//! ringed in `warning`.

use std::ops::Range;

use ewe::iced::advanced::graphics::text::Paragraph as Para;
use ewe::iced::advanced::graphics::text::cosmic_text;
use ewe::iced::advanced::layout::{self, Layout};
use ewe::iced::advanced::renderer::{self, Renderer as _};
use ewe::iced::advanced::text::{self, Paragraph as _, Renderer as _};
use ewe::iced::advanced::widget::{Operation, Tree, tree};
use ewe::iced::advanced::{Clipboard, Shell, Widget, mouse};
use ewe::iced::alignment;
use ewe::iced::widget::Id;
use ewe::iced::widget::text::{LineHeight, Shaping, Span, Wrapping};
use ewe::iced::{
    Background, Border, Element, Event, Font, Length, Pixels, Point, Rectangle, Size, Vector,
};
use mail_core::text::linkify;
use mail_core::types::Message as Mail;

use super::PlainOp;
use crate::app::{MailApp, Message};

/// How far the pointer moves, pressed on a link, before it selects instead.
const DRAG_SLOP: f32 = 4.0;

/// The most of a message's text the window lays out (a plain mail, or a
/// body shown as its text): the paragraph is shaped and wrapped on the UI
/// thread, all of it at once, so a 10 MB letter would hold the window for
/// seconds and its memory for good. What is past it is left out with a line
/// that says so ([`TOO_LONG`]); the find, the selection and the copy see
/// what is shown.
pub const SHOWN_TEXT: usize = 256 * 1024;

/// How far back from [`SHOWN_TEXT`] the cut looks for a line's end.
const CUT_AT_LINE: usize = 4 * 1024;

/// The line under a text cut at [`SHOWN_TEXT`].
pub const TOO_LONG: &str = "The rest of this message is too long to show here.";

/// The part of `text` the window shows, and whether some was left out: all
/// of it up to [`SHOWN_TEXT`], else the first [`SHOWN_TEXT`] bytes cut after
/// the last line's end near the limit (or at a character's edge). A slice:
/// nothing is copied or scanned past the limit.
pub fn shown(text: &str) -> (&str, bool) {
    if text.len() <= SHOWN_TEXT {
        return (text, false);
    }
    let end = text.floor_char_boundary(SHOWN_TEXT);
    let from = text.floor_char_boundary(end.saturating_sub(CUT_AT_LINE));
    let end = text[from..end].rfind('\n').map_or(end, |i| from + i + 1);
    (&text[..end], true)
}

/// The text a message shows (see [`shown`]).
pub fn shown_text(m: &Mail) -> &str {
    shown(&m.text).0
}

/// The message's plain text: selectable, its find matches lit.
pub fn view<'a>(app: &'a MailApp, m: &'a Mail) -> ewe::Element<'a, Message> {
    let t = ewe::theme::tokens();
    let text = shown_text(m);
    let (marks, current) = super::plain_marks(app, &m.id, text);
    let id = m.id.clone();
    Element::new(Plain {
        id: super::body_id(&m.id),
        text,
        size: t.size.font_md,
        line_height: t.size.line_lg,
        marks,
        current,
        selection: super::plain_selection(app, &m.id),
        on_link: Box::new(|u| Message::Link(u.into())),
        on_select: Box::new(move |op| Message::Find(super::Msg::Plain(id.clone(), op))),
    })
}

struct Plain<'a, M> {
    id: Id,
    text: &'a str,
    size: f32,
    line_height: f32,
    marks: Vec<Range<usize>>,
    current: Option<usize>,
    selection: Option<(usize, usize)>,
    on_link: Box<dyn Fn(String) -> M + 'a>,
    on_select: Box<dyn Fn(PlainOp) -> M + 'a>,
}

/// The widget's state: the laid-out paragraph and the pointer's press.
/// Public for [`super::Reveal`], which asks it where a match is drawn.
#[derive(Default)]
pub struct State {
    paragraph: Para,
    /// The text the paragraph was made of.
    text: String,
    spans: Vec<Span<'static, String, Font>>,
    /// Where each of the paragraph's lines starts in the text (bytes).
    starts: Vec<usize>,
    press: Option<Press>,
    last_click: Option<mouse::Click>,
    last_drag: Option<usize>,
    hovered: Option<usize>,
    shift: bool,
}

#[derive(Clone, Copy)]
struct Press {
    at: Point,
    /// Pressed on this link span (a click if it is let go there).
    link: Option<usize>,
    selecting: bool,
}

fn spans(text: &str) -> Vec<Span<'static, String, Font>> {
    let t = ewe::theme::tokens();
    let link = ewe::theme::color(t.color.accent_text);
    linkify(text)
        .into_iter()
        .map(|p| match p.url {
            Some(url) => Span::new(p.text).color(link).underline(true).link(url),
            None => Span::new(p.text),
        })
        .collect()
}

impl State {
    fn buffer(&self) -> &cosmic_text::Buffer {
        self.paragraph.buffer()
    }

    /// The lines' starts in `text` (the buffer splits at line ends and keeps
    /// them out of its lines).
    fn index(&mut self, text: &str) {
        let mut starts = Vec::new();
        let mut at = 0;
        for line in &self.paragraph.buffer().lines {
            starts.push(at);
            at += line.text().len();
            let rest = &text[at.min(text.len())..];
            at += if rest.starts_with("\r\n") {
                2
            } else {
                rest.chars().next().map_or(0, char::len_utf8)
            };
        }
        self.starts = starts;
    }

    fn cursor(&self, at: usize) -> cosmic_text::Cursor {
        let line = self.starts.partition_point(|s| *s <= at).saturating_sub(1);
        let len = self.buffer().lines.get(line).map_or(0, |l| l.text().len());
        let start = self.starts.get(line).copied().unwrap_or(0);
        cosmic_text::Cursor::new(line, at.saturating_sub(start).min(len))
    }

    /// The boxes `range` is drawn in (relative to the paragraph's top left).
    fn rects(&self, range: Range<usize>) -> Vec<Rectangle> {
        let (a, b) = (self.cursor(range.start), self.cursor(range.end));
        let mut out = Vec::new();
        for run in self.buffer().layout_runs() {
            if run.line_i < a.line || run.line_i > b.line {
                continue;
            }
            if let Some((x, w)) = run.highlight(a, b)
                && w > 0.0
            {
                out.push(Rectangle::new(
                    Point::new(x, run.line_top),
                    Size::new(w, run.line_height),
                ));
            }
        }
        out
    }

    /// Where `range` is drawn, top to bottom (from the paragraph's top).
    pub fn span_y(&self, range: Range<usize>) -> Option<(f32, f32)> {
        let r = self.rects(range);
        let top = r.iter().map(|r| r.y).reduce(f32::min)?;
        let bottom = r.iter().map(|r| r.y + r.height).reduce(f32::max)?;
        Some((top, bottom))
    }

    /// The text offset under a point of the paragraph (above it: the start;
    /// below it: the end).
    fn offset_at(&self, p: Point, len: usize) -> usize {
        if p.y < 0.0 {
            return 0;
        }
        match self.buffer().hit(p.x.max(0.0), p.y) {
            Some(c) => (self.starts.get(c.line).copied().unwrap_or(0) + c.index).min(len),
            None => len,
        }
    }
}

impl<M> Plain<'_, M> {
    fn text_of(&self, limits: Size) -> text::Text<(), Font> {
        text::Text {
            content: (),
            bounds: limits,
            size: Pixels(self.size),
            line_height: LineHeight::Absolute(Pixels(self.line_height)),
            font: ewe::iced::Font::default(),
            align_x: text::Alignment::Default,
            align_y: alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::WordOrGlyph,
        }
    }
}

impl<M> Widget<M, ewe::Theme, ewe::Renderer> for Plain<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &ewe::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let font = renderer.default_font();
        layout::sized(limits, Length::Fill, Length::Shrink, |limits| {
            let bounds = limits.max();
            let mut t = self.text_of(bounds);
            t.font = font;
            if state.text != self.text || state.spans.is_empty() {
                state.text = self.text.to_string();
                state.spans = spans(self.text);
                state.paragraph = Para::with_spans(t.with_content(state.spans.as_slice()));
                state.index(self.text);
            } else {
                match state.paragraph.compare(t) {
                    text::Difference::None => {}
                    text::Difference::Bounds => {
                        state.paragraph.resize(bounds);
                    }
                    text::Difference::Shape => {
                        state.paragraph = Para::with_spans(t.with_content(state.spans.as_slice()));
                        state.index(self.text);
                    }
                }
            }
            state.paragraph.min_bounds()
        })
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut ewe::Renderer,
        theme: &ewe::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let b = layout.bounds();
        if !b.intersects(viewport) {
            return;
        }
        let state = tree.state.downcast_ref::<State>();
        let t = theme.tokens();
        let c = &t.color;
        let at = Vector::new(b.x, b.y);
        let quad = |r: &mut ewe::Renderer,
                    rect: Rectangle,
                    fill: ewe::theme::Rgba,
                    ring: Option<ewe::theme::Rgba>| {
            // a ring goes around the word, not over its letters
            let out = if ring.is_some() {
                t.shape.border_2
            } else {
                0.0
            };
            let q = Rectangle::new(
                Point::new(rect.x + at.x - out, rect.y + at.y - out),
                Size::new(rect.width + 2.0 * out, rect.height + 2.0 * out),
            );
            if q.intersects(viewport) {
                r.fill_quad(
                    renderer::Quad {
                        bounds: q,
                        border: match ring {
                            Some(colour) => Border {
                                color: ewe::theme::color(colour),
                                width: t.shape.border_2,
                                radius: t.shape.slight.into(),
                            },
                            None => Border {
                                radius: t.shape.slight.into(),
                                ..Border::default()
                            },
                        },
                        ..Default::default()
                    },
                    Background::Color(ewe::theme::color(fill)),
                );
            }
        };
        if let Some((s, e)) = self.selection {
            for r in state.rects(s..e) {
                quad(renderer, r, c.accent_subtle, None);
            }
        }
        for (i, m) in self.marks.iter().enumerate() {
            let ring = (self.current == Some(i)).then_some(c.warning);
            for r in state.rects(m.clone()) {
                quad(renderer, r, c.warning_subtle, ring);
            }
        }
        // the links' underline (iced's rich text draws it the same way)
        let base = Vector::new(0.0, self.size + (self.line_height - self.size) / 2.0);
        for (i, s) in state.spans.iter().enumerate() {
            if !s.underline {
                continue;
            }
            let colour = s.color.unwrap_or(ewe::theme::color(c.text_primary));
            for r in state.paragraph.span_bounds(i) {
                let y = r.y + base.y - self.size * 0.08;
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle::new(
                            Point::new(b.x + r.x, b.y + y),
                            Size::new(r.width, t.shape.border_1),
                        ),
                        ..Default::default()
                    },
                    colour,
                );
            }
        }
        renderer.fill_paragraph(
            &state.paragraph,
            b.position(),
            ewe::theme::color(c.text_primary),
            *viewport,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &ewe::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let b = layout.bounds();
        let len = self.text.len();
        let local = if state.press.is_some() {
            cursor.land()
        } else {
            cursor
        }
        .position()
        .map(|p| Point::new(p.x - b.x, p.y - b.y));
        let hovered = cursor.position_over(b).and_then(|p| {
            let i = state.paragraph.hit_span(Point::new(p.x - b.x, p.y - b.y))?;
            state.spans.get(i)?.link.is_some().then_some(i)
        });
        if hovered != state.hovered {
            state.hovered = hovered;
            shell.request_redraw();
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(p) = cursor.position_over(b) else {
                    return;
                };
                let lp = Point::new(p.x - b.x, p.y - b.y);
                let click = mouse::Click::new(p, mouse::Button::Left, state.last_click);
                state.last_click = Some(click);
                let clicks = match click.kind() {
                    mouse::click::Kind::Single => 1,
                    mouse::click::Kind::Double => 2,
                    mouse::click::Kind::Triple => 3,
                };
                let off = state.offset_at(lp, len);
                state.last_drag = Some(off);
                if state.shift {
                    state.press = Some(Press {
                        at: lp,
                        link: None,
                        selecting: true,
                    });
                    shell.publish((self.on_select)(PlainOp::Extend(off)));
                } else if hovered.is_some() && clicks == 1 {
                    state.press = Some(Press {
                        at: lp,
                        link: hovered,
                        selecting: false,
                    });
                } else {
                    state.press = Some(Press {
                        at: lp,
                        link: None,
                        selecting: true,
                    });
                    shell.publish((self.on_select)(PlainOp::Start(off, clicks)));
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let (Some(mut press), Some(p)) = (state.press, local) else {
                    return;
                };
                if press.link.is_some() && !press.selecting {
                    if press.at.distance(p) < DRAG_SLOP {
                        return;
                    }
                    press.selecting = true;
                    state.press = Some(press);
                    let from = state.offset_at(press.at, len);
                    shell.publish((self.on_select)(PlainOp::Start(from, 1)));
                }
                let p = Point::new(p.x.clamp(0.0, b.width), p.y.min(b.height + 1.0));
                let off = state.offset_at(p, len);
                if state.last_drag != Some(off) {
                    state.last_drag = Some(off);
                    shell.publish((self.on_select)(PlainOp::Drag(off)));
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(press) = state.press.take() {
                    if let (Some(i), false) = (press.link, press.selecting)
                        && let Some(url) = state.spans.get(i).and_then(|s| s.link.clone())
                    {
                        shell.publish((self.on_link)(url));
                    }
                    shell.capture_event();
                }
            }
            Event::Keyboard(ewe::iced::keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &ewe::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        if state.hovered.is_some() {
            mouse::Interaction::Pointer
        } else if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &ewe::Renderer,
        operation: &mut dyn Operation,
    ) {
        let b = layout.bounds();
        operation.text(None, b, self.text);
        operation.custom(Some(&self.id), b, tree.state.downcast_mut::<State>());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_up_to_the_limit_is_shown_whole() {
        assert_eq!(shown("short"), ("short", false));
        let full = "a".repeat(SHOWN_TEXT);
        assert_eq!(shown(&full), (full.as_str(), false));
    }

    #[test]
    fn a_longer_text_is_cut_after_a_line_near_the_limit() {
        let line = "a line of a very long letter, as plain as it gets\n";
        let text = line.repeat(10 * 1024 * 1024 / line.len());
        let (cut, more) = shown(&text);
        assert!(more);
        assert!(cut.len() <= SHOWN_TEXT, "{}", cut.len());
        assert!(cut.len() > SHOWN_TEXT - line.len(), "{}", cut.len());
        assert!(cut.ends_with('\n'));
        assert!(text.starts_with(cut));
    }

    #[test]
    fn a_text_with_no_line_end_near_the_limit_is_cut_between_letters() {
        // three bytes a letter: the limit falls inside one
        let text = "ქ".repeat(SHOWN_TEXT);
        let (cut, more) = shown(&text);
        assert!(more);
        assert!(cut.len() <= SHOWN_TEXT && cut.len() > SHOWN_TEXT - 3);
        assert!(cut.chars().all(|c| c == 'ქ'));
        // a line's end far before the limit is not looked for
        let text = format!("first\n{}", "b".repeat(2 * SHOWN_TEXT));
        assert_eq!(shown(&text).0.len(), SHOWN_TEXT);
    }
}
