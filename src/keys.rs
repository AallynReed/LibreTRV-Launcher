//! The keyboard's way to what the mouse presses: Tab goes from one to the next, a ring shows where
//! it is, and Enter or the space bar presses it.

use iced::advanced::widget::operation::{Focusable, Outcome, Scrollable, focusable, scope};
use iced::advanced::widget::{Id, Operation, Tree, Widget, operate, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, layout, mouse, overlay, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::operation::AbsoluteOffset;
use iced::{Color, Element, Event, Length, Rectangle, Renderer, Size, Task, Theme, Vector};

use crate::look;

/// How far the ring is from what it is around, and how wide it is.
const RING: f32 = 3.0;

/// `content`, which a click presses, within the keyboard's reach while it is `on`.
pub fn reach<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    on: bool,
) -> Element<'a, Message> {
    Element::new(Reach { content: content.into(), id: None, on, whole: false })
}

/// [`reach`] for what the keyboard is sent to by its `id`.
pub fn reach_as<'a, Message: 'a>(
    id: Id,
    content: impl Into<Element<'a, Message>>,
    on: bool,
) -> Element<'a, Message> {
    Element::new(Reach { content: content.into(), id: Some(id), on, whole: false })
}

/// [`reach`] for what fills its part of the window: the ring is inside it.
pub fn reach_whole<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Reach { content: content.into(), id: None, on: true, whole: true })
}

struct Reach<'a, Message> {
    content: Element<'a, Message>,
    id: Option<Id>,
    on: bool,
    whole: bool,
}

#[derive(Default)]
struct State {
    focused: bool,
}

impl Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Reach<'_, Message> {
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
        if !self.on {
            tree.state.downcast_mut::<State>().focused = false;
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if self.on {
            operation.focusable(
                self.id.as_ref(),
                layout.bounds(),
                tree.state.downcast_mut::<State>(),
            );
        }
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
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
        let state = tree.state.downcast_mut::<State>();
        let mut pass = |event: &Event, cursor, shell: &mut Shell<'_, Message>| {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        };
        match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter | Named::Space),
                repeat,
                ..
            }) if state.focused => {
                if !repeat {
                    let there = mouse::Cursor::Available(layout.bounds().center());
                    let button = mouse::Button::Left;
                    let click =
                        [mouse::Event::ButtonPressed(button), mouse::Event::ButtonReleased(button)];
                    // Each with a shell of its own: a widget ignores what was captured before.
                    let mut said = Vec::new();
                    for event in click {
                        pass(&Event::Mouse(event), there, &mut Shell::new(&mut said));
                    }
                    said.into_iter().for_each(|message| shell.publish(message));
                    shell.request_redraw();
                }
                shell.capture_event();
            }
            _ => {
                if state.focused && matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_))) {
                    state.focused = false;
                    shell.request_redraw();
                }
                pass(event, cursor, shell);
            }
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
        let content = self.content.as_widget();
        content.draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
        if tree.state.downcast_ref::<State>().focused {
            let bounds = layout.bounds();
            let (ring, under) = look::ring(theme);
            let mut around = |bounds, border| {
                let quad = renderer::Quad { bounds, border, ..renderer::Quad::default() };
                renderer.fill_quad(quad, Color::TRANSPARENT);
            };
            if self.whole {
                // Over a picture the ring needs an edge of its own to be seen.
                around(bounds.shrink(2.0 * RING), under);
                around(bounds.shrink(3.0 * RING), ring);
            } else {
                around(bounds.expand(RING), ring);
            }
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
        let content = self.content.as_widget();
        content.mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let content = self.content.as_widget_mut();
        content.overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

/// The part of the window that Tab stays in while it lies over the rest.
pub const OVER: &str = "over";

/// Moves the keyboard to the next thing, or the one before it when `back`, inside [`OVER`] when
/// something lies `over` the window.
pub fn step<T: Send + 'static>(back: bool, over: bool) -> Task<T> {
    let moved = match (back, over) {
        (false, false) => operate(focusable::focus_next()),
        (true, false) => operate(focusable::focus_previous()),
        (false, true) => operate(scope(Id::new(OVER), focusable::focus_next())),
        (true, true) => operate(scope(Id::new(OVER), focusable::focus_previous())),
    };
    moved.chain(operate(Reveal::default()))
}

