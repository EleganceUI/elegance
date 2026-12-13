//! A window that shows a view.

use crate::AppHandle;
use crate::window::{Built, FrameRequest, WindowContent, WindowHandle};
use elg_core::seconds_now;
use elg_geometry::Size;
use elg_platform::{Cursor, InputEvent, TitleBar};
use elg_reactive::{State, flush_effects, without_scope};
use elg_ui::{
    ClipboardBackend, ClipboardHandle, ClipboardKey, ColorSchemeKey, ElementId, EnvironmentValues,
    EventDispatcher, FewerEffectsKey, FocusKey, FocusManager, Fonts, FontsKey, KeyEvent, KeyKind,
    KeyboardShortcut, MenuBar, MenuRequest, Mount, PointerStyle, PopupHostKey, TextInputState,
    ThemeColor, TreeRef, View, WindowHost, WindowKey, WindowRef, build_frame, window_layer,
};
use std::rc::Rc;

/// Shows a view in a window: it is mounted when the first frame is built, and a frame is made of
/// it each time the window needs one, and when anything it shows changes. What the user does with
/// the window goes to the views in it.
pub struct ViewContent {
    view: View,
    environment: EnvironmentValues,
    tree: TreeRef,
    mount: Option<Mount>,
    /// There from the time the view is mounted.
    events: Option<EventDispatcher>,
    /// Whether the platform's text input is on for the view that has focus.
    text_input: Option<TextInputState>,
    /// When a frame is needed next though nothing else changes, from the last one.
    wake_at: Option<f64>,
    /// What views read the clipboard of the window through, once the window is known.
    clipboard: ClipboardHandle,
    /// Whether the window is drawn with fewer effects, which views read.
    fewer_effects: State<bool>,
    /// The menu bar of the app, and what ends its run.
    menu_bar: Option<(MenuBar, AppHandle)>,
    /// The tree a screen reader was last given: what the actions it asks for are done by.
    access: Option<elg_ui::AccessTree>,
    /// Whether nothing is drawn behind the view: the window is see-through where the view is not.
    transparent: bool,
    /// Whether the arrows, Home and End move among what takes focus, as in a menu.
    menu_navigation: bool,
}

/// The window, for the views that act on it.
impl WindowHost for WindowHandle {
    fn close(&self) {
        WindowHandle::close(self);
    }

    fn minimize(&self) {
        WindowHandle::minimize(self);
    }

    fn toggle_maximized(&self) {
        WindowHandle::toggle_maximized(self);
    }

    fn is_maximized(&self) -> bool {
        WindowHandle::is_maximized(self)
    }

    fn is_active(&self) -> bool {
        WindowHandle::is_active(self)
    }

    fn title_bar(&self) -> TitleBar {
        WindowHandle::title_bar(self)
    }
}

/// The shape of the mouse pointer for a style that views gave.
fn cursor_of(style: PointerStyle) -> Cursor {
    match style {
        PointerStyle::Automatic | PointerStyle::Arrow => Cursor::Default,
        PointerStyle::Pointer => Cursor::Pointer,
        PointerStyle::Text => Cursor::Text,
        PointerStyle::Crosshair => Cursor::Crosshair,
        PointerStyle::Move => Cursor::Move,
        PointerStyle::Wait => Cursor::Wait,
        PointerStyle::Progress => Cursor::Progress,
        PointerStyle::ResizeHorizontal => Cursor::ResizeHorizontal,
        PointerStyle::ResizeVertical => Cursor::ResizeVertical,
        PointerStyle::ResizeNwse => Cursor::ResizeNwse,
        PointerStyle::ResizeNesw => Cursor::ResizeNesw,
        PointerStyle::NotAllowed => Cursor::NotAllowed,
    }
}

/// The clipboard of a window, for the views in it.
struct WindowClipboard(WindowHandle);

impl ClipboardBackend for WindowClipboard {
    fn text(&self) -> Option<String> {
        self.0.clipboard_text()
    }

    fn set_text(&self, text: &str) {
        self.0.set_clipboard_text(text);
    }
}

/// The state the views read belongs to no scope, so it ends with the content.
impl Drop for ViewContent {
    fn drop(&mut self) {
        self.fewer_effects.dispose();
    }
}

impl ViewContent {
    /// Content that shows `view` in the environment of a window.
    pub fn new(view: View) -> Self {
        let mut environment = EnvironmentValues::new();

        environment.set::<ColorSchemeKey>(elg_ui::ColorScheme::Light);

        Self {
            view,
            environment,
            tree: TreeRef::new(),
            mount: None,
            events: None,
            text_input: None,
            wake_at: None,
            clipboard: ClipboardHandle::new(),
            fewer_effects: without_scope(|| State::new(false)),
            menu_bar: None,
            access: None,
            transparent: false,
            menu_navigation: false,
        }
    }

