//! A window to put a view in, as the C++ tests of events do: a white 100 by 100 window with the
//! view in it.
#![allow(dead_code)]

use elg_geometry::{Point, ProposedSize, Rect};
use elg_paint::Color;
use elg_platform::{Modifiers, PointerButton};
use elg_ui::{
    ElementId, EnvironmentValues, EventDispatcher, EventTarget, FocusKey, FocusManager, IntoView,
    Mount, PointerKind, Rectangle, ShapeExt, TreeRef, View, ViewExt, ZStack,
};
use elg_ui::{EventExt, EventHandler, EventResult};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A clipboard that holds a text, and records what was put on it.
#[derive(Default)]
pub struct Pad {
    pub content: RefCell<Option<String>>,
    pub written: RefCell<Vec<String>>,
}

impl elg_ui::ClipboardBackend for Pad {
    fn text(&self) -> Option<String> {
        self.content.borrow().clone()
    }

    fn set_text(&self, text: &str) {
        self.written.borrow_mut().push(text.to_owned());
        *self.content.borrow_mut() = Some(text.to_owned());
    }
}

pub struct Window {
    pub pad: Rc<Pad>,
    pub tree: TreeRef,
    pub focus: FocusManager,
    pub events: EventDispatcher,
    pub root: ElementId,
    mount: Mount,
    proposal: ProposedSize,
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

impl Window {
    /// The view at (25, 25), 50 by 50, over a view that hears nothing.
    pub fn new(view: impl IntoView) -> Self {
        let content = ZStack::new()
            .child(Rectangle.fill(white()))
            .child(view.into_view().frame(50.0, 50.0));

        Self::fill(content)
    }

    /// `view` as the window's content, laid out from its top left corner.
    pub fn fill(view: impl IntoView) -> Self {
        Self::sized(view, 100.0, 100.0)
    }

    pub fn sized(view: impl IntoView, width: f32, height: f32) -> Self {
        let tree = TreeRef::new();
        let focus = FocusManager::new(&tree);
        let mut environment = EnvironmentValues::new();

        environment.set::<FocusKey>(Some(focus.clone()));
        environment.set::<elg_ui::FontsKey>(Some(test_fonts()));

        let pad = Rc::new(Pad::default());
        let clipboard = elg_ui::ClipboardHandle::new();

        clipboard.connect(pad.clone());
        environment.set::<elg_ui::ClipboardKey>(clipboard);

        let mount = Mount::new(&tree, &view.into_view(), environment);
        let root = mount.root();
        let proposal = ProposedSize {
            width: Some(width),
            height: Some(height),
        };

        tree.place_settled(root, Point::default(), proposal);

        let events = EventDispatcher::new(&tree, root, focus.clone());

        Self {
            pad,
            tree,
            focus,
            events,
            root,
            mount,
            proposal,
        }
    }

    /// Lays the window's content out again, as the app does before each frame.
    pub fn relayout(&self) {
        self.tree
            .place_settled(self.root, Point::default(), self.proposal);
    }

    pub fn path_at(&self, x: f32, y: f32) -> Vec<ElementId> {
        self.tree.hit_test(self.root, Point::new(x, y))
    }

    /// The handlers of events under a point, outermost first.
    pub fn targets_at(&self, x: f32, y: f32) -> Vec<EventTarget> {
        self.path_at(x, y)
            .into_iter()
            .filter_map(|id| self.tree.event_target(id))
            .collect()
    }

    pub fn mount(&self) -> &Mount {
        &self.mount
    }

    /// Where what opened last in the layer of the window is.
    pub fn floats_at(&self) -> Rect {
        fn layer(tree: &TreeRef, id: ElementId) -> Option<ElementId> {
            if tree.name(id) == Some("FloatingLayer") {
                return Some(id);
            }

            tree.children(id)
                .into_iter()
                .find_map(|child| layer(tree, child))
        }

        let layer = layer(&self.tree, self.root).expect("the window has a layer");
        let panel = *self.tree.children(layer).last().expect("it is open");

        self.tree.frame(panel).expect("it is placed")
    }
}

impl Window {
    /// The view in the top left corner, 50 by 50, over a view that hears nothing.
    pub fn top_leading(view: impl IntoView) -> Self {
        let content = ZStack::new()
            .alignment(elg_geometry::Alignment::TOP_LEADING)
            .child(Rectangle.fill(white()))
            .child(view.into_view().frame(50.0, 50.0));

        Self::fill(content)
    }

    pub fn move_to(&mut self, x: f32, y: f32) {
        self.events.pointer_moved(Point::new(x, y));
    }

    pub fn button(&mut self, kind: PointerKind, x: f32, y: f32, button: PointerButton, count: u32) {
        self.events
            .pointer_button(kind, Point::new(x, y), button, count, Modifiers::default());
    }

    pub fn down(&mut self, x: f32, y: f32) {
        self.button(PointerKind::Down, x, y, PointerButton::Left, 1);
    }

    pub fn up(&mut self, x: f32, y: f32) {
        self.button(PointerKind::Up, x, y, PointerButton::Left, 1);
    }

    /// Moves the pointer there and presses and releases the left button.
    pub fn click(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
        self.down(x, y);
        self.up(x, y);
    }

    /// What the app does each frame: effects, then letting go of what became disabled, then the
    /// effects that caused.
    pub fn frame(&mut self) {
        elg_reactive::flush_effects();
        self.events.release_disabled();
        elg_reactive::flush_effects();
    }

    /// What the app does after elements were added or removed.
    pub fn changed(&mut self) {
        self.events.revalidate();
    }
}

/// Time that stands still until it is moved, for the tests of delays.
pub struct Clock;

impl Clock {
    pub fn start() -> Self {
        elg_core::set_time_override(Some(1000.0));

        Self
    }

    pub fn advance(&self, seconds: f64) {
        let now = elg_core::seconds_now();

        elg_core::set_time_override(Some(now + seconds));
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        elg_core::set_time_override(None);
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

/// A 20 by 20 square, which is what a stop is made of.
pub fn small_square() -> View {
    Rectangle.fill(black()).frame(20.0, 20.0).into_view()
}

impl Window {
    pub fn key(&mut self, kind: elg_ui::KeyKind, key: elg_platform::Key) -> bool {
        self.events.key(elg_ui::KeyEvent::new(kind, key))
    }

    /// A key going down and up.
    pub fn press(&mut self, key: elg_platform::Key) {
        self.press_with(key, Modifiers::default());
    }

    pub fn press_with(&mut self, key: elg_platform::Key, modifiers: Modifiers) {
        for kind in [elg_ui::KeyKind::Down, elg_ui::KeyKind::Up] {
            let mut event = elg_ui::KeyEvent::new(kind, key);

            event.modifiers = modifiers;
            self.events.key(event);
        }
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
