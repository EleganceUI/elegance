//! The inspector: the developer tool that F12 opens, a window of its own that shows the tree of
//! another window.
//!
//! This module has what the run keeps of it and decides: whether it may open, which window it
//! shows, and what F12 asks. The run opens and closes the window, as it does all windows.

mod model;
mod overlay;
mod stats;
mod view;

use elg_platform::{InputEvent, Key, PointerButton, WindowId};
use elg_ui::{InspectedTree, View};
use model::Model;
use std::rc::Rc;

/// What the run is to do about the inspector, at a place where it is safe to open and close windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Toggle {
    /// Show this window, closing the inspector of another if there is one.
    Open(WindowId),
    Close,
}

/// What the inspector window shows of the tree of a window with this title, and the state that it
/// reads, which the run keeps to bring up to date.
pub(crate) fn make(title: &str, tree: InspectedTree) -> (View, Rc<Model>) {
    let model = Model::new(title, tree);

    (view::view(&model), model)
}

/// Where the window of the inspector is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Place {
    /// As `Window::position` says, where the window system says.
    pub position: Option<(i32, i32)>,
    /// The size of its content, in points.
    pub size: (f32, f32),
}

/// What the run keeps of the inspector.
pub(crate) struct Host {
    /// Whether the app lets it open. F12 is the app's when it does not.
    enabled: bool,
    /// What F12 asked, until the run does it.
    pending: Option<Toggle>,
    /// The window of the inspector, and the window it shows, while it is open.
    open: Option<(WindowId, WindowId)>,
    /// Where the window of the inspector was when it last closed, and its size in points: it opens there again, and
    /// not where the window system puts a new window (Windows puts each lower and to the right of the last).
    place: Option<Place>,
    /// What the inspector window reads.
    model: Option<Rc<Model>>,
    /// When the tree and the numbers of the frame are next read, in seconds: each is not read oftener
    /// than that, and what is left over is read when the time is up.
    next_rows: f64,
    next_stats: f64,
    stale: bool,
}

/// How long the rows of the tree are left alone between two readings, in seconds.
const ROWS_INTERVAL: f64 = 0.5;

/// The same for the numbers of the frame.
const STATS_INTERVAL: f64 = 0.25;

