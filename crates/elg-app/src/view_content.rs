//! A window that shows a view.

use crate::window::{Built, FrameRequest, WindowContent, WindowHandle};
use elg_core::seconds_now;
use elg_geometry::Size;
use elg_platform::InputEvent;
use elg_reactive::flush_effects;
use elg_ui::{
    ColorSchemeKey, ElementId, EnvironmentValues, EventDispatcher, FocusKey, FocusManager, Fonts,
    FontsKey, Mount, ThemeColor, TreeRef, View, build_frame,
};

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
    text_input: bool,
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
            text_input: false,
        }
    }

    /// The same content in `environment` instead of the default one.
    pub fn with_environment(mut self, environment: EnvironmentValues) -> Self {
        self.environment = environment;

        self
    }

    /// Mounts the view, with the focus of the window in its environment, and makes what routes
    /// the input to it.
    fn mount(&mut self, fonts: Option<Fonts>) -> ElementId {
        if let Some(mount) = &self.mount {
            return mount.root();
        }

        let focus = FocusManager::new(&self.tree);
        let mut environment = self.environment.clone();

        environment.set::<FocusKey>(Some(focus.clone()));

        // The app's fonts, unless the content was made with others.
        if let Some(fonts) = fonts.filter(|_| environment.get::<FontsKey>().is_none()) {
            environment.set::<FontsKey>(Some(fonts));
        }

        let mount = Mount::new(&self.tree, &self.view, environment);

        let root = mount.root();

        self.events = Some(EventDispatcher::new(&self.tree, root, focus));
        self.mount = Some(mount);

        root
    }

    /// Turns the platform's text input on or off to follow the view that has focus.
    fn follow_text_input(&mut self, window: &WindowHandle) {
        let Some(events) = &self.events else {
            return;
        };
        let wanted = events.focus().accepts_text_input();

        if wanted == self.text_input {
            return;
        }

        self.text_input = wanted;

        if wanted {
            window.start_text_input(false);
        } else {
            window.stop_text_input();
        }
    }
}

impl WindowContent for ViewContent {
    fn build(&mut self, request: &FrameRequest) -> Built {
        // Mounted here, inside the run, so that what its bodies and effects throw is the app's.
        let root = self.mount(request.fonts.clone());
        let background = self.environment.color(ThemeColor::Background);
        let size = Size::new(request.size.width, request.size.height);
        let frame = build_frame(&self.tree, root, size, request.scale, background);

        // Making the frame is what changed things to show: it needs no frame of its own.
        self.tree.take_changed();

        // What is under the pointer may be different now that things are somewhere else, or are
        // drawn somewhere else, as when they animate.
        if let Some(events) = &mut self.events {
            events.revalidate();
        }

        Built {
            scene: frame.scene,
            animating: frame.animating,
        }
    }

    fn input(&mut self, window: &WindowHandle, event: &InputEvent) -> bool {
        let Some(events) = &mut self.events else {
            return false;
        };

        let redraw = events.input(event);

        if let Some(text) = events.take_copied() {
            window.set_clipboard_text(&text);
        }

        redraw
    }

    fn update(&mut self, window: &WindowHandle) -> bool {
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

        self.follow_text_input(window);

        redraw
    }

    fn next_deadline(&self) -> Option<f64> {
        self.events
            .as_ref()
            .and_then(EventDispatcher::next_deadline)
    }

    fn changed(&mut self) -> bool {
        self.mount.is_some() && self.tree.take_changed()
    }
}
