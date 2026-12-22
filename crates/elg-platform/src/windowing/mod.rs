//! The system's windows, through winit.
//!
//! winit hands its event loop's thread to a callback, and the events it delivers are collected in a
//! queue. There are two ways to be run by it:
//!
//! - **Pumped**: Elegance wants to wait for an event with a timeout, poll, and be woken by other
//!   threads, so the loop is pumped one turn at a time, which winit supports on Linux, Windows and
//!   macOS. Windows can only be made from inside a callback, so a request is made and the loop is
//!   pumped until it has been served. [`WinitPlatform::new`]; the tests of windows use it.
//! - **Hosted**: the loop runs the program (`hosted`): [`DesktopLoop`] owns it and calls the
//!   program's turns from `about_to_wait`, and windows are made at once, in the callback that
//!   runs the turn. The platform handle of such a run has no loop.

use crate::{
    Clipboard, Cursor, DropEvent, Event, Handles, InputEvent, Platform, ResizeEdge, TitleBar,
    Waker, Window, WindowDesc, WindowId,
};
use elg_core::{Error, ErrorKind};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::cell::{Cell, RefCell, RefMut};
use std::collections::{HashMap, VecDeque};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
mod access;
mod access_adapter;
mod background;
mod chrome;
mod cloak;
mod color_scheme;
mod composition;
mod compositor;
mod display_clock;
mod hosted;
mod input;
mod live_resize;
mod main_thread;
mod metal_layer;
mod native_menus;
mod popup_window;
#[doc(hidden)]
pub mod synthetic;
mod system_controls;
mod wayland_popups;

pub use hosted::DesktopLoop;

