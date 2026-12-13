//! The input box of a chips field (`.ewe-input.ewe-input--chips`): the Text
//! field's box drawn around tags and a bare text input that wrap inside it,
//! growing with them — `surface-sunken`, a `border-strong` outline that is
//! `text-muted` under the pointer and `focus-ring` while the input inside has
//! the keyboard (CSS `:focus-within`). A click on the box that nothing inside
//! took puts the caret in the input. Keys pressed while the input is focused
//! are asked first ([`Chips::on_key`]): the address field's Enter, Tab,
//! Backspace, comma and arrows.
//!
//! libewe draws this box for its own controls (`widget::input::Frame`, crate
//! private) and its Combobox's tags do not wrap: a libewe ask
//! (docs/MAIL-LIBEWE.md).

use ewe::iced::advanced::layout::{self, Layout};
use ewe::iced::advanced::widget::operation::Focusable;
use ewe::iced::advanced::widget::{Id, Operation, Tree, Widget, tree};
use ewe::iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use ewe::iced::{Event, Length, Padding, Point, Rectangle, Size, Vector, keyboard, window};
use ewe::theme::{Theme, bg, outline};

type Renderer = ewe::iced::Renderer;
type Element<'a, M> = ewe::iced::Element<'a, M, Theme, Renderer>;
type KeyFn<'a, M> = Box<dyn Fn(&keyboard::Key, keyboard::Modifiers) -> Option<M> + 'a>;

/// The box. Build with [`chips`].
pub struct Chips<'a, Message> {
    content: Element<'a, Message>,
    min_height: f32,
    padding: Padding,
    on_key: Option<KeyFn<'a, Message>>,
}

/// A chips box around `content` (the tags and the input, wrapped).
pub fn chips<'a, Message>(content: impl Into<Element<'a, Message>>) -> Chips<'a, Message> {
    let t = ewe::theme::tokens();
    let s = &t.size;
    let rim = t.shape.field_border_width;
    Chips {
        content: content.into(),
        min_height: s.control_md,
        // `padding: space-xxs space-xs` inside the 1px outline
        padding: Padding::from([s.space_xxs + rim, s.space_xs + rim]),
        on_key: None,
    }
}

impl<'a, Message> Chips<'a, Message> {
    /// Keys pressed while the input inside has the keyboard; `Some` takes the
    /// key (the input never sees it).
    pub fn on_key(
        mut self,
        f: impl Fn(&keyboard::Key, keyboard::Modifiers) -> Option<Message> + 'a,
    ) -> Self {
        self.on_key = Some(Box::new(f));
        self
    }
}

#[derive(Default)]
struct State {
    focused: bool,
    last: Option<(bool, bool)>,
}

/// Is anything in the visited subtree focused?
struct FocusWithin(bool);

impl Operation for FocusWithin {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        self.0 |= state.is_focused();
    }
}

/// Focus the first text input in the subtree (not a tag's remove button).
#[derive(Default)]
struct FocusFirst {
    text_next: bool,
    done: bool,
}

impl Operation for FocusFirst {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn text_input(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _state: &mut dyn ewe::iced::advanced::widget::operation::TextInput,
    ) {
        self.text_next = true;
    }
    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        if self.text_next && !self.done {
            state.focus();
            self.done = true;
        }
        self.text_next = false;
    }
}