/// Scrolls to what has the keyboard, and to what belongs to it above and below.
pub fn show<T: Send + 'static>() -> Task<T> {
    operate(Reveal { above: 140.0, below: 260.0, ..Reveal::default() })
}

/// Takes the keyboard off whatever has it.
pub fn let_go<T: Send + 'static>() -> Task<T> {
    operate(focusable::unfocus())
}

/// Scrolls the list around what has the keyboard until that is seen.
#[derive(Default)]
struct Reveal {
    /// How much is to be seen above and below it; above goes first.
    above: f32,
    below: f32,
    /// The lists around where the look is, by their number, with the part of each that is seen.
    around: Vec<Option<(usize, Rectangle)>>,
    next: Option<(usize, Rectangle)>,
    lists: usize,
    found: Option<(usize, AbsoluteOffset)>,
}

impl<T: 'static> Operation<T> for Reveal {
    fn traverse(&mut self, each: &mut dyn FnMut(&mut dyn Operation<T>)) {
        self.around.push(self.next.take());
        each(self);
        self.around.pop();
    }

    fn scrollable(
        &mut self,
        _: Option<&Id>,
        bounds: Rectangle,
        _: Rectangle,
        translation: Vector,
        _: &mut dyn Scrollable,
    ) {
        self.next = Some((self.lists, bounds + translation));
        self.lists += 1;
    }

    fn focusable(&mut self, _: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        let list = self.around.iter().rev().flatten().next();
        if let Some(&(list, seen)) = list.filter(|_| state.is_focused()) {
            let bounds = bounds.expand(2.0 * RING);
            let by = |start: f32, end: f32, from: f32, to: f32| {
                if start < from { start - from } else { (end - to).max(0.0) }
            };
            let (top, bottom) = (bounds.y, bounds.y + bounds.height);
            let x = by(bounds.x, bounds.x + bounds.width, seen.x, seen.x + seen.width);
            let mut y = by(top, bottom, seen.y, seen.y + seen.height);
            if y >= 0.0 {
                let more = bottom + self.below - (seen.y + seen.height);
                y = y.max(more.min(top - self.above - seen.y));
            }
            self.found = Some((list, AbsoluteOffset { x, y }));
        }
    }

    fn finish(&self) -> Outcome<T> {
        match self.found {
            Some((list, by)) if by != AbsoluteOffset::default() => {
                Outcome::Chain(Box::new(ScrollBy { list, by, passed: 0 }))
            }
            _ => Outcome::None,
        }
    }
}

struct ScrollBy {
    list: usize,
    by: AbsoluteOffset,
    passed: usize,
}

impl<T> Operation<T> for ScrollBy {
    fn traverse(&mut self, each: &mut dyn FnMut(&mut dyn Operation<T>)) {
        each(self);
    }

    fn scrollable(
        &mut self,
        _: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        _: Vector,
        state: &mut dyn Scrollable,
    ) {
        if self.passed == self.list {
            state.scroll_by(self.by, bounds, content);
        }
        self.passed += 1;
    }
}

#[cfg(test)]
pub mod tests {
    use iced::Pixels;
    use iced::advanced::clipboard;
    use iced::futures::executor::block_on;
    use iced::widget::{Column, button, column, container, scrollable, space, stack, text};
    use iced_test::core::renderer::Headless;
    use iced_test::runtime::user_interface::{Cache, State, UserInterface};

    use super::*;
    use crate::settings::Shade;
    use crate::texts;