/// Whether a window system can be reached from this process: see `system_has_display`.
pub(crate) fn display_available() -> bool {
    #[cfg(any(windows, target_os = "macos"))]
    {
        true
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    {
        ["DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
    }
}

use crate::translate::key_events;
use input::{Translator, key_of};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::platform::pump_events::{EventLoopExtPumpEvents, PumpStatus};
use winit::window::{Fullscreen, ImePurpose};

/// Whether a platform exists: winit makes one event loop to a process.
static MADE: AtomicBool = AtomicBool::new(false);

/// How long a window gets to be made in. The window system may need turns of the loop before it
/// serves the request.
const TIME_TO_MAKE_A_WINDOW: Duration = Duration::from_secs(5);

/// The longest that a change of a window is held for the next refresh of the display (`Shared::wait_for_refresh`): a
/// refresh of 30 Hz, for a tick that does not come.
const REFRESH_WAIT: Duration = Duration::from_millis(33);

/// What another thread sends the loop: a wake, or what a screen reader did.
enum Wake {
    Plain,
    /// The display refreshed: the windows that wait for the tick of the display clock are told.
    Tick,
    Access(access_adapter::AccessEvent),
    /// An item of the menus that the system shows was chosen, in this window where the system says which.
    Menu {
        window: Option<WindowId>,
        id: u32,
    },
    /// The system's colour scheme changed, where winit does not say so (`color_scheme`): whether it is the dark one
    /// now.
    DarkMode(bool),
}

struct WinitWindow {
    /// The controls that the window system draws over the content, for a window whose content
    /// covers its title bar. None for a window that has none, which is any window but a macOS one with
    /// an integrated title bar. Declared before `window` so it stops watching before the window closes.
    controls: Option<system_controls::SystemControls>,
    /// The visual of DirectComposition that the window's images are shown in, and the swapchain of the copy model that
    /// its frames in step go to (Windows). Declared before `window` so COM targets/swapchains release
    /// before `DestroyWindow`.
    composition: Option<composition::Composition>,
    /// The resizes by hand of the window, while which its frames are shown in step with its size.
    /// Declared before `window` so macOS notification observers unregister before `[NSWindow close]`.
    live_resize: Option<live_resize::LiveResize>,
    /// What the window system keeps of a popup of its own (`popup_window`). Declared before `window`
    /// so popup tracking cleans up before the OS window closes.
    popup: Option<popup_window::PopupWindow>,
    id: WindowId,
    window: winit::window::Window,
    /// Whether the program has shown the window, as winit cannot always say.
    shown: Cell<bool>,
    /// Whether the window is on the screen and kept from being seen (`cloak`) until its first frame is shown.
    cloaked: Cell<bool>,
    /// Where a request to close the window is put, to be told as the user's is.
    closes: Rc<RefCell<Vec<WindowId>>>,
    /// Whether the window system says the window is covered or otherwise cannot be seen.
    occluded: Cell<bool>,
    /// What was last told of whether the window is fullscreen.
    fullscreen_told: Cell<bool>,
    /// What was last told of whether the window is maximized.
    maximized_told: Cell<bool>,
    /// What was last told of whether the window is minimized.
    minimized_told: Cell<bool>,
    /// Whether the program has started text input in the window.
    text_input: Cell<bool>,
    /// What gives the tree of the window to the screen readers of the system.
    /// None for a popup, which screen readers are not told of. Kept AFTER `window` so Windows
    /// delivers `WM_NCDESTROY` before `SubclassingAdapter` drops and avoids corrupting `SetWindowSubclass`.
    access: Option<RefCell<access_adapter::AccessAdapter>>,
    /// The window that this is a popup of, if it is one.
    popup_parent: Option<WindowId>,
    /// Whether the window has a clock: the window system's own (a Wayland compositor's frame callbacks), or else the
    /// display's (`ticks`).
    frame_clock: bool,
    /// The clock of the display that ticks for the window, where the window system gives it none of its own.
    ticks: Option<Rc<display_clock::DisplayClock>>,
    /// A frame was asked for with `expect_frame_due` and the clock has not ticked: the next redraw that winit delivers
    /// is that tick, and not the window being exposed.
    expecting_frame: Cell<bool>,
    /// Where a size that is asked of the window is put, in a program that pumps the loop: see `Shared::size_requests`.
    /// None where the program is run by the loop, whose calls are all made in callbacks.
    deferred_sizes: Option<SizeRequests>,
    /// How the render thread makes the surface of the window, where only the thread of the window can reach what a
    /// surface is made from. Made once, as the window is, on that thread: a layer is added to the view each time one
    /// is asked for, and a view with several lies under the one that is drawn in.
    surface: Option<elg_render::gpu::SurfaceSource>,
}

impl WinitWindow {
    /// Waits until what was presented for the window is in what the window system shows: two refreshes of the display,
    /// by its clock where it has one, and by its rate (or 60 a second) where not.
    /// Whether the window is maximized. A popup never is, and winit is not asked of one: on macOS it answers for a
    /// window without a frame by giving it a title bar and a border for a moment, which moves its content by the
    /// height of the title bar and back each time and cuts off a press that AppKit follows, whose release was lost.
    fn maximized(&self) -> bool {
        self.popup_parent.is_none() && self.window.is_maximized()
    }

    fn wait_until_composed(&self) {
        const REFRESHES: u32 = 2;

        if let Some(ticks) = &self.ticks {
            ticks.wait_refreshes(u64::from(REFRESHES), std::time::Duration::from_millis(100));

            return;
        }

        let millihertz = self
            .refresh_millihertz()
            .filter(|rate| *rate >= 1_000)
            .unwrap_or(60_000);

        std::thread::sleep(std::time::Duration::from_secs_f64(
            f64::from(REFRESHES) * 1_000.0 / f64::from(millihertz),
        ));
    }
}

/// The sizes that a program asked of its windows, in points, and have not been asked of the window system.
type SizeRequests = Rc<RefCell<Vec<(WindowId, (f32, f32))>>>;

/// The direction winit resizes in for an edge.
fn resize_direction(edge: ResizeEdge) -> winit::window::ResizeDirection {
    use winit::window::ResizeDirection;

    match edge {
        ResizeEdge::Top => ResizeDirection::North,
        ResizeEdge::Bottom => ResizeDirection::South,
        ResizeEdge::Left => ResizeDirection::West,
        ResizeEdge::Right => ResizeDirection::East,
        ResizeEdge::TopLeft => ResizeDirection::NorthWest,
        ResizeEdge::TopRight => ResizeDirection::NorthEast,
        ResizeEdge::BottomLeft => ResizeDirection::SouthWest,
        ResizeEdge::BottomRight => ResizeDirection::SouthEast,
    }
}

/// The shape winit shows for a cursor.
fn cursor_icon(cursor: Cursor) -> winit::window::CursorIcon {
    use winit::window::CursorIcon;

    match cursor {
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Text => CursorIcon::Text,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Move => CursorIcon::Move,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::ResizeHorizontal => CursorIcon::EwResize,
        Cursor::ResizeVertical => CursorIcon::NsResize,
        Cursor::ResizeNwse => CursorIcon::NwseResize,
        Cursor::ResizeNesw => CursorIcon::NeswResize,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
    }
}

impl Window for WinitWindow {
    fn id(&self) -> WindowId {
        self.id
    }

    fn pixel_size(&self) -> (u32, u32) {
        let size = self.window.inner_size();

        (size.width, size.height)
    }

    fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
    }

    fn position(&self) -> Option<(i32, i32)> {
        let at = self.window.outer_position().ok()?;

        Some((at.x, at.y))
    }

    fn refresh_millihertz(&self) -> Option<u32> {
        self.window.current_monitor()?.refresh_rate_millihertz()
    }

    fn visible(&self) -> bool {
        self.shown.get() && !self.occluded.get() && !self.window.is_minimized().unwrap_or(false)
    }

    fn dark_mode(&self) -> Option<bool> {
        self.window
            .theme()
            .map(|theme| theme == winit::window::Theme::Dark)
            .or_else(color_scheme::dark)
    }

    fn set_title(&self, title: &str) {
        self.window.set_title(title);
    }

    fn show(&self) {
        // Put on the screen unseen, and drawn in since: it is let be seen.
        if self.cloaked.replace(false) {
            self.wait_until_composed();
            cloak::set_cloaked(&self.window, false);

            return;
        }

        if self.shown.replace(true) {
            return;
        }

        // What was drawn in it while it was hidden reaches the window system before it is shown, so that it comes up
        // with it, in the window system's animation of a window that opens.
        if !cloak::shown_with_its_frame(&self.window) {
            elg_core::elg_zone!("wait until the window system has the first frame");

            self.wait_until_composed();
        }

        self.window.set_visible(true);
        background::shown(&self.window);

        if let Some(popup) = &self.popup {
            popup.shown();
        }
    }

    fn set_background(&self, color: elg_paint::Color) {
        background::set(&self.window, color);
    }

    fn hands_first_frame_over(&self) -> bool {
        !self.shown.get()
            && self
                .composition
                .as_ref()
                .is_some_and(|composition| composition.copies_frames())
    }

    fn show_unseen(&self) {
        // Where what is drawn in a hidden window is kept, it is drawn in hidden, and nothing is done here.
        if self.shown.get() || !cloak::draws_only_on_the_screen(&self.window) {
            return;
        }

        self.shown.set(true);
        self.cloaked.set(cloak::set_cloaked(&self.window, true));
        self.window.set_visible(true);
    }

    fn hide(&self) {
        self.shown.set(false);

        if self.cloaked.replace(false) {
            cloak::set_cloaked(&self.window, false);
        }

        // In the window system's animation of a window that closes: it is hidden before what it shows is let go of.
        self.window.set_visible(false);
    }

    fn hands_frames_over(&self) -> bool {
        let live_resize = self
            .live_resize
            .as_ref()
            .is_some_and(|resize| resize.active());
        let copied = live_resize::in_modal_loop(&self.window)
            && self
                .composition
                .as_ref()
                .is_some_and(|composition| composition.takes_frames());

        live_resize || copied
    }

    fn frames_in_step(&self) -> bool {
        let modal = live_resize::in_modal_loop(&self.window);

        // Asked at each turn and for each frame: the composition learns here that the loop is over.
        if let Some(composition) = &self.composition {
            composition.set_stepping(modal);
        }

        modal
            || live_resize::sync_requested(&self.window)
            || self
                .live_resize
                .as_ref()
                .is_some_and(|resize| resize.active())
    }

    fn has_frame_clock(&self) -> bool {
        self.frame_clock
    }

    fn expect_frame_due(&self) {
        if !self.frame_clock {
            return;
        }

        self.expecting_frame.set(true);

        // The display's clock ticks at its next refresh, and the window is told then.
        if let Some(ticks) = &self.ticks {
            ticks.want();

            return;
        }

        // winit asks the compositor for a frame callback with the next commit of the surface, which the render thread
        // makes with the frame that is posted after this, and delivers the redraw that is asked for only after the
        // callback has come: that redraw is the tick.
        self.window.pre_present_notify();
        self.window.request_redraw();
    }

    fn request_size(&self, size: (f32, f32)) {
        // Asked of the window system in the next callback, where the events that it raises are told.
        if let Some(deferred) = &self.deferred_sizes {
            deferred.borrow_mut().push((self.id, size));

            return;
        }

        let size = LogicalSize::new(f64::from(size.0), f64::from(size.1));

        // The system may do otherwise, and says what it did with a resize event.
        let _ = self.window.request_inner_size(size);
    }

    fn request_fullscreen(&self, fullscreen: bool) {
        // On the display the window is on, as it is: no video mode is chosen, so no display changes
        // its mode.
        let mode = fullscreen.then_some(Fullscreen::Borderless(None));

        self.window.set_fullscreen(mode);
    }

    fn request_minimize(&self) {
        self.window.set_minimized(true);
    }

    fn request_toggle_maximize(&self) {
        self.window.set_maximized(!self.maximized());
    }

    fn is_maximized(&self) -> bool {
        self.maximized()
    }

    fn request_drag_move(&self) {
        // Refused where the system does not know the press: nothing to do then.
        let _ = self.window.drag_window();
    }

    fn request_drag_resize(&self, edge: ResizeEdge) {
        let _ = self.window.drag_resize_window(resize_direction(edge));
    }

    fn set_cursor(&self, cursor: Cursor) {
        self.window.set_cursor(cursor_icon(cursor));
    }

    fn request_attention(&self, critical: bool) {
        self.window.request_user_attention(Some(if critical {
            winit::window::UserAttentionType::Critical
        } else {
            winit::window::UserAttentionType::Informational
        }));
    }

    fn start_text_input(&self, secure: bool) {
        self.text_input.set(true);
        self.window.set_ime_allowed(true);
        self.window.set_ime_purpose(if secure {
            ImePurpose::Password
        } else {
            ImePurpose::Normal
        });
    }

    fn stop_text_input(&self) {
        self.text_input.set(false);
        self.window.set_ime_allowed(false);
    }

    fn set_text_input_area(&self, area: (f32, f32, f32, f32), cursor: f32) {
        // winit takes the place of the cursor itself, which is where the system puts what it shows.
        self.window.set_ime_cursor_area(
            LogicalPosition::new(f64::from(area.0 + cursor), f64::from(area.1)),
            LogicalSize::new(1.0, f64::from(area.3)),
        );
    }

    fn title_bar_double_click(&self) -> crate::controls::DoubleClick {
        system_controls::double_click()
    }

    fn system_controls_frame(&self) -> elg_geometry::Rect {
        self.controls.as_ref().map_or_else(
            elg_geometry::Rect::default,
            system_controls::SystemControls::frame,
        )
    }

    fn request_close(&self) {
        // winit has no call for this: the program is told, as it is when the user asks.
        self.closes.borrow_mut().push(self.id);
    }

    fn handles(&self) -> Result<Handles, Error> {
        let display = self
            .window
            .display_handle()
            .map_err(|e| Error::gpu(format!("the window has no display handle: {e}")))?;
        let window = self
            .window
            .window_handle()
            .map_err(|e| Error::gpu(format!("the window has no window handle: {e}")))?;

        Ok(Handles {
            display: display.as_raw(),
            window: window.as_raw(),
            surface: self.surface.clone(),
            step: self
                .composition
                .as_ref()
                .map(|composition| composition.step()),
        })
    }
}

/// What winit's handler and the platform both reach. Each part is behind a cell of its own, borrowed for an
/// instant and never across a call into anything else, so that the platform can be used from inside a callback
/// (a turn of the app that a callback runs) without a borrow of the whole state in the way.
#[derive(Default)]
struct Shared {
    /// The windows by the program's id, as the handler reaches them: the platform keeps clones of these.
    windows: RefCell<HashMap<WindowId, Rc<WinitWindow>>>,
    by_winit: RefCell<HashMap<winit::window::WindowId, WindowId>>,
    /// Windows asked for and not made yet.
    requests: RefCell<Vec<(WindowId, WindowDesc)>>,
    /// What came of each request: the window, or why there is none.
    made: RefCell<HashMap<WindowId, Result<Rc<WinitWindow>, Error>>>,
    events: RefCell<VecDeque<Event>>,
    /// Windows that were asked to close from the program.
    closes: Rc<RefCell<Vec<WindowId>>>,
    /// Sizes that a program that pumps the loop asked of its windows, to be asked of the window system inside the next
    /// callback. A change made between two pumps raises its events with no handler installed, and macOS drops them
    /// (winit has none to give them to); made inside a callback they are queued and told.
    size_requests: SizeRequests,
    /// Whether the program pumps the loop (`WinitPlatform::new`) and is not run by it.
    pumped: Cell<bool>,
    translator: RefCell<Translator>,
    /// How the screen readers reach the loop.
    proxy: Option<EventLoopProxy<Wake>>,
    /// The clock of the display, for the windows that the window system gives no clock of its own; none where the
    /// system has no source of ticks.
    display_clock: Option<Rc<display_clock::DisplayClock>>,
    /// The window that has the keyboard, which an item of the app's menus is chosen in, and the last that was given
    /// menus, where none has it.
    focused: Cell<Option<WindowId>>,
    menus_of: Cell<Option<WindowId>>,
    /// The loop of the callback that is running, for as long as it runs (see `hosted::ActiveScope`): a
    /// program that is run by the loop makes its windows with it.
    active: Cell<Option<NonNull<ActiveEventLoop>>>,
}

/// The clock of the display, whose ticks wake the loop through `proxy`; none where the system has no source of them,
/// and none on Wayland, whose compositor tells each window when to draw (its frame callbacks).
fn display_clock(
    proxy: &EventLoopProxy<Wake>,
    wayland: bool,
) -> Option<Rc<display_clock::DisplayClock>> {
    if wayland {
        return None;
    }

    let proxy = std::sync::Mutex::new(proxy.clone());

    display_clock::DisplayClock::new(move || {
        if let Ok(proxy) = proxy.lock() {
            let _ = proxy.send_event(Wake::Tick);
        }
    })
    .map(Rc::new)
}

/// What winit calls into: the shared parts, and nothing of its own.
struct Handler(Rc<Shared>);

impl Shared {
    /// What the user did with the window, as the event of winit says.
    fn input_events(&self, window: WindowId, event: &WindowEvent) -> Vec<InputEvent> {
        let known = self.windows.borrow().get(&window).cloned();
        let scale = known.as_ref().map_or(1.0, |w| w.window.scale_factor());
        let text_input = known.as_ref().is_some_and(|w| w.text_input.get());

        match event {
            WindowEvent::KeyboardInput {
                event: key,
                is_synthetic,
                ..
            } => {
                let pressed = key.state == ElementState::Pressed;

                if !input::key_is_told(pressed, *is_synthetic) {
                    return Vec::new();
                }

                let location = key.location;
                let by_meaning = key.key_without_modifiers();

                key_events(
                    pressed,
                    key_of(&by_meaning, location),
                    key.repeat,
                    key.text.as_deref(),
                    text_input,
                    self.translator.borrow().modifiers(),
                )
            }
            _ => self.translator.borrow_mut().translate(
                window,
                scale,
                event,
                elg_core::seconds_now(),
            ),
        }
    }
}

impl Shared {
    /// The program's id of the window that winit names, if its frames are shown in step with what the window system
    /// changes of it now.
    fn in_step(&self, winit_id: winit::window::WindowId) -> Option<WindowId> {
        let id = self.by_winit.borrow().get(&winit_id).copied()?;
        let window = self.windows.borrow().get(&id).cloned()?;

        window.frames_in_step().then_some(id)
    }

    /// Tells the window manager, of each window whose new size it waits to be told of, that it is drawn: after the frame
    /// of the size was shown in step, and at the end of each turn, so that it never waits on a request that no frame
    /// answers.
    fn answer_sync_requests(&self) {
        for window in self.windows.borrow().values() {
            live_resize::answer_sync_request(&window.window);
        }
    }

    /// After a frame was shown in step with a change of a window, holds the window system until a refresh of the
    /// display came since the last change went on (`DisplayClock::pace_change`): it then gives no more than one change
    /// for each refresh, and the frames of the others, which no refresh would show, are not drawn. Where the display
    /// has no clock here (Wayland, X11), nothing waits.
    fn wait_for_refresh(&self) {
        if let Some(clock) = &self.display_clock {
            clock.pace_change(REFRESH_WAIT);
        }
    }

    /// Whether the window system runs a loop of its own for one of the windows now (a move or a resize by hand), in which
    /// the program's loop does not turn: its turns are then run as what is delivered comes.
    fn in_modal_loop(&self) -> bool {
        self.windows
            .borrow()
            .values()
            .any(|window| live_resize::in_modal_loop(&window.window))
    }

    /// The display refreshed: each window that waited for the tick is told that its next frame is due.
    fn tick(&self) {
        let Some(clock) = &self.display_clock else {
            return;
        };

        let due: Vec<WindowId> = self
            .windows
            .borrow()
            .iter()
            .filter(|(_, window)| window.ticks.is_some() && window.expecting_frame.replace(false))
            .map(|(id, _)| *id)
            .collect();

        clock.ticked(!due.is_empty());
        self.events
            .borrow_mut()
            .extend(due.into_iter().map(Event::FrameDue));
    }

    /// An item of the menus was chosen: told to the window it was chosen in, where the system says, and otherwise to
    /// the one that has the keyboard. With no window, there is nothing to tell it to.
    /// The system's colour scheme changed where winit does not say so: every window is told, as winit tells each of
    /// a change of its theme.
    fn dark_mode_changed(&self, dark: bool) {
        let windows: Vec<WindowId> = self.windows.borrow().keys().copied().collect();

        self.events.borrow_mut().extend(
            windows
                .into_iter()
                .map(|window| Event::DarkModeChanged { window, dark }),
        );
    }

    fn menu_chosen(&self, window: Option<WindowId>, id: u32) {
        let window = window
            .or(self.focused.get())
            .or(self.menus_of.get())
            .filter(|window| self.windows.borrow().contains_key(window));

        if let Some(window) = window {
            self.events
                .borrow_mut()
                .push_back(Event::MenuChosen { window, id });
        }
    }

    /// What a screen reader did, as events of the program.
    fn access_event(&self, event: access_adapter::AccessEvent) {
        let Some(window) = self.by_winit.borrow().get(&event.window).copied() else {
            return;
        };

        match event.request {
            access_adapter::AccessRequest::InitialTree => {
                self.events
                    .borrow_mut()
                    .push_back(Event::AccessibilityRequested(window));
            }
            access_adapter::AccessRequest::Deactivated => {
                self.events
                    .borrow_mut()
                    .push_back(Event::AccessibilityEnded(window));
            }
            access_adapter::AccessRequest::Action(request) => {
                if let Some((target, action)) = access::action_of(&request) {
                    self.events.borrow_mut().push_back(Event::AccessRequested {
                        window,
                        target,
                        action,
                    });
                }
            }
        }
    }

    /// Makes the window `id` asks for, hidden, and puts it among the windows the handler knows. It needs the
    /// active loop of winit, which a callback has and the program otherwise has not.
    fn make_window(
        &self,
        event_loop: &ActiveEventLoop,
        id: WindowId,
        desc: &WindowDesc,
    ) -> Result<Rc<WinitWindow>, Error> {
        let mut attributes = winit::window::Window::default_attributes()
            .with_title(desc.title.clone())
            .with_inner_size(LogicalSize::new(
                f64::from(desc.size.0),
                f64::from(desc.size.1),
            ))
            .with_resizable(desc.resizable)
            .with_visible(false)
            .with_fullscreen(desc.fullscreen.then_some(Fullscreen::Borderless(None)));

        if let Some((width, height)) = desc.min_size
            && width.is_finite()
            && height.is_finite()
        {
            attributes = attributes.with_min_inner_size(LogicalSize::new(
                f64::from(width.max(0.0)),
                f64::from(height.max(0.0)),
            ));
        }

        // What `outer_position` said of a window, given back as it was.
        if let Some((x, y)) = desc.position {
            attributes = attributes.with_position(winit::dpi::PhysicalPosition::new(x, y));
        }

        // A popup has no frame and shows through, as it is its own kind of window (`popup_window`).
        let parent = match desc.popup {
            Some(popup) => Some(
                self.windows
                    .borrow()
                    .get(&popup.parent)
                    .cloned()
                    .ok_or_else(|| {
                        Error::gpu("the parent of a popup is not a window".to_string())
                    })?,
            ),
            None => None,
        };

        if let (Some(popup), Some(parent)) = (desc.popup, &parent) {
            attributes = popup_window::attributes(attributes, popup, &parent.window, event_loop);

            if wayland_popups::is_wayland_active(event_loop) {
                attributes = wayland_popups::attributes(attributes, parent.window.id(), desc.size);
            }
        } else {
            attributes = chrome::apply(attributes, desc);
        }

        match event_loop.create_window(attributes) {
            Ok(window) => {
                // A tooltip is only looked at: the pointer goes through it to the window below,
                // so that it does not leave the view that the tooltip is for.
                if desc.popup.is_some_and(|popup| popup.tooltip) {
                    let _ = window.set_cursor_hittest(false);
                }

                let popup = parent
                    .as_ref()
                    .map(|parent| popup_window::PopupWindow::made(&window, &parent.window));

                // Before the window is shown; it is not, and nothing is asked of a screen reader
                // until it asks.
                let access = self
                    .proxy
                    .clone()
                    .filter(|_| desc.popup.is_none())
                    .and_then(|proxy| access_adapter::AccessAdapter::new(&window, proxy));

                // The content of this window covers its title bar, and the system's controls are
                // over it: they are put where they were asked to go.
                let controls = (desc.title_bar == TitleBar::Integrated && desc.popup.is_none())
                    .then(|| {
                        system_controls::SystemControls::new(&window, desc.system_controls_position)
                    })
                    .flatten();

                let metal = window
                    .window_handle()
                    .ok()
                    .and_then(|handle| metal_layer::layer_of(handle.as_raw()));
                // Windows: a visual that the images are shown in, and a way for frames in step around it.
                let composition = composition::Composition::new(
                    &window,
                    desc.transparent || desc.popup.is_some(),
                );
                let surface = metal
                    .as_ref()
                    .map(|metal| metal.source.clone())
                    .or_else(|| composition.as_ref().map(|composition| composition.source()));

                // While the person resizes the window, its images are shown in the window system's transaction, which
                // the thread of the window commits with the new size.
                let live_resize = metal.and_then(|metal| {
                    live_resize::LiveResize::new(&window, move |resizing| {
                        metal.present_with_window(resizing)
                    })
                });

                // A compositor's frame callbacks are the clock of a window of Wayland; elsewhere the display's is.
                let wayland = wayland_popups::is_wayland_active(event_loop);
                let ticks = if wayland {
                    None
                } else {
                    self.display_clock.clone()
                };

                let made = Rc::new(WinitWindow {
                    id,
                    window,
                    shown: Cell::new(false),
                    cloaked: Cell::new(false),
                    closes: self.closes.clone(),
                    occluded: Cell::new(false),
                    fullscreen_told: Cell::new(false),
                    maximized_told: Cell::new(false),
                    minimized_told: Cell::new(false),
                    text_input: Cell::new(false),
                    access: access.map(RefCell::new),
                    popup_parent: desc.popup.map(|popup| popup.parent),
                    popup,
                    frame_clock: wayland || ticks.is_some(),
                    ticks,
                    expecting_frame: Cell::new(false),
                    deferred_sizes: self.pumped.get().then(|| self.size_requests.clone()),
                    controls,
                    surface,
                    live_resize,
                    composition,
                });

                self.by_winit.borrow_mut().insert(made.window.id(), id);
                self.windows.borrow_mut().insert(id, made.clone());

                Ok(made)
            }
            Err(error) => Err(Error::gpu(format!("could not make a window: {error}"))),
        }
    }

    /// Makes the windows that were asked for. It needs the active loop, which only callbacks have.
    fn serve(&self, event_loop: &ActiveEventLoop) {
        // Taken first: a borrow in the head of a `for` lasts for the whole loop, across making each window.
        let asked = std::mem::take(&mut *self.requests.borrow_mut());

        for (id, desc) in asked {
            let result = self.make_window(event_loop, id, &desc);

            self.made.borrow_mut().insert(id, result);
        }

        self.ask_for_sizes();
        self.tell_fullscreen_changes();
        self.tell_maximized_changes();
        self.tell_minimized_changes();
        self.tell_drops_complete();
        self.place_system_controls();
    }

    /// Asks the window system for the sizes that the program asked of its windows since the loop was last pumped.
    fn ask_for_sizes(&self) {
        let asked = std::mem::take(&mut *self.size_requests.borrow_mut());

        for (id, size) in asked {
            let known = self.windows.borrow().get(&id).cloned();

            if let Some(known) = known {
                let size = LogicalSize::new(f64::from(size.0), f64::from(size.1));

                // The system may do otherwise, and says what it did with a resize event.
                let _ = known.window.request_inner_size(size);
            }
        }
    }

    /// The window system lays its title bar out again when it chooses, and puts its controls where it
    /// likes: they are put back where they were asked to be, at every turn. A control that is
    /// where it should be is not touched.
    fn place_system_controls(&self) {
        for window in self.windows.borrow().values() {
            if let Some(controls) = &window.controls {
                controls.place();
            }
        }
    }

    /// The end of a drop of files: winit tells each file, and not that there are no more, so it
    /// is told once the events that came together have all been seen.
    fn tell_drops_complete(&self) {
        for window in self.translator.borrow_mut().finish_drops() {
            self.events.borrow_mut().push_back(Event::Input {
                window,
                event: InputEvent::Drop(DropEvent::Complete),
            });
        }
    }

    /// winit has no event for a window becoming fullscreen or leaving it, so each window is asked
    /// whenever the loop turns, and what differs from what was last told is told. Where the window
    /// system confirms the change (Wayland) this is what it did; where winit answers with what was
    /// asked for until the window system acts (X11), it is that.
    /// A window system that does not say a window was minimized by telling that it cannot be seen
    /// is asked, as it is for fullscreen, and what changed is told as a change of visibility.
    fn tell_minimized_changes(&self) {
        let mut changes: Vec<(WindowId, bool)> = Vec::new();

        for (id, window) in self.windows.borrow().iter() {
            let now = window.window.is_minimized().unwrap_or(false);

            if window.minimized_told.replace(now) != now {
                changes.push((*id, !now && !window.occluded.get()));
            }
        }

        changes.sort_by_key(|(id, _)| *id);

        self.events.borrow_mut().extend(
            changes
                .into_iter()
                .map(|(window, visible)| Event::VisibilityChanged { window, visible }),
        );
    }

    /// winit has no event for a window being maximized either, and so it is asked as fullscreen is.
    fn tell_maximized_changes(&self) {
        let mut changes: Vec<(WindowId, bool)> = Vec::new();

        for (id, window) in self.windows.borrow().iter() {
            let now = window.maximized();

            if window.maximized_told.replace(now) != now {
                changes.push((*id, now));
            }
        }

        changes.sort_by_key(|(id, _)| *id);

        self.events.borrow_mut().extend(
            changes
                .into_iter()
                .map(|(window, maximized)| Event::MaximizedChanged { window, maximized }),
        );
    }

    fn tell_fullscreen_changes(&self) {
        let mut changes: Vec<(WindowId, bool)> = Vec::new();

        for (id, window) in self.windows.borrow().iter() {
            let now = window.window.fullscreen().is_some();

            if window.fullscreen_told.replace(now) != now {
                changes.push((*id, now));
            }
        }

        // In the order the windows were made, so that what is told does not depend on the map.
        changes.sort_by_key(|(id, _)| *id);

        self.events.borrow_mut().extend(
            changes
                .into_iter()
                .map(|(window, fullscreen)| Event::FullscreenChanged { window, fullscreen }),
        );
    }
}

impl ApplicationHandler<Wake> for Handler {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.0.serve(event_loop);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, _cause: winit::event::StartCause) {
        self.0.serve(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Wake) {
        match event {
            Wake::Plain => self.0.events.borrow_mut().push_back(Event::Wake),
            Wake::Tick => self.0.tick(),
            Wake::Access(event) => self.0.access_event(event),
            Wake::Menu { window, id } => self.0.menu_chosen(window, id),
            Wake::DarkMode(dark) => self.0.dark_mode_changed(dark),
        }

        self.0.serve(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.0.serve(event_loop);
    }

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        winit_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        let shared = &self.0;
        let Some(window) = shared.by_winit.borrow().get(&winit_id).copied() else {
            return;
        };

        // The adapter of the window sees every event of it, before the program does.
        let known = shared.windows.borrow().get(&window).cloned();

        if let Some(known) = &known
            && let Some(access) = &known.access
        {
            access.borrow_mut().process_event(&known.window, &event);
        }

        let inputs = shared.input_events(window, &event);

        shared.events.borrow_mut().extend(
            inputs
                .into_iter()
                .map(|event| Event::Input { window, event }),
        );

        let mapped = match event {
            WindowEvent::Resized(size) => Some(Event::Resized {
                window,
                pixel_size: (size.width, size.height),
            }),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => Some(Event::ScaleChanged {
                window,
                scale: scale_factor as f32,
            }),
            WindowEvent::Moved(_) => Some(Event::Moved(window)),
            WindowEvent::CloseRequested => Some(Event::CloseRequested(window)),
            WindowEvent::Focused(focused) => {
                if focused {
                    shared.focused.set(Some(window));
                } else if shared.focused.get() == Some(window) {
                    shared.focused.set(None);
                }

                Some(Event::FocusChanged { window, focused })
            }
            WindowEvent::Occluded(occluded) => {
                if let Some(known) = &known {
                    known.occluded.set(occluded);
                }

                Some(Event::VisibilityChanged {
                    window,
                    visible: !occluded,
                })
            }
            // The redraw that follows a frame that was asked for is the compositor's tick; any other is the window
            // being exposed. A window that the display's clock ticks for is told of the tick on its own.
            WindowEvent::RedrawRequested => {
                let ticked = known.as_ref().is_some_and(|known| {
                    known.ticks.is_none() && known.expecting_frame.replace(false)
                });

                Some(if ticked {
                    Event::FrameDue(window)
                } else {
                    Event::Exposed(window)
                })
            }
            WindowEvent::ThemeChanged(theme) => Some(Event::DarkModeChanged {
                window,
                dark: theme == winit::window::Theme::Dark,
            }),
            _ => None,
        };

        shared.events.borrow_mut().extend(mapped);
    }
}

/// Lets another platform be made when it is dropped, which is after everything the platform holds.
struct Made;

impl Drop for Made {
    fn drop(&mut self) {
        MADE.store(false, Ordering::SeqCst);
    }
}

/// The window an event is about, if it is about one.
fn event_window(event: &Event) -> Option<WindowId> {
    match event {
        Event::Quit | Event::Wake => None,
        Event::Exposed(window)
        | Event::FrameDue(window)
        | Event::Moved(window)
        | Event::CloseRequested(window)
        | Event::Resized { window, .. }
        | Event::ScaleChanged { window, .. }
        | Event::FocusChanged { window, .. }
        | Event::VisibilityChanged { window, .. }
        | Event::DarkModeChanged { window, .. }
        | Event::FullscreenChanged { window, .. }
        | Event::MaximizedChanged { window, .. }
        | Event::Input { window, .. }
        | Event::AccessibilityRequested(window)
        | Event::AccessibilityEnded(window)
        | Event::AccessRequested { window, .. }
        | Event::MenuChosen { window, .. } => Some(*window),
    }
}

/// The system clipboard through arboard, made when it is first used: that may fail where there is no
/// display, and the text is served by the process that set it, so it is kept.
#[derive(Default)]
struct WinitClipboard {
    inner: RefCell<Option<arboard::Clipboard>>,
}

impl WinitClipboard {
    /// The clipboard of arboard, made if it was not.
    fn open(&self) -> Result<RefMut<'_, arboard::Clipboard>, Error> {
        let mut inner = self.inner.borrow_mut();

        if inner.is_none() {
            let made = arboard::Clipboard::new().map_err(|error| {
                Error::platform(format!("could not open the clipboard: {error}"))
            })?;

            *inner = Some(made);
        }

        Ok(RefMut::map(inner, |inner| {
            inner.as_mut().expect("made above")
        }))
    }
}