    /// The same content, with no background drawn: where the view does not draw, the window is
    /// see-through, as a popup's is around its panel.
    pub fn transparent(mut self) -> Self {
        self.transparent = true;

        self
    }

    /// The same content, in which the arrow keys, Home and End move focus among the views that take
    /// it, as in a menu.
    pub fn menu_navigation(mut self) -> Self {
        self.menu_navigation = true;

        self
    }

    /// The same content in `environment` instead of the default one.
    pub fn with_environment(mut self, environment: EnvironmentValues) -> Self {
        self.environment = environment;

        self
    }

    /// Mounts the view, with the focus of the window in its environment, and makes what routes
    /// the input to it.
    fn mount(&mut self, fonts: Option<Fonts>, window: &WindowHandle) -> ElementId {
        if let Some(mount) = &self.mount {
            return mount.root();
        }

        let focus = FocusManager::new(&self.tree);
        let mut environment = self.environment.clone();

        environment.set::<FocusKey>(Some(focus.clone()));
        environment.set::<ClipboardKey>(self.clipboard.clone());
        environment.set::<FewerEffectsKey>(self.fewer_effects);
        environment.set::<PopupHostKey>(window.popup_host());
        environment.set::<WindowKey>(WindowRef::new(Rc::new(window.clone())));

        // The app's fonts, unless the content was made with others.
        if let Some(fonts) = fonts.filter(|_| environment.get::<FontsKey>().is_none()) {
            environment.set::<FontsKey>(Some(fonts));
        }

        // What floats, such as a popover, is shown in a layer above the view.
        // The menus of the app are a bar in the window where the system has none.
        let content = match &self.menu_bar {
            Some((bar, _)) if MenuBar::draws_in_content() => bar.wrap(self.view.clone()),
            _ => self.view.clone(),
        };
        let view = window_layer(content);
        let mount = Mount::new(&self.tree, &view, environment);

        let root = mount.root();

        let mut events = EventDispatcher::new(&self.tree, root, focus);

        events.set_menu_navigation(self.menu_navigation);

        self.events = Some(events);
        self.mount = Some(mount);

        root
    }

    /// What the items that were chosen ask of the app and of this window.
    fn serve_menu_requests(&mut self, window: &WindowHandle) -> bool {
        let Some((bar, app)) = &self.menu_bar else {
            return false;
        };
        let mut redraw = false;

        for request in bar.take_requests() {
            match request {
                MenuRequest::Quit => app.quit(),
                // The key goes to the view with focus, as if it were typed: not as a shortcut again.
                MenuRequest::Key(shortcut) => {
                    if let Some(events) = &mut self.events {
                        let mut event = KeyEvent::new(KeyKind::Down, shortcut.key);

                        event.modifiers = shortcut.modifiers;
                        redraw |= events.key(event);
                        redraw |= events.key(KeyEvent {
                            kind: KeyKind::Up,
                            ..event
                        });
                    }
                }
                MenuRequest::Minimize => window.minimize(),
                MenuRequest::Zoom => window.toggle_maximized(),
            }
        }

        redraw
    }

    /// Gives what reads the clipboard the window to read it through.
    fn connect_clipboard(&self, window: &WindowHandle) {
        if !self.clipboard.is_connected() {
            self.clipboard
                .connect(Rc::new(WindowClipboard(window.clone())));
        }
    }

    /// Turns the platform's text input on or off to follow the view that has focus, tells it the
    /// text is a secret or not, and where it is.
    fn follow_text_input(&mut self, window: &WindowHandle) {
        let Some(events) = &self.events else {
            return;
        };
        let wanted = events.focus().text_input();

        if wanted == self.text_input {
            return;
        }

        let before = self.text_input;

        self.text_input = wanted;

        match wanted {
            None => window.stop_text_input(),
            Some(now) => {
                // A text that becomes a secret, or stops being one, is another kind of input.
                if before.is_none_or(|before| before.secure != now.secure) {
                    if before.is_some() {
                        window.stop_text_input();
                    }

                    window.start_text_input(now.secure);
                }

                if let Some((area, cursor)) = now.area
                    && before.and_then(|before| before.area) != now.area
                {
                    window.set_text_input_area(area, cursor);
                }
            }
        }
    }
}

