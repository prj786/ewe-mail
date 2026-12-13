//! The paper on screen: a widget as tall as the laid-out document that
//! draws only its painted tiles in view, the find's matches and the
//! selection over them (the tiles are pictures: the marks are see-through so
//! the ink shows), and turns the pointer into the body's [`Event`]s — a link
//! clicked, a press, a drag, a double or triple click, Shift+click — and
//! says which part of the document is in view, so the tiles there are
//! painted and the ones far away can go.
//!
//! The paper is light in both themes (its paper and ink are `neutral-0` and
//! `neutral-900`), so its marks come from the brand scale, the same in both:
//! the find's matches `ewellow-600`, the current one ringed in `ewellow-700`,
//! the selection `ewellow-400` — see-through, over the tiles.

use ewe::iced::advanced::image::{Image, Renderer as _};
use ewe::iced::advanced::layout::{self, Layout};
use ewe::iced::advanced::renderer::Renderer as _;
use ewe::iced::advanced::widget::{Tree, tree};
use ewe::iced::advanced::{Clipboard, Shell, Widget, mouse, renderer};
use ewe::iced::{
    Background, Border, Element, Event as IcedEvent, Length, Point, Rectangle, Size, window,
};

use super::text::Rect;
use super::{Body, MARGIN_CSS, TILE_CSS};

/// How much of a mark's colour covers what is under it: a saturated colour
/// thinly, so the mark reads and its ink stays dark (≈ 6:1 on the mark; a
/// pale colour thickly washes the ink out to ≈ 2.5:1).
const MARK_ALPHA: f32 = 0.35;
/// The selection, lighter than a match.
const SELECT_ALPHA: f32 = 0.3;
/// How far the pointer moves, pressed on a link, before it selects instead.
const DRAG_SLOP: f32 = 4.0;

/// What the paper tells the window (CSS px from the document's top left).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// The pointer moved over the paper (links under it: a pointer cursor).
    Moved(Point),
    Left,
    /// A click on a link (pressed and let go without dragging).
    Click,
    /// A selection step: see [`super::text::SelectOp`].
    Select(super::text::SelectOp),
    /// The part of the document in view: (top, bottom); bottom ≤ top when
    /// none of it is.
    Visible(f32, f32),
}

/// The find's matches to draw on a body.
#[derive(Debug, Clone, Copy, Default)]
pub struct Marks<'a> {
    pub found: &'a [Vec<Rect>],
    /// The match Enter goes to (ringed).
    pub current: Option<usize>,
}

/// The paper of `body` with `marks`; its events through `on`.
pub fn view<'a, M: 'a>(
    body: &'a Body,
    marks: Marks<'a>,
    on: impl Fn(Event) -> M + 'a,
) -> Element<'a, M, ewe::Theme, ewe::Renderer> {
    Element::new(Paper {
        body,
        marks,
        on: Box::new(on),
    })
}

struct Paper<'a, M> {
    body: &'a Body,
    marks: Marks<'a>,
    on: Box<dyn Fn(Event) -> M + 'a>,
}

#[derive(Default)]
struct State {
    /// The press in progress: where, on a link, selecting yet.
    press: Option<Press>,
    last_click: Option<mouse::Click>,
    last_drag: Option<Point>,
    over: bool,
    /// Shift is held (a press extends the selection).
    shift: bool,
}

#[derive(Clone, Copy)]
struct Press {
    at: Point,
    link: bool,
    selecting: bool,
}

/// The tiles a view range keeps (with the margin), as the painter numbers
/// them: what [`Event::Visible`] must say again only when it changes.
fn span(v: Option<(f32, f32)>) -> Option<(i64, i64)> {
    match v {
        Some((t, b)) if b > t => Some((
            ((t - MARGIN_CSS) / TILE_CSS).floor() as i64,
            ((b + MARGIN_CSS) / TILE_CSS).floor() as i64,
        )),
        Some(_) => None,
        None => Some((-1, -1)),
    }
}

impl<M> Paper<'_, M> {
    fn width(&self) -> f32 {
        self.body.width.max(1.0)
    }

    fn height(&self) -> f32 {
        self.body.css_height.max(1.0)
    }

    fn link_at(&self, p: Point) -> bool {
        super::engine::link_at(&self.body.links, p.x, p.y).is_some()
    }
}