impl Clipboard for WinitClipboard {
    fn text(&self) -> Result<Option<String>, Error> {
        match self.open()?.get_text() {
            Ok(text) => Ok(Some(text)),
            // Nothing, or something that is not text, is no text.
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(Error::platform(format!(
                "could not read the clipboard: {error}"
            ))),
        }
    }

    fn set_text(&self, text: &str) -> Result<(), Error> {
        self.open()?
            .set_text(text)
            .map_err(|error| Error::platform(format!("could not set the clipboard: {error}")))
    }
}

/// The platform: one event loop, and the windows made in it.
pub struct WinitPlatform {
    // The windows are dropped before the loop they were made in, and the claim on the process's
    // one event loop is let go of last.
    /// The windows this platform has been given, which it lends out as `&dyn Window`: the handler has
    /// clones of the same ones.
    windows: HashMap<WindowId, Rc<WinitWindow>>,
    shared: Rc<Shared>,
    /// The loop that is pumped; none for the platform of a program that the loop runs (`hosted`).
    event_loop: Option<EventLoop<Wake>>,
    proxy: EventLoopProxy<Wake>,
    next_id: u32,
    /// Made when it is first asked for.
    clipboard: Option<Rc<WinitClipboard>>,
    /// What the display is, asked when the loop was made.
    display: DisplayFacts,
    _made: Rc<Made>,
}

