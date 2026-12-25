//! The inspector: the developer tool that F12 opens, a window of its own that shows the live tree,
//! layout box model, real-time performance telemetry, and accessibility tree of another window.
//!
//! Tree updates are driven by the underlying `Tree`'s monotonic revision counters rather than
//! fixed polling: structural changes refresh immediately, idle windows do zero work, and
//! continuous animations coalesce smoothly so the inspector stays live without doubling GPU load.

mod model;
mod overlay;
mod stats;
mod view;

use crate::perf_overlay::PerfSnapshot;
use elg_geometry::Size;
use elg_platform::{InputEvent, Key, PointerButton, WindowId};
use elg_ui::{InspectedTree, View};
use model::{InspectorTab, Model};
use std::rc::Rc;

/// Per-frame context passed to the inspector when the target window builds a frame.
pub(crate) struct TargetFrame {
    pub build_seconds: f64,
    pub animating: bool,
    pub window_size: Size,
    pub pixel_size: (u32, u32),
    pub now: f64,
    pub perf: Option<PerfSnapshot>,
}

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

/// Minimum interval between layout/animation-only tree refreshes during continuous animations
/// (30 Hz), keeping live updates responsive without doubling frame cost at 144+ Hz.
const ANIMATING_ROWS_INTERVAL: f64 = 1.0 / 30.0;

/// Minimum interval between live performance panel / stats refreshes while frames are flowing.
const PERF_INTERVAL: f64 = 1.0 / 15.0;

/// How often the Performance tab refreshes CPU/RAM and decaying FPS while the inspected window
/// is idle (only active when the Performance tab is open).
const IDLE_PERF_INTERVAL: f64 = 0.5;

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
    /// Last observed `(structure_revision, layout_revision)` of the inspected tree.
    last_revisions: (u64, u64),
    /// Timestamps of the last tree, stats, and perf snapshot updates.
    last_rows_at: f64,
    last_stats_at: f64,
    last_perf_at: f64,
    /// True when a layout/animation change was coalesced and should flush once
    /// `last_rows_at + ANIMATING_ROWS_INTERVAL` arrives.
    rows_deferred: bool,
}

