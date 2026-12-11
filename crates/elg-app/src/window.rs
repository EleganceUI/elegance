//! What an app gives for a window, and what it holds to act on one.

use crate::facts::WindowFacts;
use crate::fullscreen::WindowFullscreen;
use crate::popup::{PopupRequests, WindowPopups};
use crate::text_input::{TextInputRequest, TextInputRequests};
use elg_geometry::{Rect, Size};
use elg_platform::WindowDesc as PlatformWindowDesc;
use elg_platform::{InputEvent, TitleBar, WindowMaterial};
use elg_render::display::Scene;
use elg_render::{Callback, WindowPresentation};
use elg_ui::Fonts;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// How a window is asked for. Sizes are in points.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowDesc {
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub resizable: bool,
    pub min_size: Option<Size>,
    /// Whether to ask once, as the window is made, for it to be fullscreen.
    pub fullscreen: bool,
    pub title_bar: TitleBar,
    /// Whether what is behind the window shows through where the content is clear. Where the system
    /// cannot, the window is opaque.
    pub transparent: bool,
    /// What the system draws behind the content of a window that shows through, where it can.
    pub material: WindowMaterial,
    /// The colour of the window where no view draws, instead of the theme's background, or of
    /// nothing where the window shows through.
    pub background: Option<elg_paint::Color>,
}

impl Default for WindowDesc {
    fn default() -> Self {
        Self {
            title: "Elegance".into(),
            width: 1280,
            height: 720,
            resizable: true,
            min_size: None,
            fullscreen: false,
            title_bar: TitleBar::System,
            transparent: false,
            material: WindowMaterial::None,
            background: None,
        }
    }
}

impl WindowDesc {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    /// The colour of the window where no view draws.
    pub fn background(mut self, color: elg_paint::Color) -> Self {
        self.background = Some(color);

        self
    }

    pub fn size(mut self, width: i32, height: i32) -> Self {
        self.width = width;
        self.height = height;

        self
    }

    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;

        self
    }

    /// What the frame of the window is: with `Hidden` the app draws it, and makes its own controls.
    pub fn title_bar(mut self, title_bar: TitleBar) -> Self {
        self.title_bar = title_bar;

        self
    }

    /// Lets what is behind the window show through where the content is clear.
    pub fn transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;

        self
    }

    /// What the system draws behind the content of a window that shows through.
    pub fn material(mut self, material: WindowMaterial) -> Self {
        self.material = material;

        self
    }

    pub fn min_size(mut self, width: f32, height: f32) -> Self {
        self.min_size = Some(Size::new(width, height));

        self
    }

    /// Asks, once, as the window is made, for it to be fullscreen. Nothing else is done for it:
    /// [`WindowHandle::is_fullscreen`] is false until the platform says the window is.
    pub fn fullscreen(mut self, fullscreen: bool) -> Self {
        self.fullscreen = fullscreen;

        self
    }

    /// What the platform is asked for.
    pub(crate) fn for_platform(&self) -> PlatformWindowDesc {
        PlatformWindowDesc {
            title: self.title.clone(),
            size: (self.width.max(1) as f32, self.height.max(1) as f32),
            min_size: self.min_size.map(|size| (size.width, size.height)),
            resizable: self.resizable,
            fullscreen: self.fullscreen,
            popup: None,
            title_bar: self.title_bar,
            transparent: self.transparent,
            material: self.material,
        }
    }
}

/// What a window asks of its content for one frame.
#[derive(Debug, Clone)]
pub struct FrameRequest {
    /// The window the frame is for.
    pub window: WindowHandle,
    /// The size of the content in points.
    pub size: Size,
    /// Pixels to a point.
    pub scale: f32,
    /// The size of the content in pixels, which is the window's own.
    pub pixel_size: (u32, u32),
    /// The time of the frame, in seconds, as animations see it.
    pub time: f64,
    /// The fonts of the app, if it has been given any.
    pub fonts: Option<Fonts>,
    /// Whether the window is drawn with fewer effects, as on a CPU adapter.
    pub fewer_effects: bool,
    /// The largest side of an image that the device takes, once there is a device.
    pub max_texture_side: Option<u32>,
    /// Whether the window is see-through: it was asked for, or it is a popup. Content that draws
    /// its own background draws none then, so that what is behind the window shows.
    pub see_through: bool,
    /// The colour the window was asked to have where no view draws, if it was.
    pub background: Option<elg_paint::Color>,
}