/// What the loop says of the display, asked once when it is made: a loop that runs the program cannot be
/// asked later, and the answers do not change.
#[derive(Debug, Clone, Copy)]
struct DisplayFacts {
    wayland: bool,
    /// Wayland popups can be windows of their own: the compositor has `xdg_wm_base` 3 or later and
    /// `ELG_POPUP_WINDOWS` does not say no.
    wayland_popups: bool,
}

impl DisplayFacts {
    fn of(event_loop: &EventLoop<Wake>) -> Self {
        Self {
            wayland: wayland_popups::is_wayland(event_loop),
            wayland_popups: wayland_popups::allowed(event_loop),
        }
    }
}

impl WinitPlatform {
    /// Makes the platform. There is one to a process: a second fails while the first exists.
    pub fn new() -> Result<Self, Error> {
        let (event_loop, mut platform) = Self::make()?;

        platform.event_loop = Some(event_loop);
        platform.shared.pumped.set(true);

        Ok(platform)
    }

    /// Makes the platform and its loop, which belong to one claim of the process's one loop. The
    /// platform has no loop yet: it is pumped if it is given one, and hosted if it is not.
    fn make() -> Result<(EventLoop<Wake>, Self), Error> {
        // winit panics for a loop made on another thread: it is refused before it is asked, as the misuse that it is.
        if !main_thread::is_main_thread() {
            return Err(Error::new(
                ErrorKind::Usage,
                "App::run() must be called on the process's main thread",
            ));
        }

        if MADE.swap(true, Ordering::SeqCst) {
            return Err(Error::gpu("a platform already exists in this process"));
        }

        // Held from here, so that the claim is let go of if building the loop fails or panics, as
        // winit does where it is made on the wrong thread.
        let made = Rc::new(Made);

        let mut builder = EventLoop::<Wake>::with_user_event();

        // The app's menus are made by the platform (native_menus): winit's own, which it puts up as the app starts,
        // would take their place.
        #[cfg(target_os = "macos")]
        winit::platform::macos::EventLoopBuilderExtMacOS::with_default_menu(&mut builder, false);

        let event_loop = builder
            .build()
            .map_err(|error| Error::gpu(format!("could not start the event loop: {error}")))?;

        let proxy = event_loop.create_proxy();
        let display = DisplayFacts::of(&event_loop);
        let chooser = std::sync::Mutex::new(proxy.clone());
        let scheme = std::sync::Mutex::new(proxy.clone());

        color_scheme::follow(move |dark| {
            if let Ok(proxy) = scheme.lock() {
                let _ = proxy.send_event(Wake::DarkMode(dark));
            }
        });

        native_menus::set_chooser(Rc::new(move |window, id| {
            if let Ok(proxy) = chooser.lock() {
                let _ = proxy.send_event(Wake::Menu { window, id });
            }
        }));

        let platform = Self {
            windows: HashMap::new(),
            shared: Rc::new(Shared {
                proxy: Some(proxy.clone()),
                display_clock: display_clock(&proxy, display.wayland),
                ..Shared::default()
            }),
            event_loop: None,
            proxy,
            next_id: 1,
            clipboard: None,
            display,
            _made: made,
        };

        Ok((event_loop, platform))
    }