impl<M> Widget<M, ewe::Theme, ewe::Renderer> for Paper<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.width()), Length::Fixed(self.height()))
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &ewe::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(
            Length::Fixed(self.width()),
            Length::Fixed(self.height()),
            Size::new(self.width(), self.height()),
        ))
    }

    fn draw(
        &self,
        _tree: &Tree,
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
        for s in &self.body.tiles {
            let r = Rectangle {
                x: b.x,
                y: b.y + s.top,
                width: b.width,
                height: s.height,
            };
            if let Some(h) = &s.image
                && r.intersects(viewport)
            {
                renderer.draw_image(Image::new(h.clone()).snap(true), r, r);
            }
        }
        let t = theme.tokens();
        let c = &t.color;
        let fill = |r: &mut ewe::Renderer,
                    rect: &Rect,
                    colour: ewe::theme::Rgba,
                    alpha: f32,
                    ring: bool| {
            // a ring goes around the word, not over its letters
            let out = if ring { t.shape.border_2 } else { 0.0 };
            let q = Rectangle {
                x: b.x + rect.x - out,
                y: b.y + rect.y - out,
                width: rect.w + 2.0 * out,
                height: rect.h + 2.0 * out,
            };
            if !q.intersects(viewport) {
                return;
            }
            r.fill_quad(
                renderer::Quad {
                    bounds: q,
                    border: if ring {
                        Border {
                            color: ewe::theme::color(c.ewellow_700),
                            width: t.shape.border_2,
                            radius: t.shape.slight.into(),
                        }
                    } else {
                        Border::default()
                    },
                    ..Default::default()
                },
                Background::Color(ewe::theme::color(colour.with_alpha(alpha))),
            );
        };
        if self.marks.found.is_empty() && self.body.selection.is_empty() {
            return;
        }
        // a layer of their own: within one layer iced draws quads before
        // images, so the marks would be under the tiles
        let Some(clip) = b.intersection(viewport) else {
            return;
        };
        renderer.with_layer(clip, |renderer| {
            for (i, m) in self.marks.found.iter().enumerate() {
                let ring = self.marks.current == Some(i);
                for rect in m {
                    fill(renderer, rect, c.ewellow_600, MARK_ALPHA, ring);
                }
            }
            for rect in &self.body.selection {
                fill(renderer, rect, c.ewellow_400, SELECT_ALPHA, false);
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &IcedEvent,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &ewe::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let b = layout.bounds();

        // what is in view (said again only when the tiles it keeps change)
        let top = (viewport.y - b.y).max(0.0);
        let bottom = (viewport.y + viewport.height - b.y).min(self.height());
        if span(Some((top, bottom))) != span(self.body.visible) {
            shell.publish((self.on)(Event::Visible(top, bottom)));
        }
        if matches!(event, IcedEvent::Window(window::Event::RedrawRequested(_))) {
            return;
        }

        // a drag goes on past the conversation's edges (the scroll hands a
        // levitating cursor out there)
        let at = if state.press.is_some() {
            cursor.land()
        } else {
            cursor
        }
        .position()
        .map(|p| Point::new(p.x - b.x, p.y - b.y));
        match event {
            IcedEvent::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(p) = cursor.position_over(b) else {
                    return;
                };
                let local = Point::new(p.x - b.x, p.y - b.y);
                let click = mouse::Click::new(p, mouse::Button::Left, state.last_click);
                state.last_click = Some(click);
                let link = self.link_at(local);
                let clicks = match click.kind() {
                    mouse::click::Kind::Single => 1,
                    mouse::click::Kind::Double => 2,
                    mouse::click::Kind::Triple => 3,
                };
                state.last_drag = Some(local);
                if state.shift {
                    state.press = Some(Press {
                        at: local,
                        link: false,
                        selecting: true,
                    });
                    shell.publish((self.on)(Event::Select(super::text::SelectOp::Extend(
                        local.x, local.y,
                    ))));
                } else if link && clicks == 1 {
                    state.press = Some(Press {
                        at: local,
                        link: true,
                        selecting: false,
                    });
                } else {
                    state.press = Some(Press {
                        at: local,
                        link: false,
                        selecting: true,
                    });
                    shell.publish((self.on)(Event::Select(super::text::SelectOp::Start(
                        local.x, local.y, clicks,
                    ))));
                }
                shell.capture_event();
            }
            IcedEvent::Mouse(mouse::Event::CursorMoved { .. }) => {
                let Some(p) = at else { return };
                if let Some(mut press) = state.press {
                    if press.link && !press.selecting {
                        if press.at.distance(p) < DRAG_SLOP {
                            return;
                        }
                        press.selecting = true;
                        state.press = Some(press);
                        shell.publish((self.on)(Event::Select(super::text::SelectOp::Start(
                            press.at.x, press.at.y, 1,
                        ))));
                    }
                    let p = Point::new(p.x.clamp(0.0, self.width()), p.y.clamp(0.0, self.height()));
                    if state.last_drag.is_none_or(|l| l.distance(p) >= 0.5) {
                        state.last_drag = Some(p);
                        shell.publish((self.on)(Event::Select(super::text::SelectOp::Drag(
                            p.x, p.y,
                        ))));
                    }
                    shell.capture_event();
                    return;
                }
                let over = cursor.is_over(b);
                if over {
                    shell.publish((self.on)(Event::Moved(p)));
                } else if state.over {
                    shell.publish((self.on)(Event::Left));
                }
                state.over = over;
            }
            IcedEvent::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(press) = state.press.take() {
                    if press.link && !press.selecting {
                        shell.publish((self.on)(Event::Click));
                    }
                    shell.capture_event();
                }
            }
            IcedEvent::Mouse(mouse::Event::CursorLeft) => {
                if state.over {
                    state.over = false;
                    shell.publish((self.on)(Event::Left));
                }
            }
            IcedEvent::Keyboard(ewe::iced::keyboard::Event::ModifiersChanged(m)) => {
                state.shift = m.shift();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &ewe::Renderer,
    ) -> mouse::Interaction {
        let b = layout.bounds();
        match cursor.position_over(b) {
            Some(p) if self.link_at(Point::new(p.x - b.x, p.y - b.y)) => {
                mouse::Interaction::Pointer
            }
            Some(_) => mouse::Interaction::Text,
            None => mouse::Interaction::None,
        }
    }
}
