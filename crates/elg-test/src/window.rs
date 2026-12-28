//! Headless view mounting, run-loop turns, input injection, accessibility queries, and optional
//! pixel rendering without a display server or GPU.

use crate::clipboard::FakeClipboard;
use crate::clock::TestClock;
use crate::desktop::{DesktopSession, FakeDesktop};
use crate::pixels::{Pixels, render_scene};
use crate::storage::{FakeStorage, StorageSession};
#[cfg(feature = "webview")]
use crate::webview::{FakeWebView, FakeWebViewHost};
use elg_animation::{LayoutAnimationScope, set_frame_time, take_flush_animation};
use elg_core::{Error, app_frame_ended, seconds_now};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::Color;
use elg_platform::{
    AccessNode, AccessRole, AccessibilityAction, AccessibilityActionKind, InputEvent, Key,
    Modifiers, PointerButton, PointerSource,
};
use elg_reactive::{
    DeferEffects, end_update, flush_effects, has_lifecycle_actions, has_scheduled_effects,
    run_due_timers, run_lifecycle_actions,
};
use elg_render::display::Scene;
use elg_render::gpu::GpuContext;
use elg_text::FontLibrary;
use elg_ui::{
    AccessTree, ClipboardHandle, ClipboardKey, ElementId, EnvironmentValues, EventDispatcher,
    EventTarget, FocusKey, FocusManager, Fonts, FontsKey, Frame, IntoView, KeyEvent, KeyKind,
    Mount, PointerKind, ScrollEvent, TextInputEvent, ThemeColor, TreeRef, build_accessibility_tree,
    build_frame, perform_access_request, window_layer,
};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

/// Default logical window width used by [`TestWindow::new`].
pub const DEFAULT_WIDTH: f32 = 800.0;
/// Default logical window height used by [`TestWindow::new`].
pub const DEFAULT_HEIGHT: f32 = 600.0;

/// Returns a cached [`Fonts`] containing the bundled Inter, JetBrains Mono, and built-in icon
/// fonts. No system fonts are scanned and no files are read from disk.
pub fn bundled_fonts() -> Fonts {
    static BUNDLED: OnceLock<Fonts> = OnceLock::new();

    BUNDLED
        .get_or_init(|| Fonts::bundled(FontLibrary::new(), None))
        .clone()
}

/// Configuration for creating a [`TestWindow`].
pub struct TestWindowOptions {
    size: Size,
    scale: f32,
    title: String,
    background: Option<Color>,
    environment: EnvironmentValues,
    fonts: Option<Fonts>,
    clipboard: Option<Rc<FakeClipboard>>,
    desktop: Option<Arc<FakeDesktop>>,
    storage: Option<Arc<FakeStorage>>,
    #[cfg(feature = "webview")]
    webview_host: Option<Rc<FakeWebViewHost>>,
    start_time: Option<f64>,
    floating_layer: bool,
    center_in_window: bool,
    initial_step: bool,
}

impl Default for TestWindowOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl TestWindowOptions {
    /// Default app-like headless window options: 800 by 600 points, scale 1.0, centred content,
    /// floating layer enabled, bundled fonts, and an initial frame turn after mounting.
    pub fn new() -> Self {
        Self {
            size: Size::new(DEFAULT_WIDTH, DEFAULT_HEIGHT),
            scale: 1.0,
            title: "Test".to_owned(),
            background: None,
            environment: EnvironmentValues::new(),
            fonts: None,
            clipboard: None,
            desktop: None,
            storage: None,
            #[cfg(feature = "webview")]
            webview_host: None,
            start_time: None,
            floating_layer: true,
            center_in_window: true,
            initial_step: true,
        }
    }

    /// Raw view-layer options: no floating layer wrapper, top-leading layout at `(0, 0)`, and no
    /// initial lifecycle/frame turn after initial layout. Useful for low-level `elg-ui` unit tests.
    pub fn raw(width: f32, height: f32) -> Self {
        Self::new()
            .size(width, height)
            .floating_layer(false)
            .center_in_window(false)
            .initial_step(false)
    }