    /// Turns the requests to close that the program made into events.
    fn collect_closes(&mut self) {
        let closes: Vec<WindowId> = self
            .shared
            .closes
            .borrow_mut()
            .drain(..)
            .filter(|window| self.windows.contains_key(window))
            .collect();

        self.shared
            .events
            .borrow_mut()
            .extend(closes.into_iter().map(Event::CloseRequested));
    }

    /// Lets winit deliver what it has, waiting at most `timeout`.
    fn pump(&mut self, timeout: Option<Duration>) {
        // What the loop that runs the program delivers is already in the queue.
        let Some(event_loop) = self.event_loop.as_mut() else {
            return;
        };

        let mut handler = Handler(self.shared.clone());
        let status = event_loop.pump_app_events(timeout, &mut handler);

        if let PumpStatus::Exit(_) = status {
            self.shared.events.borrow_mut().push_back(Event::Quit);
        }
    }
}

impl WinitPlatform {
    /// Where the window is on the screen in pixels, as `(x, y)` of its outer corner, if the window
    /// system says. For tests of what is placed.
    #[doc(hidden)]
    pub fn outer_position_of(&self, window: WindowId) -> Option<(i32, i32)> {
        let at = self.windows.get(&window)?.window.outer_position().ok()?;

        Some((at.x, at.y))
    }