impl WindowContent for ViewContent {
    fn build(&mut self, request: &FrameRequest) -> Built {
        // What the device draws, which views read; effects that read it run before the next frame.
        if self.fewer_effects.peek() != request.fewer_effects {
            self.fewer_effects.set(request.fewer_effects);
            flush_effects();
        }

        // Images are not decoded larger than the device takes.
        if let Some(side) = request.max_texture_side {
            elg_ui::set_max_texture_side(side);
        }

        // Mounted here, inside the run, so that what its bodies and effects throw is the app's.
        let root = self.mount(request.fonts.clone(), &request.window);
        let background = if let Some(own) = request.background {
            own
        } else if self.transparent || request.see_through {
            elg_paint::Color::CLEAR
        } else {
            self.environment.color(ThemeColor::Background)
        };
        let size = Size::new(request.size.width, request.size.height);
        let frame = build_frame(&self.tree, root, size, request.scale, background);

        // Making the frame is what changed things to show: it needs no frame of its own.
        self.tree.take_changed();
        self.wake_at = frame.wake_at;

        // What is under the pointer may be different now that things are somewhere else, or are
        // drawn somewhere else, as when they animate.
        if let Some(events) = &mut self.events {
            events.revalidate();
        }

        Built {
            scene: crate::window::faded(frame.scene, request.opacity),
            animating: frame.animating,
        }
    }

    fn natural_size(
        &mut self,
        fonts: Option<Fonts>,
        window: &WindowHandle,
        limit: Option<Size>,
    ) -> Option<Size> {
        let root = self.mount(fonts, window);
        let proposal = elg_geometry::ProposedSize {
            width: limit.map(|limit| limit.width),
            height: limit.map(|limit| limit.height),
        };

        Some(self.tree.size_that_fits(root, proposal))
    }

    fn input(&mut self, window: &WindowHandle, event: &InputEvent) -> bool {
        self.connect_clipboard(window);

        let Some(events) = &mut self.events else {
            return false;
        };

        let mut redraw = events.input(event);

        // A key that no view wanted is a shortcut of the menus, unless it repeats.
        if let InputEvent::Key {
            pressed: true,
            key,
            modifiers,
            repeat: false,
        } = event
            && !events.consumed()
            && let Some((bar, _)) = &self.menu_bar
        {
            redraw |= bar.choose_shortcut(&KeyboardShortcut {
                key: *key,
                modifiers: *modifiers,
            });
        }

        if let Some(text) = events.take_copied() {
            window.set_clipboard_text(&text);
        }

        redraw |= self.serve_menu_requests(window);

        redraw
    }

    fn update(&mut self, window: &WindowHandle) -> bool {
        self.connect_clipboard(window);

        let Some(events) = &mut self.events else {
            return false;
        };

        // What the effects of the turn made disabled lets go, and what that does is seen.
        flush_effects();

        let mut redraw = events.release_disabled();

        flush_effects();

        if events
            .next_deadline()
            .is_some_and(|due| due <= seconds_now())
        {
            redraw |= events.tick();
        }

        // A caret that blinks.
        if self.wake_at.is_some_and(|due| due <= seconds_now()) {
            self.wake_at = None;
            redraw = true;
        }

        self.follow_text_input(window);

        redraw
    }

    fn next_deadline(&self) -> Option<f64> {
        let events = self
            .events
            .as_ref()
            .and_then(EventDispatcher::next_deadline);

        match (events, self.wake_at) {
            (Some(events), Some(wake)) => Some(events.min(wake)),
            (events, wake) => events.or(wake),
        }
    }

    fn drags_window_at(&self, point: elg_geometry::Point) -> bool {
        self.events
            .as_ref()
            .is_some_and(|events| events.drags_window_at(point))
    }

    fn cursor(&self) -> Option<Cursor> {
        let events = self.events.as_ref()?;

        events
            .pointer_inside()
            .then(|| cursor_of(events.pointer_style()))
    }

    fn inspected(&self) -> Option<elg_ui::InspectedTree> {
        self.mount
            .as_ref()
            .map(|mount| elg_ui::InspectedTree::new(&self.tree, mount.root()))
    }

    fn accessibility(
        &mut self,
        title: &str,
        size: (f32, f32),
    ) -> Option<elg_platform::AccessSnapshot> {
        let root = self.mount.as_ref()?.root();
        let focused = self
            .events
            .as_ref()
            .and_then(|events| events.focus().focused());
        let tree = elg_ui::build_accessibility_tree(
            &self.tree,
            root,
            title,
            Size::new(size.0, size.1),
            focused,
        );
        let snapshot = tree.snapshot();

        self.access = Some(tree);

        Some(snapshot)
    }

    fn perform_accessibility(
        &mut self,
        target: u64,
        action: &elg_platform::AccessibilityAction,
    ) -> bool {
        let (Some(mount), Some(events), Some(tree)) = (&self.mount, &self.events, &self.access)
        else {
            return false;
        };

        elg_ui::perform_access_request(
            &self.tree,
            mount.root(),
            events.focus(),
            tree,
            target,
            action,
        )
    }

    fn attach_menu_bar(&mut self, bar: &MenuBar, app: &AppHandle) {
        self.menu_bar = Some((bar.clone(), app.clone()));
    }

    fn changed(&mut self) -> bool {
        self.mount.is_some() && self.tree.take_changed()
    }
}