impl Host {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            pending: None,
            open: None,
            place: None,
            model: None,
            last_revisions: (0, 0),
            last_rows_at: 0.0,
            last_stats_at: 0.0,
            last_perf_at: 0.0,
            rows_deferred: false,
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
        self.last_revisions = model.tree().revisions();
        self.last_rows_at = 0.0;
        self.last_stats_at = 0.0;
        self.last_perf_at = 0.0;
        self.rows_deferred = false;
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
        self.last_revisions = (0, 0);
        self.rows_deferred = false;
    }

    /// The window of the inspector, while it is open.
    pub fn tool(&self) -> Option<WindowId> {
        self.open.map(|(tool, _)| tool)
    }

    /// Whether `window` currently has fading damage-tracking boxes that need smooth frame pacing.
    pub fn has_active_damage(&self, window: WindowId, now: f64) -> bool {
        self.model
            .as_ref()
            .filter(|_| self.target() == Some(window))
            .is_some_and(|model| {
                model.overlay_opts.peek().damage_flash && model.has_active_damage(now)
            })
    }

    /// Consumes a pending "Clear" request from the Performance tab.
    pub fn take_perf_clear(&mut self) -> bool {
        self.model
            .as_ref()
            .is_some_and(|model| model.take_clear_perf())
    }

    /// Returns the inspected window id if the Performance tab is visible and ready for an idle
    /// refresh (so FPS decays to 0 and CPU/RAM stay current even when no frames are drawn).
    pub fn wants_idle_perf(&self, now: f64) -> Option<WindowId> {
        let model = self.model.as_ref()?;
        let target = self.target()?;
        if model.tab.peek() == InspectorTab::Performance
            && !model.perf_paused.peek()
            && now - self.last_perf_at >= IDLE_PERF_INTERVAL
        {
            Some(target)
        } else {
            None
        }
    }

    /// A frame of the inspected window was presented on the render thread: pushes updated GPU,
    /// submit, present, and FPS telemetry to the Performance tab.
    pub fn on_target_presented(&mut self, window: WindowId, perf: PerfSnapshot, now: f64) {
        let Some(model) = self
            .model
            .as_ref()
            .filter(|_| self.target() == Some(window))
        else {
            return;
        };
        if self.last_perf_at == 0.0 || now - self.last_perf_at >= PERF_INTERVAL {
            model.set_perf(perf);
            self.last_perf_at = now;
        }
    }

    /// A frame of the window that is inspected was built: updates scene stats, refreshes the tree
    /// in real time when revisions change, and appends active guide overlays to `scene`.
    pub fn on_target_frame(
        &mut self,
        window: WindowId,
        scene: &mut elg_render::display::Scene,
        frame: TargetFrame,
    ) {
        let Some(model) = self.model.clone().filter(|_| self.target() == Some(window)) else {
            return;
        };

        model.set_window_size(frame.window_size);

        let revs = model.tree().revisions();
        let structure_changed = revs.0 != self.last_revisions.0;
        let layout_changed = revs.1 != self.last_revisions.1;
        let mut refreshed = false;

        if structure_changed {
            model.refresh();
            self.last_revisions = revs;
            self.last_rows_at = frame.now;
            self.rows_deferred = false;
            refreshed = true;
        } else if layout_changed || frame.animating {
            if self.last_rows_at == 0.0 || frame.now - self.last_rows_at >= ANIMATING_ROWS_INTERVAL
            {
                model.refresh();
                self.last_revisions = revs;
                self.last_rows_at = frame.now;
                self.rows_deferred = false;
                refreshed = true;
            } else {
                self.rows_deferred = true;
            }
        }

        if structure_changed
            || self.last_stats_at == 0.0
            || frame.now - self.last_stats_at >= PERF_INTERVAL
        {
            let mut stats = stats::FrameStats {
                build_ms: frame.build_seconds * 1000.0,
                elements: model.tree().len(),
                ..stats::FrameStats::default()
            };

            stats.count(&scene.commands);
            if model.stats.peek_with(|prev| *prev != stats) {
                model.stats.set(stats);
            }
            self.last_stats_at = frame.now;
        }

        if let Some(perf) = frame.perf
            && (self.last_perf_at == 0.0 || frame.now - self.last_perf_at >= PERF_INTERVAL)
        {
            model.set_perf(perf);
            self.last_perf_at = frame.now;
        }

        if model.tab.peek() == InspectorTab::Accessibility
            && (refreshed || model.access_rows.peek_with(Vec::is_empty))
        {
            model.refresh_access(frame.window_size);
        }

        let opts = model.overlay_opts.peek();
        if opts.damage_flash {
            model.record_damage(scene, frame.pixel_size, frame.now);
        }
        let damage = if opts.damage_flash {
            model.active_damage(frame.now)
        } else {
            Vec::new()
        };

        let marks = model.rows.peek_with(|rows| {
            overlay::commands(&overlay::OverlayInput {
                tree: model.tree(),
                rows,
                selected: model.selected.peek(),
                hovered: model.hovered.peek(),
                selected_access: model.selected_access.peek(),
                tab: model.tab.peek(),
                opts,
                damage: &damage,
            })
        });

        scene.commands.extend(marks);
    }

    /// Whether an element is currently being picked in `window`.
    pub fn is_picking(&self, window: WindowId) -> bool {
        self.model
            .as_ref()
            .is_some_and(|model| self.target() == Some(window) && model.picking.peek())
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
                    model.select_tab(InspectorTab::Inspector);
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

    /// Flushes any coalesced tree refresh or expired damage flash when its deadline arrives.
    pub fn tick(&mut self, now: f64) {
        let Some(model) = self.model.clone() else {
            return;
        };

        if self.rows_deferred && now >= self.last_rows_at + ANIMATING_ROWS_INTERVAL {
            model.refresh();
            self.last_revisions = model.tree().revisions();
            self.last_rows_at = now;
            self.rows_deferred = false;
        }

        if model.overlay_opts.peek().damage_flash && model.prune_expired_damage(now) {
            model.redraw_target();
        }
    }

    /// When the loop is to wake for the inspector (coalesced refresh, idle perf tick, or damage
    /// flash expiry). Returns `None` when idle so zero background work occurs.
    pub fn next_deadline(&self) -> Option<f64> {
        let model = self.model.as_ref()?;
        let rows_due = self
            .rows_deferred
            .then_some(self.last_rows_at + ANIMATING_ROWS_INTERVAL);
        let perf_due = (model.tab.peek() == InspectorTab::Performance && !model.perf_paused.peek())
            .then_some(self.last_perf_at + IDLE_PERF_INTERVAL);
        let damage_due = if model.overlay_opts.peek().damage_flash {
            model.next_damage_expiry()
        } else {
            None
        };

        [rows_due, perf_due, damage_due]
            .into_iter()
            .flatten()
            .min_by(f64::total_cmp)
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

    fn frame(build_seconds: f64, animating: bool, now: f64) -> TargetFrame {
        TargetFrame {
            build_seconds,
            animating,
            window_size: Size::new(400.0, 300.0),
            pixel_size: (400, 300),
            now,
            perf: None,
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
        host.on_target_frame(WindowId(1), &mut scene, frame(0.004, false, 10.0));

        let stats = model.stats.get();

        // What the frame drew is counted, and not the mark that is put over it.
        assert_eq!(stats.commands, 3);
        assert_eq!(stats.elements, rows.len());
        assert!((stats.build_ms - 4.0).abs() < 1e-9);
        assert_eq!(scene.commands.len(), 4);

        // Another window's frame is none of its business.
        let mut other = scene_of(1);

        host.on_target_frame(WindowId(7), &mut other, frame(0.001, false, 20.0));

        assert_eq!(other.commands.len(), 1);
    }

    #[test]
    fn idle_frames_schedule_no_work_and_animating_frames_coalesce_smoothly() {
        let (mut host, model, _mount) = host_over_a_tree();

        // An unchanged idle frame schedules no timer deadline.
        host.on_target_frame(WindowId(1), &mut scene_of(1), frame(0.001, false, 10.0));
        assert_eq!(host.next_deadline(), None);

        // First animating frame refreshes immediately; a second one 5 ms later coalesces.
        host.on_target_frame(WindowId(1), &mut scene_of(1), frame(0.002, true, 10.1));
        assert_eq!(host.next_deadline(), None);

        host.on_target_frame(WindowId(1), &mut scene_of(1), frame(0.009, true, 10.105));
        assert!(host.next_deadline().is_some());

        // Once the coalescing interval passes, tick flushes and clears the deadline.
        host.tick(10.2);
        assert_eq!(host.next_deadline(), None);

        // After the perf interval passes, stats update immediately.
        host.on_target_frame(WindowId(1), &mut scene_of(1), frame(0.009, false, 10.3));
        assert!((model.stats.get().build_ms - 9.0).abs() < 1e-9);
    }

    #[test]
    fn damage_tracking_records_real_scene_damage_and_fades_out_smoothly() {
        let (mut host, model, _mount) = host_over_a_tree();
        model.update_overlay(|opts| opts.damage_flash = true);

        // First frame seeds the baseline scene without flashing the whole window.
        let mut s1 = scene_of(1);
        host.on_target_frame(WindowId(1), &mut s1, frame(0.001, false, 10.0));
        assert_eq!(s1.commands.len(), 1);
        assert!(!host.has_active_damage(WindowId(1), 10.0));

        // Second frame adds a second rect -> real renderer damage is flashed over it.
        let mut s2 = scene_of(2);
        s2.commands[1] = elg_render::display::Command::Rect(elg_render::display::RectCommand {
            rect: elg_geometry::Rect::new(20.0, 20.0, 30.0, 30.0),
            radii: elg_geometry::CornerRadii::default(),
            fill: elg_paint::ShapeStyle::Color(elg_paint::Color::BLACK),
            border: elg_paint::Color::CLEAR,
            border_width: 0.0,
        });
        host.on_target_frame(WindowId(1), &mut s2, frame(0.001, false, 10.1));
        assert!(host.has_active_damage(WindowId(1), 10.1));
        assert_eq!(s2.commands.len(), 3, "app scene + 1 damage flash rect");
        assert_eq!(model.damage_summary.get().rects, 1);

        let alpha_start = model.active_damage(10.1)[0].alpha;
        let alpha_mid = model.active_damage(10.3)[0].alpha;
        assert!(alpha_start > alpha_mid && alpha_mid > 0.0);

        // Once the fade finishes, active damage clears cleanly.
        assert!(!host.has_active_damage(WindowId(1), 10.6));
        assert!(model.prune_expired_damage(10.6));
        assert!(model.active_damage(10.6).is_empty());
    }

    #[test]
    fn nothing_is_waited_for_when_the_inspector_is_closed() {
        let (mut host, _model, _mount) = host_over_a_tree();

        host.on_target_frame(WindowId(1), &mut scene_of(1), frame(0.001, true, 10.0));
        host.on_target_frame(WindowId(1), &mut scene_of(1), frame(0.001, true, 10.005));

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
            source: elg_platform::PointerSource::Mouse,
        }
    }

    fn press(position: (f32, f32), button: elg_platform::PointerButton) -> InputEvent {
        InputEvent::PointerButton {
            pressed: true,
            position,
            button,
            clicks: 1,
            modifiers: Modifiers::default(),
            source: elg_platform::PointerSource::Mouse,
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