    /// The same for the corner of the part of the window that has content.
    #[doc(hidden)]
    pub fn inner_position_of(&self, window: WindowId) -> Option<(i32, i32)> {
        let at = self.windows.get(&window)?.window.inner_position().ok()?;

        Some((at.x, at.y))
    }

    /// Asks the window system to give the window the keyboard focus, which is what real keys go to on systems that
    /// do not follow the pointer. For tests that make input.
    #[doc(hidden)]
    pub fn focus_window_of(&self, window: WindowId) {
        if let Some(known) = self.windows.get(&window) {
            known.window.focus_window();
        }
    }
}

impl Platform for WinitPlatform {
    fn create_window(&mut self, desc: &WindowDesc) -> Result<WindowId, Error> {
        let id = WindowId(self.next_id);

        self.next_id += 1;

        // The loop runs the program: it is in a callback, which has the loop to make the window with.
        if self.event_loop.is_none() {
            return self.make_hosted(id, desc);
        }

        self.shared.requests.borrow_mut().push((id, desc.clone()));

        let deadline = Instant::now() + TIME_TO_MAKE_A_WINDOW;

        while Instant::now() < deadline {
            self.collect_closes();
            self.pump(Some(Duration::from_millis(5)));

            let made = self.shared.made.borrow_mut().remove(&id);

            if let Some(result) = made {
                return result.map(|window| {
                    self.windows.insert(id, window);

                    id
                });
            }
        }

        self.shared
            .requests
            .borrow_mut()
            .retain(|(request, _)| *request != id);

        Err(Error::gpu("the window system did not make the window"))
    }