/// What content gives for a frame.
pub struct Built {
    pub scene: Scene,
    /// Whether another frame is wanted at once, because something animates.
    pub animating: bool,
}

/// What a window shows. This stands in for a view tree until there is one: the app builds a scene for
/// each frame the window needs.
pub trait WindowContent {
    /// Builds the scene of a frame, which is asked for when the window is made, when it changes size
    /// or scale or needs showing again, when [`WindowHandle::request_frame`] asks, and while the last
    /// frame said it animates.
    fn build(&mut self, request: &FrameRequest) -> Built;

    /// Takes what the user did with the window, in the order it was done and before the frame of
    /// the turn is built. Returns whether the window needs a new frame because of it. It is called
    /// as an event handler: an error in it is handled as the app's error handler says, and the events
    /// that follow still come. What it does to state that effects read is seen by them when it has
    /// returned.
    fn input(&mut self, _window: &WindowHandle, _event: &InputEvent) -> bool {
        false
    }

    /// Called each turn once effects have run, before the frames of the turn are made: what
    /// became disabled lets go, what moved is looked at again, and what was waiting for its time
    /// is done. Returns whether the window needs a new frame because of it. Called as an event
    /// handler, like [`input`](Self::input).
    fn update(&mut self, _window: &WindowHandle) -> bool {
        false
    }

    /// When [`update`](Self::update) has something to do that nothing else will wake the app for,
    /// on the clock of [`elg_core::seconds_now`].
    fn next_deadline(&self) -> Option<f64> {
        None
    }

    /// How big the content wants to be, in points, when the room it has is `limit` across and
    /// high: for a window that is made to fit its content, as a popup is. None where the content
    /// does not say.
    fn natural_size(
        &mut self,
        _fonts: Option<elg_ui::Fonts>,
        _window: &WindowHandle,
        _limit: Option<elg_geometry::Size>,
    ) -> Option<elg_geometry::Size> {
        None
    }

    /// Whether pressing at `point` (in points) moves the window: a view there is a drag area.
    fn drags_window_at(&self, _point: elg_geometry::Point) -> bool {
        false
    }

    /// The shape of the mouse pointer that the content wants where it is now, or none while the
    /// pointer is not over the window. Asked once each turn, after the frames are made.
    fn cursor(&self) -> Option<elg_platform::Cursor> {
        None
    }

    /// The tree of the window, for the inspector to show: none where the content is not made of a
    /// tree of views.
    fn inspected(&self) -> Option<elg_ui::InspectedTree> {
        None
    }

    /// The tree that a screen reader is told of the window, which has `title` and is `size` points
    /// across and high: none where the content has nothing to tell.
    fn accessibility(
        &mut self,
        _title: &str,
        _size: (f32, f32),
    ) -> Option<elg_platform::AccessSnapshot> {
        None
    }

    /// Does what a screen reader asked of a node of the tree that was last given. Returns whether
    /// anything was done. Called as an event handler, like [`input`](Self::input).
    fn perform_accessibility(
        &mut self,
        _target: u64,
        _action: &elg_platform::AccessibilityAction,
    ) -> bool {
        false
    }

    /// Gives the content the menu bar of the app and a way to end the run, before the window opens.
    /// Content that draws the bar in its window, or hears the shortcuts of its items, takes it.
    fn attach_menu_bar(&mut self, _bar: &elg_ui::MenuBar, _app: &crate::AppHandle) {}

    /// Whether something changed that a frame has to show, since this was last asked. It is asked
    /// at the start of each turn and again before the frames of the turn are made, so a change that
    /// state makes by itself, with no call to [`WindowHandle::request_frame`], still gets a frame.
    /// Asking clears it.
    fn changed(&mut self) -> bool {
        false
    }
}