impl<'a, Message: Clone + 'a> Widget<Message, Theme, Renderer> for Chips<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let pad = self.padding;
        let inner = Size::new((width - pad.x()).max(0.0), f32::INFINITY);
        let content = self.content.as_widget_mut().layout(
            &mut tree.children[0],
            renderer,
            &layout::Limits::new(Size::ZERO, inner),
        );
        let height = (content.size().height + pad.y()).max(self.min_height);
        let y = pad.top + ((height - pad.y() - content.size().height) / 2.0).max(0.0);
        layout::Node::with_children(
            Size::new(width, height),
            vec![content.move_to(Point::new(pad.left, y))],
        )
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let inner = layout.children().next().expect("the content's layout");
        let focused = tree.state.downcast_ref::<State>().focused;
        if let (
            true,
            Some(on_key),
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }),
        ) = (focused, &self.on_key, event)
            && let Some(m) = on_key(key, *modifiers)
        {
            shell.publish(m);
            shell.capture_event();
            return;
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            inner,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if !shell.is_event_captured()
            && matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            )
            && cursor.is_over(bounds)
        {
            let mut op = FocusFirst::default();
            self.content
                .as_widget_mut()
                .operate(&mut tree.children[0], inner, renderer, &mut op);
            shell.capture_event();
            shell.request_redraw();
        }
        let mut op = FocusWithin(false);
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], inner, renderer, &mut op);
        let state = tree.state.downcast_mut::<State>();
        if state.focused != op.0 {
            state.focused = op.0;
            shell.request_redraw();
        }
        let status = (cursor.is_over(bounds), state.focused);
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            state.last = Some(status);
        } else if state.last.is_some_and(|s| s != status) {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use ewe::iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let t = theme.tokens();
        let c = &t.color;
        let line = if state.focused {
            c.focus_ring
        } else if cursor.is_over(bounds) {
            c.text_muted
        } else {
            c.border_strong
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: outline(line, t.shape.field_border_width, t.shape.primary),
                ..renderer::Quad::default()
            },
            bg(c.surface_sunken),
        );
        if let Some(inner) = layout.children().next() {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                inner,
                cursor,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if let Some(inner) = layout.children().next() {
            let it = self.content.as_widget().mouse_interaction(
                &tree.children[0],
                inner,
                cursor,
                viewport,
                renderer,
            );
            if it != mouse::Interaction::None {
                return it;
            }
        }
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            if let Some(inner) = layout.children().next() {
                self.content.as_widget_mut().operate(
                    &mut tree.children[0],
                    inner,
                    renderer,
                    operation,
                );
            }
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let inner = layout.children().next()?;
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            inner,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: Clone + 'a> From<Chips<'a, Message>> for Element<'a, Message> {
    fn from(c: Chips<'a, Message>) -> Self {
        Element::new(c)
    }
}

// ── a list under a field ────────────────────────────────────────────────

/// A field with a popup under it (`.addr__menu`: absolutely placed under
/// the field, `space-xs` below, over what follows, never clipped). The popup
/// never takes the keyboard: the caret stays in the field, whose keys move
/// the popup's highlight. Build with [`below`].
pub struct Below<'a, Message> {
    base: Element<'a, Message>,
    popup: Option<Element<'a, Message>>,
    /// From the field's left edge.
    dx: f32,
    gap: f32,
    width: f32,
}

/// `base` with `popup` (when there is one) `gap` under it, `dx` in from its
/// left edge, at most `width` wide.
pub fn below<'a, Message>(
    base: impl Into<Element<'a, Message>>,
    popup: Option<Element<'a, Message>>,
    dx: f32,
    gap: f32,
    width: f32,
) -> Below<'a, Message> {
    Below {
        base: base.into(),
        popup,
        dx,
        gap,
        width,
    }
}

impl<'a, Message: Clone + 'a> Widget<Message, Theme, Renderer> for Below<'a, Message> {
    fn children(&self) -> Vec<Tree> {
        let mut v = vec![Tree::new(&self.base)];
        if let Some(p) = &self.popup {
            v.push(Tree::new(p));
        }
        v
    }

    fn diff(&self, tree: &mut Tree) {
        match &self.popup {
            Some(p) => tree.diff_children(&[&self.base, p]),
            None => tree.diff_children(&[&self.base]),
        }
    }

    fn size(&self) -> Size<Length> {
        self.base.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.base
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.base.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.base.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.base.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.base
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let b = layout.bounds();
        let (first, rest) = tree.children.split_at_mut(1);
        let base = self.base.as_widget_mut().overlay(
            &mut first[0],
            layout,
            renderer,
            viewport,
            translation,
        );
        let popup = match (&mut self.popup, rest.first_mut()) {
            (Some(content), Some(state)) => Some(overlay::Element::new(Box::new(Popup {
                content,
                tree: state,
                position: Point::new(b.x + self.dx, b.y + b.height + self.gap) + translation,
                width: self.width.min((b.width - self.dx).max(0.0)),
            }))),
            _ => None,
        };
        match (base, popup) {
            (None, None) => None,
            (Some(o), None) | (None, Some(o)) => Some(o),
            (Some(a), Some(p)) => Some(overlay::Group::with_children(vec![a, p]).overlay()),
        }
    }
}

impl<'a, Message: Clone + 'a> From<Below<'a, Message>> for Element<'a, Message> {
    fn from(b: Below<'a, Message>) -> Self {
        Element::new(b)
    }
}

struct Popup<'a, 'b, Message> {
    content: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    position: Point,
    width: f32,
}

impl<Message> overlay::Overlay<Message, Theme, Renderer> for Popup<'_, '_, Message> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let room = Size::new(self.width, (bounds.height - self.position.y).max(0.0));
        let node = self.content.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, room),
        );
        node.move_to(self.position)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.content.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &layout.bounds(),
        );
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        self.content.as_widget_mut().update(
            self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );
        // the list keeps the pointer's press from what is under it
        if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_)))
            && cursor.is_over(layout.bounds())
        {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        )
    }
}