    fn destroy_window(&mut self, window: WindowId) {
        self.shared.translator.borrow_mut().forget(window);

        self.windows.remove(&window);

        // End the `RefMut` borrow on `shared.windows` and `shared.by_winit` BEFORE dropping `gone`,
        // because destroying the native OS window synchronously dispatches window-activation events
        // that re-enter `Handler::window_event` and borrow `shared.windows`.
        let gone = self.shared.windows.borrow_mut().remove(&window);
        if let Some(ref gone) = gone {
            self.shared.by_winit.borrow_mut().remove(&gone.window.id());
        }
        drop(gone);

        // What was told of the window and not yet taken is of no use to whoever took it for gone.
        self.shared
            .events
            .borrow_mut()
            .retain(|event| event_window(event) != Some(window));
    }

    fn window(&self, window: WindowId) -> Option<&dyn Window> {
        self.windows.get(&window).map(|w| &**w as &dyn Window)
    }

    fn wait_event(&mut self, timeout: Option<Duration>) -> Option<Event> {
        // The loop that runs the program does the waiting: what it delivered is all there is.
        if self.event_loop.is_none() {
            return self.poll_event();
        }

        let deadline = timeout.map(|timeout| Instant::now() + timeout);

        loop {
            self.collect_closes();

            if let Some(event) = self.shared.events.borrow_mut().pop_front() {
                return Some(event);
            }

            let left = match deadline {
                None => None,
                Some(deadline) => {
                    let left = deadline.saturating_duration_since(Instant::now());

                    if left.is_zero() {
                        return None;
                    }

                    Some(left)
                }
            };

            // Events that mean nothing to Elegance end a turn too, so go round until the time.
            self.pump(left);
        }
    }