/// The state of one window that the app and the loop share. It belongs to the UI thread.
pub(crate) struct WindowState {
    pub presentation: RefCell<WindowPresentation>,
    /// Set to have the window drawn again.
    pub frame_requested: Cell<bool>,
    /// Set to have the window closed, as the user would.
    pub close_requested: Cell<bool>,
    /// Whether the window is open.
    pub open: Cell<bool>,
    pub fullscreen: WindowFullscreen,
    /// What views read of the window: whether it is maximized and active, and its title bar.
    pub facts: WindowFacts,
    /// What the window was asked to do that its title bar does, until the platform is given it.
    pub chrome: RefCell<Vec<ChromeRequest>>,
    /// What its views asked of the host of popups.
    pub popups: PopupRequests,
    pub text_input: TextInputRequests,
    /// The system clipboard, where there is one.
    pub clipboard: Option<Rc<dyn elg_platform::Clipboard>>,
}

/// What the title bar of a window does, which an app can ask of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChromeRequest {
    Minimize,
    ToggleMaximize,
}

/// A window an app can act on. It is cheap to copy, belongs to the UI thread, and does nothing once
/// the window is gone or the app is not running.
#[derive(Clone)]
pub struct WindowHandle {
    state: Option<Rc<WindowState>>,
}

impl std::fmt::Debug for WindowHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.is_none() {
            "WindowHandle(none)"
        } else {
            "WindowHandle"
        })
    }
}

impl Default for WindowHandle {
    fn default() -> Self {
        Self::none()
    }
}

impl PartialEq for WindowHandle {
    fn eq(&self, other: &Self) -> bool {
        match (&self.state, &other.state) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl WindowHandle {
    /// A handle to no window, on which everything does nothing.
    pub fn none() -> Self {
        Self { state: None }
    }

    /// What the views of the window ask for windows of their own through, where the platform has
    /// them.
    pub(crate) fn popup_host(&self) -> Option<Rc<dyn elg_ui::PopupHost>> {
        let state = self.state.as_ref()?;

        state
            .popups
            .supported()
            .then(|| Rc::new(WindowPopups(Rc::downgrade(state))) as Rc<dyn elg_ui::PopupHost>)
    }

    pub(crate) fn of(state: Rc<WindowState>) -> Self {
        Self { state: Some(state) }
    }

    pub fn is_none(&self) -> bool {
        self.state.is_none()
    }

    /// Asks for the window to be drawn again.
    pub fn request_frame(&self) {
        if let Some(state) = &self.state {
            state.frame_requested.set(true);
        }
    }

    /// Closes the window, as the user does. The app quits when its last window closes.
    pub fn close(&self) {
        if let Some(state) = &self.state {
            state.close_requested.set(true);
        }
    }

    /// Whether the window is fullscreen, as the platform last reported, whoever changed it: this
    /// app, the user or the system. False until the platform reports that it is, so also for a
    /// window made fullscreen by its description, and for a handle to no window or to a window that
    /// has closed. Effects and computed values that read it run again when it changes.
    pub fn is_fullscreen(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|state| state.fullscreen.read())
    }

    /// Whether the window is maximized, as the platform reports it. False for a handle to no window
    /// or to one that has closed. Effects and computed values that read it run again when it
    /// changes.
    pub fn is_maximized(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|state| state.facts.maximized())
    }