    /// Logical window size in points. Non-finite or non-positive values fall back to the default.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        let width = if width.is_finite() && width > 0.0 {
            width
        } else {
            DEFAULT_WIDTH
        };
        let height = if height.is_finite() && height > 0.0 {
            height
        } else {
            DEFAULT_HEIGHT
        };

        self.size = Size::new(width, height);

        self
    }

    /// Display scale factor (pixels per logical point). Non-finite or non-positive values fall
    /// back to `1.0`.
    pub fn scale(mut self, scale: f32) -> Self {
        self.scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };

        self
    }

    /// Window title reported in the accessibility tree root.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();

        self
    }

    /// Background colour painted behind the view; defaults to the environment's
    /// [`ThemeColor::Background`].
    pub fn background(mut self, color: Color) -> Self {
        self.background = Some(color);

        self
    }

    /// Base [`EnvironmentValues`] passed into the mounted view.
    pub fn environment(mut self, environment: EnvironmentValues) -> Self {
        self.environment = environment;

        self
    }

    /// Fonts used for measuring and rendering text; defaults to [`bundled_fonts`].
    pub fn fonts(mut self, fonts: Fonts) -> Self {
        self.fonts = Some(fonts);

        self
    }

    /// Clipboard stand-in connected to [`ClipboardKey`]; defaults to a fresh [`FakeClipboard`].
    pub fn clipboard(mut self, clipboard: Rc<FakeClipboard>) -> Self {
        self.clipboard = Some(clipboard);

        self
    }

    /// Desktop stand-in installed for the lifetime of the [`TestWindow`] so views can invoke file
    /// dialogs, notifications, badges, progress, and external launchers without touching the OS.
    pub fn desktop(mut self, desktop: Arc<FakeDesktop>) -> Self {
        self.desktop = Some(desktop);

        self
    }

    /// What the views of the window save to, for as long as the [`TestWindow`] is there. It is the storage that the
    /// thread has already ([`FakeStorage::install`]) or else a fresh [`FakeStorage`]; one that is given here can be
    /// given to another window as well, which then finds what this one saved.
    pub fn storage(mut self, storage: Arc<FakeStorage>) -> Self {
        self.storage = Some(storage);

        self
    }

    /// Headless webview backend installed in [`elg_ui::WebViewHostKey`]; defaults to a fresh
    /// [`FakeWebViewHost`].
    #[cfg(feature = "webview")]
    pub fn webview_host(mut self, host: Rc<FakeWebViewHost>) -> Self {
        self.webview_host = Some(host);

        self
    }

    /// Starts the window with a paused [`TestClock`] fixed at `seconds` before mounting, so
    /// timers and animations started during initial mount or `on_appear` are anchored at that time.
    pub fn time(mut self, seconds: f64) -> Self {
        self.start_time = Some(seconds);

        self
    }

    /// Whether to wrap the view in [`elg_ui::window_layer`] so popovers, tooltips, menus, sheets,
    /// and alerts work without extra wrapping.
    pub fn floating_layer(mut self, enabled: bool) -> Self {
        self.floating_layer = enabled;

        self
    }

    /// Whether to centre the root view inside the window bounds (matching `build_frame` in a real
    /// window) or place it at `(0, 0)`.
    pub fn center_in_window(mut self, centered: bool) -> Self {
        self.center_in_window = centered;

        self
    }

    /// Whether to run an initial run-loop turn (including `on_appear` lifecycle actions) right
    /// after mounting.
    pub fn initial_step(mut self, enabled: bool) -> Self {
        self.initial_step = enabled;

        self
    }
}

/// A headless window that mounts a view and drives it through Elegance's layout, reactive,
/// lifecycle, input, and accessibility pipelines without a display server or GPU.
pub struct TestWindow {
    pub tree: TreeRef,
    pub focus: FocusManager,
    pub events: EventDispatcher,
    pub root: ElementId,
    mount: Mount,
    clipboard: Rc<FakeClipboard>,
    desktop: Option<DesktopSession>,
    storage: StorageSession,
    #[cfg(feature = "webview")]
    webview_host: Rc<FakeWebViewHost>,
    clock: Option<TestClock>,
    fonts: Option<Fonts>,
    size: Size,
    scale: f32,
    title: String,
    background: Color,
    center_in_window: bool,
}

impl TestWindow {
    /// Mounts `view` in a default 800 by 600 headless window at scale 1.0 with bundled fonts,
    /// a floating layer, and an in-memory clipboard.
    pub fn new(view: impl IntoView) -> Self {
        Self::with_options(view, TestWindowOptions::new())
    }