impl Host {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            pending: None,
            open: None,
            place: None,
            model: None,
            next_rows: 0.0,
            next_stats: 0.0,
            stale: false,
        }
    }

    /// Whether the window is the inspector.
    pub fn is_tool(&self, window: WindowId) -> bool {
        self.open.is_some_and(|(tool, _)| tool == window)
    }

    /// The window that the inspector shows.
    pub fn target(&self) -> Option<WindowId> {
        self.open.map(|(_, target)| target)
    }

    /// The inspector is open, as `tool`, showing `target`.
    pub fn opened(&mut self, tool: WindowId, target: WindowId, model: Rc<Model>) {
        self.open = Some((tool, target));
        self.model = Some(model);
    }

    /// Where the window of the inspector opens: where it last was.
    pub fn place(&self) -> Option<Place> {
        self.place
    }

    /// The window of the inspector closes from `place`.
    pub fn closed_at(&mut self, place: Place) {
        self.place = Some(place);
        self.closed();
    }

    pub fn closed(&mut self) {
        self.open = None;
        self.model = None;
        self.stale = false;
    }

    /// The window of the inspector, while it is open.
    pub fn tool(&self) -> Option<WindowId> {
        self.open.map(|(tool, _)| tool)
    }

    /// A frame of the window that is inspected was built: the cost of it is told, the tree is read
    /// again if it has not been lately, and what is selected and hovered is marked in the scene.
    pub fn on_target_frame(
        &mut self,
        window: WindowId,
        scene: &mut elg_render::display::Scene,
        build_seconds: f64,
        now: f64,
    ) {
        let Some(model) = self.model.clone().filter(|_| self.target() == Some(window)) else {
            return;
        };

        if now >= self.next_stats {
            let mut stats = stats::FrameStats {
                build_ms: build_seconds * 1000.0,
                elements: model.tree().len(),
                ..stats::FrameStats::default()
            };

            stats.count(&scene.commands);
            model.stats.set(stats);

            self.next_stats = now + STATS_INTERVAL;
        }

        if now >= self.next_rows {
            model.refresh();

            self.next_rows = now + ROWS_INTERVAL;
            self.stale = false;
        } else {
            self.stale = true;
        }

        let marks = overlay::commands(model.tree(), model.selected.peek(), model.hovered.peek());

        scene.commands.extend(marks);
    }

    /// Looks at what the pointer or a key did in the window that is inspected, while an element is
    /// being picked: the pointer over an element hovers it, a press picks it and is not for the
    /// window (nor is the release that follows), and Escape stops picking. `Some(true)` says that a
    /// press was taken, `Some(false)` another event, and none that the event is the window's.
    pub fn pointer(&mut self, window: WindowId, event: &InputEvent) -> Option<bool> {
        let model = self
            .model
            .clone()
            .filter(|model| self.target() == Some(window) && model.picking.peek())?;

        match event {
            InputEvent::PointerMoved { position, .. } => {
                model.hover(
                    model
                        .tree()
                        .pick(elg_geometry::Point::new(position.0, position.1)),
                );

                None
            }
            InputEvent::PointerLeft => {
                model.hover(None);

                None
            }
            InputEvent::PointerButton {
                pressed: true,
                button: PointerButton::Left,
                position,
                ..
            } => {
                let picked = model
                    .tree()
                    .pick(elg_geometry::Point::new(position.0, position.1));

                model.set_picking(false);

                if let Some(id) = picked {
                    model.reveal(id);
                    model.select(Some(id));
                }

                Some(true)
            }
            InputEvent::Key {
                pressed: true,
                key: Key::Escape,
                ..
            } => {
                model.set_picking(false);

                Some(false)
            }
            _ => None,
        }
    }

    /// What is left over of reading the tree is read when its time is up.
    pub fn tick(&mut self, now: f64) {
        if self.stale
            && now >= self.next_rows
            && let Some(model) = &self.model
        {
            model.refresh();

            self.next_rows = now + ROWS_INTERVAL;
            self.stale = false;
        }
    }

    /// When the loop is to wake for the inspector, if it is waiting for the time to read the tree.
    pub fn next_deadline(&self) -> Option<f64> {
        (self.stale && self.model.is_some()).then_some(self.next_rows)
    }

    pub fn take_pending(&mut self) -> Option<Toggle> {
        self.pending.take()
    }

    /// Looks at a key that came to `window`, before the window does. True when it is the inspector's
    /// and so not for the app: F12 when the key goes down, repeats included, with no Control, Alt or
    /// Super. The key coming up is the app's. A repeat does nothing more: F12 held opens or closes the
    /// inspector once, where each repeat would close what the last one opened.
    ///
    /// `inspectable` is whether the content of the window can be shown, and `modal` whether a menu is
    /// open, when F12 is left alone.
    pub fn key(
        &mut self,
        window: WindowId,
        event: &InputEvent,
        inspectable: bool,
        modal: bool,
    ) -> bool {
        let InputEvent::Key {
            pressed: true,
            key: Key::Function(12),
            modifiers,
            repeat,
        } = event
        else {
            return false;
        };

        if !self.enabled || modal || modifiers.control || modifiers.alt || modifiers.super_key {
            return false;
        }

        if *repeat {
            return true;
        }

        // In the inspector, or in the window that it shows, it closes it.
        if self.is_tool(window) || self.target() == Some(window) {
            self.pending = Some(Toggle::Close);

            return true;
        }

        if !inspectable {
            return false;
        }

        self.pending = Some(Toggle::Open(window));

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_platform::Modifiers;

    fn key(pressed: bool, key: Key, modifiers: Modifiers, repeat: bool) -> InputEvent {
        InputEvent::Key {
            pressed,
            key,
            modifiers,
            repeat,
        }
    }

    fn test_model() -> Rc<Model> {
        let tree = elg_ui::TreeRef::new();
        let view = elg_ui::IntoView::into_view(elg_ui::Text::new("x"));
        let mount = elg_ui::Mount::new(&tree, &view, elg_ui::EnvironmentValues::new());

        Model::new("T", InspectedTree::new(&tree, mount.root()))
    }

    fn f12() -> InputEvent {
        key(true, Key::Function(12), Modifiers::default(), false)
    }

    #[test]
    fn f12_going_down_is_the_inspectors_and_going_up_is_not() {
        let mut host = Host::new(true);

        assert!(host.key(WindowId(1), &f12(), true, false));
        assert_eq!(host.take_pending(), Some(Toggle::Open(WindowId(1))));
        assert!(!host.key(
            WindowId(1),
            &key(false, Key::Function(12), Modifiers::default(), false),
            true,
            false
        ));
        assert_eq!(host.take_pending(), None);

        // A key held down repeats, and the repeats are the inspector's too, and ask nothing: the key
        // held opened it once.
        assert!(host.key(
            WindowId(1),
            &key(true, Key::Function(12), Modifiers::default(), true),
            true,
            false
        ));
        assert_eq!(host.take_pending(), None);
    }

    #[test]
    fn it_is_left_alone_with_a_modifier_or_a_menu_open_or_for_content_that_cannot_be_shown() {
        let mut host = Host::new(true);

        for modifiers in [
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            Modifiers {
                super_key: true,
                ..Modifiers::default()
            },
        ] {
            assert!(!host.key(
                WindowId(1),
                &key(true, Key::Function(12), modifiers, false),
                true,
                false
            ));
        }

        // Shift alone is still F12.
        assert!(host.key(
            WindowId(1),
            &key(
                true,
                Key::Function(12),
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
                false
            ),
            true,
            false
        ));
        host.take_pending();

        assert!(!host.key(WindowId(1), &f12(), true, true), "a menu is open");
        assert!(
            !host.key(WindowId(1), &f12(), false, false),
            "nothing to show"
        );
        assert!(!host.key(
            WindowId(1),
            &key(true, Key::Function(11), Modifiers::default(), false),
            true,
            false
        ));
        assert_eq!(host.take_pending(), None);
    }

    #[test]
    fn it_is_the_apps_when_the_app_does_not_let_it_open() {
        let mut host = Host::new(false);

        assert!(!host.key(WindowId(1), &f12(), true, false));
        assert_eq!(host.take_pending(), None);
    }

    #[test]
    fn f12_in_the_inspector_or_in_what_it_shows_closes_it_and_in_another_window_shows_that() {
        let mut host = Host::new(true);

        host.opened(WindowId(2), WindowId(1), test_model());

        assert!(host.key(WindowId(2), &f12(), false, false));
        assert_eq!(host.take_pending(), Some(Toggle::Close));
        assert!(host.key(WindowId(1), &f12(), true, false));
        assert_eq!(host.take_pending(), Some(Toggle::Close));
        assert!(host.key(WindowId(3), &f12(), true, false));
        assert_eq!(host.take_pending(), Some(Toggle::Open(WindowId(3))));

        host.closed();

        assert!(host.tool().is_none() && !host.is_tool(WindowId(2)));
    }

    /// A tree of two texts in a stack, and a model of it that the host is told is the inspector.
    fn host_over_a_tree() -> (Host, Rc<Model>, elg_ui::Mount) {
        use elg_ui::{EnvironmentValues, IntoView, Text, VStack};

        let tree = elg_ui::TreeRef::new();
        let view = VStack::new()
            .child(Text::new("a"))
            .child(Text::new("b"))
            .into_view();
        let mount = elg_ui::Mount::new(&tree, &view, EnvironmentValues::new());

        tree.place_settled(
            mount.root(),
            elg_geometry::Point::default(),
            elg_geometry::ProposedSize::default(),
        );

        let model = Model::new("T", InspectedTree::new(&tree, mount.root()));
        let mut host = Host::new(true);

        host.opened(WindowId(2), WindowId(1), model.clone());

        (host, model, mount)
    }

    fn scene_of(commands: usize) -> elg_render::display::Scene {
        use elg_render::display::{Command, RectCommand};

        let rect = Command::Rect(RectCommand {
            rect: elg_geometry::Rect::new(0.0, 0.0, 1.0, 1.0),
            radii: elg_geometry::CornerRadii::default(),
            fill: elg_paint::ShapeStyle::Color(elg_paint::Color::BLACK),
            border: elg_paint::Color::CLEAR,
            border_width: 0.0,
        });

        elg_render::display::Scene {
            size: elg_geometry::Size::new(100.0, 100.0),
            scale: 1.0,
            background: elg_paint::Color::WHITE,
            commands: vec![rect; commands],
        }
    }

    #[test]
    fn a_frame_of_the_inspected_window_is_counted_and_has_what_is_selected_marked_in_it() {
        let (mut host, model, _mount) = host_over_a_tree();
        let rows = model.rows.get();
        let mut scene = scene_of(3);

        model.select(Some(rows[1].id));
        host.on_target_frame(WindowId(1), &mut scene, 0.004, 10.0);

        let stats = model.stats.get();

        // What the frame drew is counted, and not the mark that is put over it.
        assert_eq!(stats.commands, 3);
        assert_eq!(stats.elements, rows.len());
        assert!((stats.build_ms - 4.0).abs() < 1e-9);
        assert_eq!(scene.commands.len(), 4);

        // Another window's frame is none of its business.
        let mut other = scene_of(1);

        host.on_target_frame(WindowId(7), &mut other, 0.001, 20.0);

        assert_eq!(other.commands.len(), 1);
    }

    #[test]
    fn the_numbers_and_the_tree_are_read_no_oftener_than_their_intervals_and_what_is_left_is_read_in_time()
     {
        let (mut host, model, _mount) = host_over_a_tree();
        let mut scene = scene_of(1);

        host.on_target_frame(WindowId(1), &mut scene, 0.001, 10.0);

        assert_eq!(host.next_deadline(), None, "just read");

        // A tenth of a second later: neither is due, the tree is to be read again at half a second.
        host.on_target_frame(WindowId(1), &mut scene_of(1), 0.009, 10.1);

        assert!(
            (model.stats.get().build_ms - 1.0).abs() < 1e-9,
            "not read again"
        );
        assert_eq!(host.next_deadline(), Some(10.5));

        // The loop wakes then, and reads it.
        host.tick(10.4);

        assert_eq!(host.next_deadline(), Some(10.5), "not yet");

        host.tick(10.5);

        assert_eq!(host.next_deadline(), None);

        // A quarter of a second after the first, the numbers are read again.
        host.on_target_frame(WindowId(1), &mut scene_of(1), 0.009, 10.76);

        assert!((model.stats.get().build_ms - 9.0).abs() < 1e-9);
    }

    #[test]
    fn nothing_is_waited_for_when_the_inspector_is_closed() {
        let (mut host, _model, _mount) = host_over_a_tree();

        host.on_target_frame(WindowId(1), &mut scene_of(1), 0.001, 10.0);
        host.on_target_frame(WindowId(1), &mut scene_of(1), 0.001, 10.1);

        assert!(host.next_deadline().is_some());

        host.closed();

        assert_eq!(host.next_deadline(), None);
    }

    /// A stack of two buttons that the pointer can be over, and a model of it as the inspector's.
    fn host_over_buttons() -> (Host, Rc<Model>, elg_ui::Mount) {
        use elg_ui::{Button, EnvironmentValues, IntoView, VStack};

        let tree = elg_ui::TreeRef::new();
        let view = VStack::new()
            .child(Button::new("One", || {}))
            .child(Button::new("Two", || {}))
            .into_view();
        let mount = elg_ui::Mount::new(&tree, &view, EnvironmentValues::new());

        tree.place_settled(
            mount.root(),
            elg_geometry::Point::default(),
            elg_geometry::ProposedSize::default(),
        );

        let model = Model::new("T", InspectedTree::new(&tree, mount.root()));
        let mut host = Host::new(true);

        host.opened(WindowId(2), WindowId(1), model.clone());

        (host, model, mount)
    }

    fn moved(position: (f32, f32)) -> InputEvent {
        InputEvent::PointerMoved {
            position,
            modifiers: Modifiers::default(),
        }
    }

    fn press(position: (f32, f32), button: elg_platform::PointerButton) -> InputEvent {
        InputEvent::PointerButton {
            pressed: true,
            position,
            button,
            clicks: 1,
            modifiers: Modifiers::default(),
        }
    }

    /// The middle of the second button, in the window.
    fn over_second(model: &Model) -> (f32, f32) {
        let row = model
            .rows
            .get()
            .into_iter()
            .filter(|row| row.info.name == "Button")
            .nth(1)
            .expect("a second button");
        let frame = row.frame.expect("placed");

        (frame.x + frame.width / 2.0, frame.y + frame.height / 2.0)
    }

    #[test]
    fn what_the_pointer_does_is_the_windows_until_an_element_is_being_picked() {
        let (mut host, model, _mount) = host_over_buttons();
        let at = over_second(&model);

        assert_eq!(host.pointer(WindowId(1), &moved(at)), None);
        assert_eq!(model.hovered.get(), None);
        assert_eq!(
            host.pointer(WindowId(1), &press(at, elg_platform::PointerButton::Left)),
            None
        );
        assert_eq!(model.selected.get(), None);
    }

    #[test]
    fn while_picking_the_pointer_hovers_a_press_picks_and_is_not_the_windows_and_escape_stops() {
        let (mut host, model, _mount) = host_over_buttons();
        let at = over_second(&model);

        model.set_picking(true);

        // Another window is not the one that is picked in.
        assert_eq!(host.pointer(WindowId(9), &moved(at)), None);
        assert_eq!(model.hovered.get(), None);

        // The pointer over an element hovers it, and the window still gets it.
        assert_eq!(host.pointer(WindowId(1), &moved(at)), None);
        assert!(model.hovered.get().is_some());
        assert_eq!(host.pointer(WindowId(1), &InputEvent::PointerLeft), None);
        assert_eq!(model.hovered.get(), None);

        // The wheel is the window's, and a press of another button is too.
        assert_eq!(
            host.pointer(
                WindowId(1),
                &InputEvent::Scroll {
                    position: at,
                    dx: 0.0,
                    dy: 1.0,
                    precise: false,
                    phase: elg_platform::GesturePhase::None,
                    momentum: false,
                    time: 0.0,
                    modifiers: Modifiers::default(),
                }
            ),
            None
        );
        assert_eq!(
            host.pointer(WindowId(1), &press(at, elg_platform::PointerButton::Right)),
            None
        );
        assert!(model.picking.get());

        // The press picks, and says that it was taken, which is a press.
        host.pointer(WindowId(1), &moved(at));

        assert_eq!(
            host.pointer(WindowId(1), &press(at, elg_platform::PointerButton::Left)),
            Some(true)
        );
        assert!(!model.picking.get());
        assert_eq!(model.hovered.get(), None);

        let picked = model.selected_row().expect("something was picked");

        assert!(picked.frame.is_some());

        // Escape stops it, and is taken, though it is no press.
        model.set_picking(true);

        assert_eq!(
            host.pointer(
                WindowId(1),
                &key(true, Key::Escape, Modifiers::default(), false)
            ),
            Some(false)
        );
        assert!(!model.picking.get());
    }

    #[test]
    fn a_press_where_there_is_nothing_ends_picking_and_picks_nothing() {
        let (mut host, model, _mount) = host_over_buttons();

        model.set_picking(true);

        assert_eq!(
            host.pointer(
                WindowId(1),
                &press((-40.0, -40.0), elg_platform::PointerButton::Left)
            ),
            Some(true)
        );
        assert!(!model.picking.get());
        assert_eq!(model.selected.get(), None);
    }

    #[test]
    fn what_is_picked_is_made_visible_by_unfolding_what_it_is_inside() {
        let (mut host, model, _mount) = host_over_buttons();
        let root = model.rows.get()[0].id;
        let at = over_second(&model);

        model.toggle(root);

        assert!(model.is_collapsed(root));

        model.set_picking(true);
        host.pointer(WindowId(1), &press(at, elg_platform::PointerButton::Left));

        assert!(!model.is_collapsed(root), "the stack it is in is unfolded");
        assert!(model.selected_row().is_some());
    }
}