    /// A window without a screen that takes keys.
    pub struct Window<'a, Message> {
        ui: UserInterface<'a, Message, Theme, Renderer>,
        renderer: Renderer,
        size: Size,
        next: bool,
        pub messages: Vec<Message>,
    }

    impl<'a, Message> Window<'a, Message> {
        pub fn new(content: impl Into<Element<'a, Message>>, size: Size) -> Self {
            let renderer = <Renderer as Headless>::new(look::FONT, Pixels(16.0), None);
            let mut renderer = block_on(renderer).unwrap();
            let ui = UserInterface::build(content, size, Cache::default(), &mut renderer);
            Self { ui, renderer, size, next: false, messages: Vec::new() }
        }

        fn operate(&mut self, operation: impl Operation + 'static) {
            let mut next: Option<Box<dyn Operation>> = Some(Box::new(operation));
            while let Some(mut operation) = next.take() {
                self.ui.operate(&self.renderer, operation.as_mut());
                if let Outcome::Chain(more) = operation.finish() {
                    next = Some(more);
                }
            }
        }

        pub fn tab(&mut self, over: bool) {
            if over {
                self.operate(scope(Id::new(OVER), focusable::focus_next::<()>()));
            } else {
                self.operate(focusable::focus_next::<()>());
            }
            self.operate(Reveal::default());
        }

        /// Gives the keyboard to what has this id and scrolls there; whether there is one.
        pub fn show(&mut self, id: &str) -> bool {
            self.operate(focusable::unfocus::<()>());
            self.operate(focusable::focus::<()>(Id::from(id.to_owned())));
            self.operate(Reveal { above: 140.0, below: 260.0, ..Reveal::default() });
            self.at().is_some()
        }

        /// Scrolls the list with this id to its end.
        pub fn end(&mut self, id: &'static str) {
            use iced::advanced::widget::operation::scrollable::{RelativeOffset, snap_to};
            let end = RelativeOffset { x: None, y: Some(1.0) };
            self.operate(snap_to::<()>(Id::new(id), end));
        }

        /// Whether some widget took the key.
        pub fn tap(&mut self, key: Named) -> bool {
            let events: Vec<Event> = iced_test::simulator::tap_key(key, None).collect();
            let (_, statuses) = self.ui.update(
                &events,
                mouse::Cursor::Unavailable,
                &mut self.renderer,
                &mut clipboard::Null,
                &mut self.messages,
            );
            statuses[0] == iced::event::Status::Captured
        }

        /// How many stops Tab makes until it is back at the first.
        pub fn stops(&mut self, over: bool) -> usize {
            self.operate(focusable::unfocus::<()>());
            let mut stops = 0;
            loop {
                self.tab(over);
                let now = self.at();
                if now.is_none_or(|(at, _)| at < stops) {
                    return stops;
                }
                stops += 1;
                assert!(stops < 500);
            }
        }

        /// The number of what has the keyboard, of those that it can reach, and how many they are.
        fn at(&mut self) -> Option<(usize, usize)> {
            let mut count = focusable::count();
            self.ui.operate(
                &self.renderer,
                &mut iced::advanced::widget::operation::black_box(&mut count),
            );
            match count.finish() {
                Outcome::Some(count) => count.focused.map(|at| (at, count.total)),
                _ => None,
            }
        }

        pub fn picture(&mut self, theme: &Theme) -> Vec<u8> {
            let now =
                Event::Window(iced::window::Event::RedrawRequested(std::time::Instant::now()));
            let cursor = mouse::Cursor::Unavailable;
            let (state, _) = self.ui.update(
                &[now],
                cursor,
                &mut self.renderer,
                &mut clipboard::Null,
                &mut self.messages,
            );
            self.next = matches!(
                state,
                State::Updated { redraw_request: iced::window::RedrawRequest::At(_), .. }
            );
            let ink = iced::theme::Base::base(theme);
            let style = renderer::Style { text_color: ink.text_color };
            self.ui.draw(&mut self.renderer, theme, &style, cursor);
            let size = Size::new(self.size.width as u32, self.size.height as u32);
            self.renderer.screenshot(size, 1.0, ink.background_color)
        }

        /// Whether the last picture asked for another one after it.
        pub fn next_frame(&self) -> bool {
            self.next
        }

        /// Draws the window to `name` in the folder that `TRV_PICTURES` names.
        pub fn save(&mut self, theme: &Theme, name: &str) {
            let Some(folder) = std::env::var_os("TRV_PICTURES") else { return };
            let picture = self.picture(theme);
            let (width, height) = (self.size.width as u32, self.size.height as u32);
            let file = std::path::Path::new(&folder).join(format!("{name}.png"));
            image::save_buffer(file, &picture, width, height, image::ColorType::Rgba8).unwrap();
        }
    }

    /// Calls `draw` for each window worth looking at: the smallest one and one with the largest
    /// text, dark and light in English, and the tightest one in every other language.
    pub fn each_look(mut draw: impl FnMut(Shade, Size, &str)) {
        let (least, large) = (Size::new(820.0, 580.0), Size::new(820.0, 512.0));
        for (shade, word) in [(Shade::Dark, "dark"), (Shade::Light, "light")] {
            draw(shade, least, &format!("{word}-least"));
            draw(shade, large, &format!("{word}-large-text"));
        }
        if std::env::var_os("TRV_PICTURES").is_none() {
            return;
        }
        for language in texts::ALL.into_iter().filter(|one| *one != texts::Language::English) {
            texts::speak(language);
            draw(Shade::Dark, large, serde_json::to_value(language).unwrap().as_str().unwrap());
        }
        texts::speak(texts::Language::English);
    }

    fn press<'a>(number: usize, on: bool) -> Element<'a, usize> {
        let button = button(text(number)).height(40).on_press_maybe(on.then_some(number));
        reach(button, on)
    }

    #[test]
    fn the_keyboard_presses_what_it_reaches() {
        let content = column![press(1, true), press(2, false), press(3, true)];
        let mut window = Window::new(content, Size::new(200.0, 200.0));
        assert!(!window.tap(Named::Enter), "nothing is reached yet");
        window.tab(false);
        assert!(window.tap(Named::Enter));
        window.tab(false);
        assert!(window.tap(Named::Space));
        assert_eq!(window.messages, [1, 3]);
        assert_eq!(window.stops(false), 2);
    }

    #[test]
    fn tab_stays_in_what_lies_over_the_rest() {
        let over = container(column![press(3, true), press(4, true)]).id(OVER);
        let mut window =
            Window::new(stack![column![press(1, true)].height(200), over], Size::new(200.0, 200.0));
        for _ in 0..4 {
            window.tab(true);
            window.tap(Named::Enter);
        }
        // After the last one it leaves, and then begins again.
        assert_eq!(window.messages, [3, 4, 3]);
    }

    #[test]
    fn a_list_scrolls_to_what_tab_reaches() {
        let theme = look::theme(&look::DARK);
        let list = || {
            let rows = Column::with_children((0..20).map(|number| press(number, true)));
            column![space().height(20), scrollable(rows).height(200)]
        };
        let mut window = Window::new(list(), Size::new(200.0, 300.0));
        for _ in 0..12 {
            window.tab(false);
        }
        // A click where the twelfth row is after scrolling presses it, so it is in the list.
        let bottom = mouse::Cursor::Available(iced::Point::new(10.0, 200.0));
        let _ = window.picture(&theme);
        for event in iced_test::simulator::click() {
            let _ = window.ui.update(
                &[event],
                bottom,
                &mut window.renderer,
                &mut clipboard::Null,
                &mut window.messages,
            );
        }
        assert_eq!(window.messages, [11]);
    }
}