    /// Mounts `view` at the given logical `width` and `height` (in points) at scale 1.0.
    pub fn sized(view: impl IntoView, width: f32, height: f32) -> Self {
        Self::with_options(view, TestWindowOptions::new().size(width, height))
    }

    /// Mounts `view` at the given logical size and display `scale`.
    pub fn sized_with_scale(view: impl IntoView, width: f32, height: f32, scale: f32) -> Self {
        Self::with_options(
            view,
            TestWindowOptions::new().size(width, height).scale(scale),
        )
    }

    /// Mounts `view` using custom [`TestWindowOptions`].
    pub fn with_options(view: impl IntoView, options: TestWindowOptions) -> Self {
        let clock = options.start_time.map(TestClock::at);
        let desktop = options.desktop.map(DesktopSession::new);
        let storage = options
            .storage
            .or_else(StorageSession::installed)
            .unwrap_or_default()
            .install();
        let tree = TreeRef::new();
        let focus = FocusManager::new(&tree);
        let mut environment = options.environment;

        environment.set::<FocusKey>(Some(focus.clone()));

        if environment.get::<FontsKey>().is_none() {
            let fonts = options.fonts.unwrap_or_else(bundled_fonts);

            environment.set::<FontsKey>(Some(fonts));
        }

        let fonts = environment.get::<FontsKey>();
        let background = options
            .background
            .unwrap_or_else(|| environment.color(ThemeColor::Background));

        let clipboard = options
            .clipboard
            .unwrap_or_else(|| Rc::new(FakeClipboard::new()));
        let clipboard_handle = ClipboardHandle::new();

        clipboard_handle.connect(clipboard.clone());
        environment.set::<ClipboardKey>(clipboard_handle);

        #[cfg(feature = "webview")]
        let webview_host = {
            let host = options
                .webview_host
                .unwrap_or_else(|| Rc::new(FakeWebViewHost::new()));
            if environment.get::<elg_ui::WebViewHostKey>().is_none() {
                let backend: Rc<dyn elg_platform::webview::WebViewBackend> = host.clone();
                environment.set::<elg_ui::WebViewHostKey>(Some(backend));
            }
            host
        };

        let content = if options.floating_layer {
            window_layer(view.into_view())
        } else {
            view.into_view()
        };

        let mount = {
            let _defer = DeferEffects::new();

            Mount::new(&tree, &content, environment)
        };
        let root = mount.root();
        let events = EventDispatcher::new(&tree, root, focus.clone());

        let mut window = Self {
            tree,
            focus,
            events,
            root,
            mount,
            clipboard,
            desktop,
            storage,
            #[cfg(feature = "webview")]
            webview_host,
            clock,
            fonts,
            size: options.size,
            scale: options.scale,
            title: options.title,
            background,
            center_in_window: options.center_in_window,
        };

        if options.initial_step {
            window.step();
        } else {
            flush_effects();
            window.relayout();
        }

        window
    }

    /// The underlying element tree.
    pub fn tree(&self) -> &TreeRef {
        &self.tree
    }

    /// The window's focus manager.
    pub fn focus(&self) -> &FocusManager {
        &self.focus
    }

    /// The window's event dispatcher.
    pub fn events(&self) -> &EventDispatcher {
        &self.events
    }

    /// Mutable access to the window's event dispatcher.
    pub fn events_mut(&mut self) -> &mut EventDispatcher {
        &mut self.events
    }

    /// The root element id of the mounted view.
    pub fn root(&self) -> ElementId {
        self.root
    }

    /// The live mount handle owning the view's reactive scope.
    pub fn mount(&self) -> &Mount {
        &self.mount
    }

    /// The fake clipboard connected to this window's environment.
    pub fn clipboard(&self) -> &Rc<FakeClipboard> {
        &self.clipboard
    }

    /// What the views of this window save to.
    pub fn storage(&self) -> &Arc<FakeStorage> {
        self.storage.storage()
    }

    /// The fake webview host connected to this window's environment.
    #[cfg(feature = "webview")]
    pub fn webview_host(&self) -> &Rc<FakeWebViewHost> {
        &self.webview_host
    }

    /// The most recently mounted [`FakeWebView`] in this window, if any.
    #[cfg(feature = "webview")]
    pub fn webview(&self) -> Option<FakeWebView> {
        self.webview_host.latest()
    }