    fn poll_event(&mut self) -> Option<Event> {
        self.collect_closes();

        if self.shared.events.borrow().is_empty() {
            self.pump(Some(Duration::ZERO));
        }

        self.shared.events.borrow_mut().pop_front()
    }

    fn update_accessibility(&mut self, window: WindowId, tree: &crate::AccessSnapshot) {
        let Some(known) = self.windows.get(&window) else {
            return;
        };
        let scale = known.window.scale_factor() as f32;

        // Only if a screen reader asked: the tree is made then.
        if let Some(access) = &known.access {
            access
                .borrow_mut()
                .update_if_active(|| access::convert(tree, scale));
        }
    }

    fn commit_shown(&mut self) {
        live_resize::commit_shown();
    }

    fn shows_menus(&self) -> bool {
        native_menus::SHOWN
    }

    fn set_menus(&mut self, window: WindowId, menus: &[crate::MenuEntry]) {
        let Some(known) = self.windows.get(&window) else {
            return;
        };

        native_menus::set(&known.window, window, menus);
        self.shared.menus_of.set(Some(window));
    }

    fn waker(&self) -> Waker {
        let proxy = self.proxy.clone();

        std::sync::Arc::new(move || {
            let _ = proxy.send_event(Wake::Plain);
        })
    }

    fn request_accent_color(&self, done: crate::AccentAnswer) {
        crate::request_system_accent_color(done);
    }

    fn clipboard(&mut self) -> Option<Rc<dyn Clipboard>> {
        let clipboard = self
            .clipboard
            .get_or_insert_with(|| Rc::new(WinitClipboard::default()))
            .clone();

        Some(clipboard)
    }

    fn supports_popups(&self) -> bool {
        // Where a window can be a popup of another (`popup_window`): on Wayland where the compositor can move a
        // popup; on X11 where a compositing manager makes the see-through window of a popup what it is (without one
        // the panels are in the window); and on macOS and Windows. `ELG_POPUP_WINDOWS` says otherwise
        // (`compositor`).
        if self.display.wayland {
            self.display.wayland_popups
        } else {
            popup_window::SUPPORTED && compositor::allows_popup_windows()
        }
    }

    fn set_popup_frame(&self, popup: WindowId, frame: (f32, f32, f32, f32)) {
        let windows = &self.windows;
        let Some(popup_window) = windows.get(&popup) else {
            return;
        };
        let Some(parent) = popup_window
            .popup_parent
            .and_then(|parent| windows.get(&parent))
        else {
            return;
        };

        // A client of Wayland has no position on the screen: the compositor places the popup from the
        // frame, which is in the parent's points already.
        if self.display.wayland {
            wayland_popups::place(&popup_window.window, frame);

            return;
        }

        let Ok(origin) = parent.window.inner_position() else {
            return;
        };
        let (x, y, width, height) = frame;
        let scale = parent.window.scale_factor();
        let own = popup_window.window.scale_factor();

        // Positions are the parent's; the size is rounded up, since a window a fraction narrower
        // than its content cuts it off.
        let position = PhysicalPosition::new(
            origin.x + (f64::from(x) * scale).round() as i32,
            origin.y + (f64::from(y) * scale).round() as i32,
        );
        let size = PhysicalSize::new(
            (f64::from(width) * own - 0.01).ceil().max(1.0) as u32,
            (f64::from(height) * own - 0.01).ceil().max(1.0) as u32,
        );

        let _ = popup_window.window.request_inner_size(size);

        popup_window.window.set_outer_position(position);
    }

    fn usable_area(&self, window: WindowId) -> Option<(f32, f32, f32, f32)> {
        let known = self.windows.get(&window)?;

        if let Some(area) = popup_window::work_area(&known.window) {
            return Some(area);
        }
        let origin = known.window.inner_position().ok()?;
        let monitor = known.window.current_monitor()?;
        let scale = known.window.scale_factor();
        let (at, size) = (monitor.position(), monitor.size());

        // The whole monitor where the system does not say where its panels and docks are.
        Some((
            ((f64::from(at.x) - f64::from(origin.x)) / scale) as f32,
            ((f64::from(at.y) - f64::from(origin.y)) / scale) as f32,
            (f64::from(size.width) / scale) as f32,
            (f64::from(size.height) / scale) as f32,
        ))
    }

    fn can_wait(&self) -> bool {
        // The loop that runs the program waits for it: a turn does not.
        self.event_loop.is_some()
    }
}

#[cfg(test)]
mod cursor_tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn each_cursor_has_a_shape_of_its_own() {
        let all = [
            Cursor::Default,
            Cursor::Pointer,
            Cursor::Text,
            Cursor::Crosshair,
            Cursor::Move,
            Cursor::Wait,
            Cursor::Progress,
            Cursor::ResizeHorizontal,
            Cursor::ResizeVertical,
            Cursor::ResizeNwse,
            Cursor::ResizeNesw,
            Cursor::NotAllowed,
        ];
        let shapes: HashSet<_> = all.iter().map(|cursor| cursor_icon(*cursor)).collect();

        assert_eq!(shapes.len(), all.len());
    }

    #[test]
    fn each_edge_is_resized_in_a_direction_of_its_own() {
        let edges = [
            ResizeEdge::Top,
            ResizeEdge::Bottom,
            ResizeEdge::Left,
            ResizeEdge::Right,
            ResizeEdge::TopLeft,
            ResizeEdge::TopRight,
            ResizeEdge::BottomLeft,
            ResizeEdge::BottomRight,
        ];
        let directions: HashSet<_> = edges
            .iter()
            .map(|edge| format!("{:?}", resize_direction(*edge)))
            .collect();

        assert_eq!(directions.len(), edges.len());
    }
}