    /// Whether the window has the keyboard focus: it is the one of the app that is in front. A
    /// tracked read, like [`is_maximized`](Self::is_maximized).
    pub fn is_active(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|state| state.facts.active())
    }

    /// What the frame of the window is, as the window was asked for.
    pub fn title_bar(&self) -> TitleBar {
        self.state
            .as_ref()
            .map_or(TitleBar::System, |state| state.facts.title_bar())
    }

    /// Asks for the window to be fullscreen: the whole of the display it is on, without the
    /// decorations of a window and without changing the display's mode. It does not wait, and does
    /// not fail when the platform refuses: [`is_fullscreen`](Self::is_fullscreen) says how it went.
    /// It is passed to the platform whatever that says, so a refused request can be made again.
    pub fn enter_fullscreen(&self) {
        self.ask_open(|state| state.fullscreen.request(true));
    }

    /// Asks for the window to leave fullscreen. The size and the position it has then are the
    /// platform's to give.
    pub fn leave_fullscreen(&self) {
        self.ask_open(|state| state.fullscreen.request(false));
    }

    /// Asks for the opposite of the request that is still waiting for an answer, or if there is none
    /// of what [`is_fullscreen`](Self::is_fullscreen) says.
    pub fn toggle_fullscreen(&self) {
        self.ask_open(|state| state.fullscreen.toggle());
    }

    /// Asks for the window to be minimized, as the button of its title bar does. Where the window
    /// system has no such thing nothing happens.
    pub fn minimize(&self) {
        self.ask_open(|state| state.chrome.borrow_mut().push(ChromeRequest::Minimize));
    }

    /// Asks for the window to be maximized, or to be as it was if it is: what the zoom button of a
    /// title bar does.
    pub fn toggle_maximized(&self) {
        self.ask_open(|state| {
            state
                .chrome
                .borrow_mut()
                .push(ChromeRequest::ToggleMaximize)
        });
    }

    /// Starts text input in the window: the text the user types, and what the input method is
    /// composing, come as [`InputEvent::TextCommit`] and [`InputEvent::TextComposition`]. `secure`:
    /// what is typed is not to be learned by the system, as for a password. Does nothing for a
    /// window that has closed.
    pub fn start_text_input(&self, secure: bool) {
        self.ask_text_input(TextInputRequest::Start { secure });
    }

    /// Stops what [`start_text_input`](Self::start_text_input) started.
    pub fn stop_text_input(&self) {
        self.ask_text_input(TextInputRequest::Stop);
    }

    /// Says where text is being put, as a rectangle in points of the window's content and where the
    /// cursor is across it, for the system to show what it has for the input next to it.
    pub fn set_text_input_area(&self, area: Rect, cursor: f32) {
        let area = (area.x, area.y, area.width, area.height);

        self.ask_text_input(TextInputRequest::Area { area, cursor });
    }

    /// Puts `text` on the system clipboard. Does nothing for a window that has closed; if the
    /// platform cannot, a warning is logged.
    pub fn set_clipboard_text(&self, text: &str) {
        let Some(clipboard) = self.clipboard() else {
            return;
        };

        if let Err(error) = clipboard.set_text(text) {
            elg_core::log_warning(&format!("could not copy to the clipboard: {error}"));
        }
    }

    /// The text on the system clipboard. None for a window that has closed, where there is no
    /// clipboard or no text on it, or when the platform cannot read it, which logs a warning.
    pub fn clipboard_text(&self) -> Option<String> {
        match self.clipboard()?.text() {
            Ok(text) => text,
            Err(error) => {
                elg_core::log_warning(&format!("could not read the clipboard: {error}"));

                None
            }
        }
    }

    fn clipboard(&self) -> Option<Rc<dyn elg_platform::Clipboard>> {
        let state = self.state.as_ref().filter(|state| state.open.get())?;

        state.clipboard.clone()
    }

    fn ask_text_input(&self, request: TextInputRequest) {
        if let Some(state) = &self.state
            && state.open.get()
        {
            state.text_input.push(request);
        }
    }

    fn ask_open(&self, ask: impl FnOnce(&WindowState)) {
        if let Some(state) = &self.state
            && state.open.get()
        {
            ask(state);
        }
    }

    /// Asks to be told whether the window's frame was presented: `callback` is called once, on the
    /// UI thread, between events and never inside this call, with true if it was and false if the
    /// window was hidden or minimized or closed before the result was known. The frame it is about is
    /// the one the asking turn posts, or the next one when the turn leaves changes for a frame, or
    /// else the last one drawn.
    ///
    /// No platform reports that a frame is on the screen yet: true means it was submitted for
    /// presentation. Callbacks of a window that is still open when the app stops, of a window that
    /// has closed, and of a handle to no window, are dropped without being called.
    pub fn on_presented(&self, callback: impl FnOnce(bool) + 'static) {
        let Some(state) = &self.state else {
            return;
        };

        let callback: Callback = Box::new(callback);

        state.presentation.borrow_mut().ask(callback);
    }
}