    /// The fake desktop backend installed for this window, if one was configured via
    /// [`TestWindowOptions::desktop`].
    pub fn desktop(&self) -> Option<&Arc<FakeDesktop>> {
        self.desktop.as_ref().map(DesktopSession::desktop)
    }

    /// Current logical size in points.
    pub fn size(&self) -> Size {
        self.size
    }

    /// Current display scale factor.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Current window title reported in the accessibility tree.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Fonts installed in this window's environment, if any.
    pub fn fonts(&self) -> Option<&Fonts> {
        self.fonts.as_ref()
    }

    /// Resizes the window to `width` by `height` points and runs a frame. Non-finite or
    /// non-positive dimensions are ignored.
    pub fn resize(&mut self, width: f32, height: f32) -> Frame {
        if width.is_finite() && width > 0.0 && height.is_finite() && height > 0.0 {
            self.size = Size::new(width, height);
        }

        self.step()
    }

    /// Changes the display scale factor and runs a frame. Non-finite or non-positive values are
    /// ignored.
    pub fn set_scale(&mut self, scale: f32) -> Frame {
        if scale.is_finite() && scale > 0.0 {
            self.scale = scale;
        }

        self.step()
    }

    /// Flushes pending reactive effects, lets disabled handlers release presses and focus, and
    /// forwards any copied text to the fake clipboard, without running layout or painting.
    pub fn flush(&mut self) {
        flush_effects();

        if let Some(desktop) = &self.desktop {
            desktop.drain();
        }

        self.events.release_disabled();
        flush_effects();
        self.sync_copied();
    }

    /// Lays the window's content out again at its current size.
    pub fn relayout(&self) {
        let proposal = self.proposal();

        if self.center_in_window {
            let _ = build_frame(
                &self.tree,
                self.root,
                self.size,
                self.scale,
                self.background,
            );
        } else {
            self.tree
                .place_settled(self.root, Point::default(), proposal);
        }
    }

    /// Revalidates hover and pointer state after elements were added, removed, or moved.
    pub fn changed(&mut self) {
        self.events.revalidate();
    }

    /// Runs one complete turn of the run loop: effects, UI tasks, due timers, lifecycle actions,
    /// disabled-control release, hover/gesture deadlines, layout with any pending layout animation,
    /// painting, pointer revalidation, and end-of-update cleanup.
    pub fn step(&mut self) -> Frame {
        flush_effects();

        if let Some(desktop) = &self.desktop {
            desktop.drain();
        }

        if run_due_timers(seconds_now()) {
            flush_effects();
        }

        if run_lifecycle_actions() {
            flush_effects();
        }

        flush_effects();
        self.events.release_disabled();
        flush_effects();
        self.sync_copied();

        if self
            .events
            .next_deadline()
            .is_some_and(|due| due <= seconds_now())
        {
            self.events.tick();
            flush_effects();
            self.sync_copied();
        }

        if self.clock.is_some() {
            set_frame_time(seconds_now());
        }

        let animation = take_flush_animation();
        let _animated = LayoutAnimationScope::new(animation);
        let frame = self.build_current_frame();

        self.tree.take_changed();
        self.events.revalidate();
        flush_effects();
        end_update();
        app_frame_ended();

        frame
    }

    /// Moves the test clock to `seconds` (starting a paused [`TestClock`] on this window if none
    /// was started yet) and runs a full turn via [`step`](Self::step).
    pub fn set_time(&mut self, seconds: f64) -> Frame {
        if let Some(clock) = &self.clock {
            clock.set(seconds);
        } else {
            self.clock = Some(TestClock::at(seconds));
        }

        self.step()
    }

    /// Advances the test clock forward by `seconds` and runs a full turn via [`step`](Self::step).
    ///
    /// If this window does not yet own a [`TestClock`], it starts one from the current thread
    /// time before advancing. Dropping the window restores the previous clock state.
    pub fn advance(&mut self, seconds: f64) -> Frame {
        if self.clock.is_none() {
            self.clock = Some(TestClock::at(seconds_now()));
        }

        if let Some(clock) = &self.clock {
            clock.advance(seconds);
        }

        self.step()
    }

    /// Runs turns until no pending effects, lifecycle actions, or tree changes remain (up to
    /// `max_frames.max(1)` frames), returning the last [`Frame`].
    pub fn settle(&mut self, max_frames: usize) -> Frame {
        let limit = max_frames.max(1);
        let mut frame = self.step();

        for _ in 1..limit {
            if !has_scheduled_effects() && !has_lifecycle_actions() && !self.tree.take_changed() {
                break;
            }

            frame = self.step();
        }

        frame
    }

