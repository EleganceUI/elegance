//! Shared fixtures for `elg-ui` integration tests, built on the public [`elg_test`] helpers.
#![allow(dead_code, unused_imports)]

use elg_geometry::Rect;
use elg_paint::Color;
use elg_platform::{Key, Modifiers, PointerButton};
use elg_reactive::State;
use elg_test::{TestWindow, TestWindowOptions};
use elg_ui::{
    Button, EnvironmentValues, EventExt, EventHandler, EventResult, IntoLabel, IntoView, KeyEvent,
    KeyKind, LayoutExt, OverlayExt, PointerKind, Rectangle, ShapeExt, View, ZStack,
};
use std::cell::{Cell, RefCell};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

pub use elg_test::TestClock as Clock;

/// Thin wrapper around [`TestWindow`] providing `elg-ui`'s historical raw test constructors and
/// unstepped input shorthands so existing unit tests control effect flushing and layout explicitly.
pub struct Window(pub TestWindow);

impl Deref for Window {
    type Target = TestWindow;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Window {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

fn white() -> Color {
    Color::new(1.0, 1.0, 1.0, 1.0)
}

pub fn black() -> Color {
    Color::new(0.0, 0.0, 0.0, 1.0)
}

/// A black square, to give handlers something to be hit on.
pub fn square() -> View {
    Rectangle.fill(black()).into_view()
}

/// A 20 by 20 square, which is what a focus stop is made of.
pub fn small_square() -> View {
    Rectangle.fill(black()).frame(20.0, 20.0).into_view()
}

/// A button that opens and closes `menu`.
pub fn menu_button(title: impl IntoLabel, menu: impl Fn() -> View + 'static) -> View {
    let open = State::new(false);

    Button::new(title, move || open.toggle()).menu(open, menu)
}

impl Window {
    /// The view at (25, 25), 50 by 50, over a view that hears nothing.
    pub fn new(view: impl IntoView) -> Self {
        let content = ZStack::new()
            .child(Rectangle.fill(white()))
            .child(view.into_view().frame(50.0, 50.0));

        Self::fill(content)
    }

    /// The view in the top left corner, 50 by 50, over a view that hears nothing.
    pub fn top_leading(view: impl IntoView) -> Self {
        let content = ZStack::new()
            .alignment(elg_geometry::Alignment::TOP_LEADING)
            .child(Rectangle.fill(white()))
            .child(view.into_view().frame(50.0, 50.0));

        Self::fill(content)
    }

    /// `view` as the window's content, laid out from its top left corner in 100 by 100 points.
    pub fn fill(view: impl IntoView) -> Self {
        Self::sized(view, 100.0, 100.0)
    }

    pub fn sized(view: impl IntoView, width: f32, height: f32) -> Self {
        let options = TestWindowOptions::raw(width, height).fonts(test_fonts());

        Self(TestWindow::with_options(view, options))
    }

    /// Where what opened last in the floating layer of the window is.
    pub fn floats_at(&self) -> Rect {
        self.0.floats_at().expect("a floating panel is open")
    }

    /// Where the first shape of this size is.
    pub fn shape_of(&self, width: f32, height: f32) -> Option<Rect> {
        let mut left = vec![self.root];

        while let Some(id) = left.pop() {
            if self.tree.name(id) == Some("Shape")
                && let Some(frame) = self.tree.frame(id)
                && frame.width == width
                && frame.height == height
            {
                return Some(frame);
            }

            left.extend(self.tree.children(id).into_iter().rev());
        }

        None
    }

    pub fn button(&mut self, kind: PointerKind, x: f32, y: f32, button: PointerButton, count: u32) {
        self.0
            .pointer_button(kind, x, y, button, count, Modifiers::default());
    }

    pub fn down(&mut self, x: f32, y: f32) {
        self.0.pointer_down(x, y);
    }

    pub fn up(&mut self, x: f32, y: f32) {
        self.0.pointer_up(x, y);
    }

    /// Moves the pointer there and presses and releases the left button without flushing effects.
    pub fn click(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
    }

    /// Flushes effects, releases disabled handlers, and flushes again, without relayout.
    pub fn frame(&mut self) {
        self.0.flush();
    }

    /// A key going down and up without flushing effects.
    pub fn press(&mut self, key: Key) {
        self.press_with(key, Modifiers::default());
    }

    pub fn press_with(&mut self, key: Key, modifiers: Modifiers) {
        for kind in [KeyKind::Down, KeyKind::Up] {
            let mut event = KeyEvent::new(kind, key);

            event.modifiers = modifiers;
            self.0.key_event(event);
        }
    }
}

/// A focus stop that logs its name when it gets focus, and counts how often it is asked whether it
/// can take it.
pub struct Stop {
    name: &'static str,
    log: Rc<RefCell<Vec<String>>>,
    asked: Rc<Cell<u32>>,
}

impl EventHandler for Stop {
    fn focusable(&self) -> bool {
        self.asked.set(self.asked.get() + 1);

        true
    }

    fn focus(&mut self, focused: bool) -> EventResult {
        self.log
            .borrow_mut()
            .push(format!("{}{}", if focused { "+" } else { "-" }, self.name));

        EventResult::NONE
    }
}

pub struct Stops {
    pub log: Rc<RefCell<Vec<String>>>,
    pub asked: Rc<Cell<u32>>,
}

impl Stops {
    pub fn new() -> Self {
        Self {
            log: Rc::default(),
            asked: Rc::default(),
        }
    }

    pub fn stop(&self, name: &'static str) -> View {
        let (log, asked) = (self.log.clone(), self.asked.clone());

        small_square().with_handler(move || Stop {
            name,
            log: log.clone(),
            asked: asked.clone(),
        })
    }

    pub fn log(&self) -> Vec<String> {
        self.log.borrow().clone()
    }
}

/// The fonts the checked-in test files make: Noto Sans in regular and bold, as the system font.
pub fn test_fonts() -> elg_ui::Fonts {
    use elg_text::{FontDescription, FontLibrary, Weight};

    const REGULAR: &[u8] =
        include_bytes!("../../../elg-text/tests/data/NotoSans-Regular-golden.ttf");
    const BOLD: &[u8] = include_bytes!("../../../elg-text/tests/data/NotoSans-Bold-golden.ttf");

    let mut library = FontLibrary::new();

    for (data, weight) in [(REGULAR, Weight(400)), (BOLD, Weight(700))] {
        let description = FontDescription {
            family: "Noto Sans".to_owned(),
            weight,
            italic: false,
        };

        library
            .register(data, 0, description)
            .expect("the test font is a font");
    }

    elg_ui::Fonts::with_icons(library, "Noto Sans")
}

/// An environment where text has the test fonts.
pub fn environment_with_fonts() -> EnvironmentValues {
    let mut environment = EnvironmentValues::new();

    environment.set::<elg_ui::FontsKey>(Some(test_fonts()));

    environment
}