    /// Runs a frame and renders its [`Scene`] to an offscreen target on `context`, returning the
    /// RGBA8 [`Pixels`].
    pub fn render_pixels(&mut self, context: &GpuContext) -> Result<Pixels, Error> {
        let frame = self.step();

        render_scene(context, &frame.scene, self.fonts.as_ref())
    }

    // --- Hit testing and floating geometry ---

    /// Elements under `(x, y)` in logical window coordinates, outermost first.
    pub fn path_at(&self, x: f32, y: f32) -> Vec<ElementId> {
        self.tree.hit_test(self.root, Point::new(x, y))
    }

    /// Event handlers under `(x, y)` in logical window coordinates, outermost first.
    pub fn targets_at(&self, x: f32, y: f32) -> Vec<EventTarget> {
        self.path_at(x, y)
            .into_iter()
            .filter_map(|id| self.tree.event_target(id))
            .collect()
    }

    /// Bounding rectangle of the topmost open panel in the window's `FloatingLayer`, if any.
    pub fn floats_at(&self) -> Option<Rect> {
        fn find_layer(tree: &TreeRef, id: ElementId) -> Option<ElementId> {
            if tree.name(id) == Some("FloatingLayer") {
                return Some(id);
            }

            tree.children(id)
                .into_iter()
                .find_map(|child| find_layer(tree, child))
        }

        let layer = find_layer(&self.tree, self.root)?;
        let panel = *self.tree.children(layer).last()?;

        self.tree.frame(panel)
    }

    // --- Low-level input injection (raw dispatch without stepping a frame) ---

    /// Delivers a raw [`InputEvent`] to the dispatcher without automatically stepping a frame.
    pub fn send_input(&mut self, event: &InputEvent) -> bool {
        let redraw = self.events.input(event);

        self.sync_copied();

        redraw
    }

    /// Moves the pointer to `(x, y)`.
    pub fn move_to(&mut self, x: f32, y: f32) -> bool {
        self.events.pointer_moved(Point::new(x, y))
    }

    /// Moves the pointer to `(x, y)` while holding `modifiers`.
    pub fn move_to_with(&mut self, x: f32, y: f32, modifiers: Modifiers) -> bool {
        self.events.pointer_moved_with(Point::new(x, y), modifiers)
    }

    /// Sends a pointer button event.
    pub fn pointer_button(
        &mut self,
        kind: PointerKind,
        x: f32,
        y: f32,
        button: PointerButton,
        count: u32,
        modifiers: Modifiers,
    ) -> bool {
        self.events
            .pointer_button(kind, Point::new(x, y), button, count, modifiers)
    }

    /// Presses the left pointer button at `(x, y)`.
    pub fn pointer_down(&mut self, x: f32, y: f32) -> bool {
        self.pointer_button(
            PointerKind::Down,
            x,
            y,
            PointerButton::Left,
            1,
            Modifiers::default(),
        )
    }

    /// Releases the left pointer button at `(x, y)`.
    pub fn pointer_up(&mut self, x: f32, y: f32) -> bool {
        self.pointer_button(
            PointerKind::Up,
            x,
            y,
            PointerButton::Left,
            1,
            Modifiers::default(),
        )
    }

    /// Signals that the pointer left the window.
    pub fn pointer_left(&mut self) -> bool {
        self.events.pointer_left()
    }

    /// Sends a raw [`ScrollEvent`].
    pub fn scroll_event(&mut self, event: ScrollEvent) -> bool {
        self.events.scroll(event)
    }

    /// Sends a raw [`KeyEvent`], forwarding any copied text to the fake clipboard.
    pub fn key_event(&mut self, event: KeyEvent) -> bool {
        let redraw = self.events.key(event);

        self.sync_copied();

        redraw
    }

    /// Sends a key down or up event with no modifiers.
    pub fn key(&mut self, kind: KeyKind, key: Key) -> bool {
        self.key_event(KeyEvent::new(kind, key))
    }

    /// Sends a raw [`TextInputEvent`].
    pub fn text_input(&mut self, event: &TextInputEvent) -> bool {
        self.events.text_input(event)
    }

    // --- High-level input actions (inject input and run a frame) ---

    /// Moves to `(x, y)`, clicks the left mouse button, and runs a frame.
    pub fn click(&mut self, x: f32, y: f32) -> Frame {
        self.move_to(x, y);
        self.pointer_down(x, y);
        self.pointer_up(x, y);

        self.step()
    }

    /// Moves to `(x, y)`, performs a left double-click, and runs a frame.
    pub fn double_click(&mut self, x: f32, y: f32) -> Frame {
        self.move_to(x, y);
        self.pointer_button(
            PointerKind::Down,
            x,
            y,
            PointerButton::Left,
            1,
            Modifiers::default(),
        );
        self.pointer_button(
            PointerKind::Up,
            x,
            y,
            PointerButton::Left,
            1,
            Modifiers::default(),
        );
        self.pointer_button(
            PointerKind::Down,
            x,
            y,
            PointerButton::Left,
            2,
            Modifiers::default(),
        );
        self.pointer_button(
            PointerKind::Up,
            x,
            y,
            PointerButton::Left,
            2,
            Modifiers::default(),
        );

        self.step()
    }

    /// Moves to `(x, y)`, clicks the right mouse button, and runs a frame.
    pub fn right_click(&mut self, x: f32, y: f32) -> Frame {
        self.move_to(x, y);
        self.pointer_button(
            PointerKind::Down,
            x,
            y,
            PointerButton::Right,
            1,
            Modifiers::default(),
        );
        self.pointer_button(
            PointerKind::Up,
            x,
            y,
            PointerButton::Right,
            1,
            Modifiers::default(),
        );

        self.step()
    }

    /// Drags the left mouse button from `from` to `to` in `steps.max(1)` interpolated moves and
    /// runs a frame.
    pub fn drag(&mut self, from: (f32, f32), to: (f32, f32), steps: usize) -> Frame {
        let count = steps.max(1);

        self.move_to(from.0, from.1);
        self.pointer_down(from.0, from.1);

        for step in 1..=count {
            let t = step as f32 / count as f32;
            let x = from.0 + (to.0 - from.0) * t;
            let y = from.1 + (to.1 - from.1) * t;

            self.move_to(x, y);
        }

        self.pointer_up(to.0, to.1);

        self.step()
    }

    /// Sends a precise scroll event of `(dx, dy)` at `(x, y)` and runs a frame.
    pub fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> Frame {
        let mut event = ScrollEvent::new(Point::new(x, y), dx, dy);

        event.precise = true;
        self.events.scroll(event);

        self.step()
    }

    /// Presses and releases `key` with no modifiers and runs a frame.
    pub fn press_key(&mut self, key: Key) -> Frame {
        self.press_key_with(key, Modifiers::default())
    }

    /// Presses and releases `key` while holding `modifiers` and runs a frame.
    pub fn press_key_with(&mut self, key: Key, modifiers: Modifiers) -> Frame {
        for kind in [KeyKind::Down, KeyKind::Up] {
            let mut event = KeyEvent::new(kind, key);

            event.modifiers = modifiers;
            self.key_event(event);
        }

        self.step()
    }

    /// Commits `text` as text input to the focused view and runs a frame.
    pub fn type_text(&mut self, text: &str) -> Frame {
        self.events
            .text_input(&TextInputEvent::Commit(text.to_owned()));

        self.step()
    }

    // --- Accessibility querying and interaction ---

    /// Builds the current accessibility tree for this window.
    pub fn accessibility_tree(&self) -> AccessTree {
        build_accessibility_tree(
            &self.tree,
            self.root,
            &self.title,
            self.size,
            self.focus.focused(),
        )
    }

    /// The element id that currently has keyboard focus, if any.
    pub fn focused_element(&self) -> Option<ElementId> {
        self.focus.focused()
    }

    /// The accessibility node that currently has focus, or `None` if focus is only on the window
    /// root (no control is focused).
    pub fn focused_node(&self) -> Option<AccessNode> {
        let tree = self.accessibility_tree();

        if tree.focus == AccessTree::ROOT {
            return None;
        }

        tree.nodes.into_iter().find(|node| node.id == tree.focus)
    }

    /// Finds the first non-root accessibility node whose label equals `label`.
    pub fn find_by_label(&self, label: &str) -> Option<AccessNode> {
        self.accessibility_tree()
            .nodes
            .into_iter()
            .find(|node| node.id != AccessTree::ROOT && node.info.label == label)
    }

    /// Finds all non-root accessibility nodes whose label equals `label`.
    pub fn find_all_by_label(&self, label: &str) -> Vec<AccessNode> {
        self.accessibility_tree()
            .nodes
            .into_iter()
            .filter(|node| node.id != AccessTree::ROOT && node.info.label == label)
            .collect()
    }

    /// Finds the first accessibility node with `role`.
    pub fn find_by_role(&self, role: AccessRole) -> Option<AccessNode> {
        self.accessibility_tree()
            .nodes
            .into_iter()
            .find(|node| node.info.role == role)
    }

    /// Finds all accessibility nodes with `role`.
    pub fn find_all_by_role(&self, role: AccessRole) -> Vec<AccessNode> {
        self.accessibility_tree()
            .nodes
            .into_iter()
            .filter(|node| node.info.role == role)
            .collect()
    }

    /// Finds the first accessibility node matching both `role` and `label`.
    pub fn find(&self, role: AccessRole, label: &str) -> Option<AccessNode> {
        self.accessibility_tree()
            .nodes
            .into_iter()
            .find(|node| node.info.role == role && node.info.label == label)
    }

    /// Finds the first accessibility node whose placeholder equals `placeholder` (for example a
    /// `TextField`).
    pub fn find_by_placeholder(&self, placeholder: &str) -> Option<AccessNode> {
        self.accessibility_tree()
            .nodes
            .into_iter()
            .find(|node| node.id != AccessTree::ROOT && node.info.placeholder == placeholder)
    }

    /// Returns the labels of all [`AccessRole::Label`] nodes in tree order.
    pub fn text_labels(&self) -> Vec<String> {
        self.accessibility_tree()
            .nodes
            .into_iter()
            .filter(|node| node.info.role == AccessRole::Label)
            .map(|node| node.info.label)
            .collect()
    }

    /// Finds a node by `label` (preferring clickable nodes if multiple share the label), triggers
    /// [`AccessibilityActionKind::Click`], and runs a frame.
    ///
    /// Returns `false` if no matching node exists or if the node is disabled or does not handle
    /// clicks.
    pub fn press_by_label(&mut self, label: &str) -> bool {
        let tree = self.accessibility_tree();
        let node = tree
            .nodes
            .iter()
            .find(|node| {
                node.id != AccessTree::ROOT && node.info.label == label && node.info.can_click
            })
            .or_else(|| {
                tree.nodes
                    .iter()
                    .find(|node| node.id != AccessTree::ROOT && node.info.label == label)
            });

        let Some(id) = node.map(|node| node.id) else {
            return false;
        };

        let performed = perform_access_request(
            &self.tree,
            self.root,
            &self.focus,
            &tree,
            id,
            &AccessibilityAction::new(AccessibilityActionKind::Click),
        );

        if performed {
            self.step();
        }

        performed
    }

    /// Finds a node matching `role` and `label`, triggers [`AccessibilityActionKind::Click`], and
    /// runs a frame.
    pub fn press(&mut self, role: AccessRole, label: &str) -> bool {
        let tree = self.accessibility_tree();
        let Some(id) = tree
            .nodes
            .iter()
            .find(|node| node.info.role == role && node.info.label == label)
            .map(|node| node.id)
        else {
            return false;
        };

        let performed = perform_access_request(
            &self.tree,
            self.root,
            &self.focus,
            &tree,
            id,
            &AccessibilityAction::new(AccessibilityActionKind::Click),
        );

        if performed {
            self.step();
        }

        performed
    }

    /// Finds a node by `label` (preferring clickable nodes) and clicks the centre of its bounds
    /// with the pointer, then runs a frame. Returns `false` if no matching node exists.
    pub fn click_by_label(&mut self, label: &str) -> bool {
        let tree = self.accessibility_tree();
        let node = tree
            .nodes
            .iter()
            .find(|node| {
                node.id != AccessTree::ROOT && node.info.label == label && node.info.can_click
            })
            .or_else(|| {
                tree.nodes
                    .iter()
                    .find(|node| node.id != AccessTree::ROOT && node.info.label == label)
            });

        let Some(bounds) = node.map(|node| node.bounds) else {
            return false;
        };

        let cx = bounds.x + bounds.width * 0.5;
        let cy = bounds.y + bounds.height * 0.5;

        self.click(cx, cy);

        true
    }

    /// Finds a node by `label` (or placeholder if no label matches), requests keyboard focus on
    /// it, and runs a frame.
    pub fn focus_by_label(&mut self, label: &str) -> bool {
        let tree = self.accessibility_tree();
        let node = tree
            .nodes
            .iter()
            .find(|node| {
                node.id != AccessTree::ROOT && node.info.label == label && node.info.can_focus
            })
            .or_else(|| {
                tree.nodes
                    .iter()
                    .find(|node| node.id != AccessTree::ROOT && node.info.label == label)
            })
            .or_else(|| {
                tree.nodes
                    .iter()
                    .find(|node| node.id != AccessTree::ROOT && node.info.placeholder == label)
            });

        let Some(id) = node.map(|node| node.id) else {
            return false;
        };

        let performed = perform_access_request(
            &self.tree,
            self.root,
            &self.focus,
            &tree,
            id,
            &AccessibilityAction::new(AccessibilityActionKind::Focus),
        );

        if performed {
            self.step();
        }

        performed
    }

    /// Finds a node by `label` or `placeholder`, sets its text value via
    /// [`AccessibilityActionKind::SetValue`], and runs a frame.
    pub fn set_value_by_label(&mut self, label: &str, value: impl Into<String>) -> bool {
        let tree = self.accessibility_tree();
        let node = tree
            .nodes
            .iter()
            .find(|node| node.id != AccessTree::ROOT && node.info.label == label)
            .or_else(|| {
                tree.nodes
                    .iter()
                    .find(|node| node.id != AccessTree::ROOT && node.info.placeholder == label)
            });

        let Some(id) = node.map(|node| node.id) else {
            return false;
        };

        let mut action = AccessibilityAction::new(AccessibilityActionKind::SetValue);

        action.text = value.into();

        let performed =
            perform_access_request(&self.tree, self.root, &self.focus, &tree, id, &action);

        if performed {
            self.step();
        }

        performed
    }

    /// Performs an arbitrary [`AccessibilityAction`] on `target` against the current accessibility
    /// tree and runs a frame if it succeeded.
    pub fn perform_accessibility_action(
        &mut self,
        target: u64,
        action: &AccessibilityAction,
    ) -> bool {
        let tree = self.accessibility_tree();
        let performed =
            perform_access_request(&self.tree, self.root, &self.focus, &tree, target, action);

        if performed {
            self.step();
        }

        performed
    }

    fn proposal(&self) -> ProposedSize {
        ProposedSize {
            width: Some(self.size.width),
            height: Some(self.size.height),
        }
    }

    fn sync_copied(&mut self) {
        if let Some(text) = self.events.take_copied() {
            elg_ui::ClipboardBackend::set_text(self.clipboard.as_ref(), &text);
        }
    }

    fn build_current_frame(&self) -> Frame {
        if self.center_in_window {
            return build_frame(
                &self.tree,
                self.root,
                self.size,
                self.scale,
                self.background,
            );
        }

        let _tick_layout = if self.tree.tick_frame() {
            flush_effects();
            take_flush_animation().map(|animation| LayoutAnimationScope::new(Some(animation)))
        } else {
            None
        };

        let proposal = self.proposal();

        let _ = self.tree.size_that_fits(self.root, proposal);
        self.tree
            .place_settled(self.root, Point::default(), proposal);

        let list = self.tree.paint(self.root, self.scale);

        Frame {
            scene: Scene {
                size: self.size,
                scale: self.scale,
                background: self.background,
                commands: list.commands,
            },
            animating: list.animating,
            wake_at: list.wake_at,
        }
    }
}

/// Convenience helper for sending a [`InputEvent::PointerMoved`] at `(x, y)`.
pub fn pointer_moved_event(x: f32, y: f32) -> InputEvent {
    InputEvent::PointerMoved {
        position: (x, y),
        modifiers: Modifiers::default(),
        source: PointerSource::Mouse,
    }
}

/// Convenience helper for sending a left [`InputEvent::PointerButton`] at `(x, y)`.
pub fn pointer_button_event(pressed: bool, x: f32, y: f32) -> InputEvent {
    InputEvent::PointerButton {
        pressed,
        position: (x, y),
        button: PointerButton::Left,
        clicks: 1,
        modifiers: Modifiers::default(),
        source: PointerSource::Mouse,
    }
}
