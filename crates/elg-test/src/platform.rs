//! A data-only [`Platform`] and [`Window`] implementation so an `App` can run without a display
//! server, recording window requests, accessibility snapshots, menus, popups, and clipboard
//! interactions.

use crate::clipboard::FakeClipboard;
use elg_core::Error;
use elg_paint::Color;
use elg_platform::{
    Clipboard, Event, Handles, MonitorInfo, NativeHandles, Platform, Waker, Window, WindowDesc,
    WindowId,
};
use elg_render::Record;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Record of frames shown in each window by an offscreen backend.
pub type Shown = Arc<Mutex<HashMap<elg_render::WindowId, Arc<Mutex<Record>>>>>;

type Events = Arc<(Mutex<VecDeque<Event>>, Condvar)>;

/// `(x, y, width, height)` in logical points of the parent window.
pub type PopupFrame = (f32, f32, f32, f32);

/// What happened to a fake window, as the app asked.
#[derive(Default)]
pub struct WindowLog {
    pub shown: Cell<bool>,
    pub shown_count: Cell<u32>,
    /// How many images had been shown in it when it was shown.
    pub images_when_shown: Cell<Option<u64>>,
    /// How many images had been shown in it when it was put on the screen unseen.
    pub images_when_put_up_unseen: Cell<Option<u64>>,
    /// The colours that the window system was told to show where the window has no frame, in order.
    pub backgrounds: RefCell<Vec<Color>>,
    /// Whether the window's first frame is held for the thread of the window to present as it is
    /// shown, which a test says.
    pub hands_first_frame_over: Cell<bool>,
    /// Whether the window system has no way to hide the window, which a test says.
    pub cannot_hide: Cell<bool>,
    /// The requests to be fullscreen or not, as the app made them.
    pub fullscreen_requests: RefCell<Vec<bool>>,
    /// What the title bar was asked to do: minimize or toggle maximize; and the icon, to ask for
    /// attention.
    pub chrome_requests: RefCell<Vec<&'static str>>,
    /// Whether the window was made asking to be fullscreen.
    pub made_fullscreen: Cell<bool>,
    /// What the app asked about text input, as text.
    pub text_input: RefCell<Vec<String>>,
    /// The shapes the mouse pointer was given, in order.
    pub cursors: RefCell<Vec<elg_platform::Cursor>>,
    /// What the window was asked to move or resize by with the pointer, as text.
    pub drags: RefCell<Vec<String>>,
    /// Where the controls that the system draws over the content are, which the window reports.
    pub system_controls: Cell<elg_geometry::Rect>,
    /// What the person has set a double press on a title bar to do, which the window reports.
    pub double_click: Cell<elg_platform::controls::DoubleClick>,
    /// Whether the system is set to its dark scheme, which the window reports, where it says.
    pub dark_mode: Cell<Option<bool>>,
    /// Whether the system prefers reduced motion, which the window reports.
    pub reduced_motion: Cell<bool>,
    /// The system's dynamic accessibility text scale, which the window reports (0.0 means 1.0).
    pub text_scale: Cell<f32>,
    /// Physical safe-area insets reported by the window.
    pub safe_area_insets: Cell<elg_geometry::SafeAreaInsets>,
    /// The titles the app set after the window was made, in order.
    pub titles: RefCell<Vec<String>>,
    /// How often the screen of the window refreshes, thousandths of a hertz, where a test says. A
    /// fake screen is a very fast one, so that frames are not held back for it.
    pub refresh_millihertz: Cell<Option<u32>>,
    /// How many times the app asked how often the screen refreshes.
    pub refresh_asked: Cell<u32>,
    /// Whether the window system gives the window a clock of its own, which a test says.
    pub has_frame_clock: Cell<bool>,
    /// How many ticks of the clock the app asked for, one before each frame it posted.
    pub frames_expected: Cell<u32>,
    /// Whether the window system is changing the window now and has its frames given in step with
    /// it, which a test says.
    pub in_step: Cell<bool>,
    /// Whether, in step, the window system takes the window's images from the thread of the window
    /// only, which a test says.
    pub hands_over: Cell<bool>,
    /// Whether every image of the window (including steady-state frames and background redraws) is
    /// handed over to the thread of the window, as on Wayland.
    pub hands_all_over: Cell<bool>,
    /// The monitor this fake window currently reports being on.
    pub current_monitor: RefCell<Option<MonitorInfo>>,
    /// What the window system calls the window, where a test says.
    pub native_handles: Cell<Option<NativeHandles>>,
}

/// A displayless window backed by in-memory state and a [`WindowLog`].
pub struct FakeWindow {
    id: WindowId,
    pub pixel_size: Cell<(u32, u32)>,
    position: Rc<Cell<Option<(i32, i32)>>>,
    pub scale: Cell<f32>,
    pub log: Rc<WindowLog>,
    images: RefCell<Option<Box<dyn Fn() -> u64>>>,
}

impl Window for FakeWindow {
    fn id(&self) -> WindowId {
        self.id
    }

    fn pixel_size(&self) -> (u32, u32) {
        self.pixel_size.get()
    }

    fn position(&self) -> Option<(i32, i32)> {
        self.position.get()
    }

    fn scale(&self) -> f32 {
        self.scale.get()
    }

    fn has_frame_clock(&self) -> bool {
        self.log.has_frame_clock.get()
    }

    fn frames_in_step(&self) -> bool {
        self.log.in_step.get()
    }

    fn hands_frames_over(&self) -> bool {
        self.log.hands_over.get() || self.log.hands_all_over.get()
    }

    fn hands_all_frames_over(&self) -> bool {
        self.log.hands_all_over.get()
    }

    fn expect_frame_due(&self) {
        self.log
            .frames_expected
            .set(self.log.frames_expected.get() + 1);
    }

    fn visible(&self) -> bool {
        self.log.shown.get()
    }

    fn dark_mode(&self) -> Option<bool> {
        self.log.dark_mode.get()
    }

    fn reduced_motion(&self) -> bool {
        self.log.reduced_motion.get()
    }

    fn text_scale(&self) -> f32 {
        let scale = self.log.text_scale.get();

        if scale > 0.0 { scale } else { 1.0 }
    }

    fn safe_area_insets(&self) -> elg_geometry::SafeAreaInsets {
        self.log.safe_area_insets.get()
    }

    fn refresh_millihertz(&self) -> Option<u32> {
        self.log.refresh_asked.set(self.log.refresh_asked.get() + 1);

        Some(self.log.refresh_millihertz.get().unwrap_or(1_000_000_000))
    }

    fn current_monitor(&self) -> Option<MonitorInfo> {
        self.log.current_monitor.borrow().clone()
    }

    fn native_handles(&self) -> Option<NativeHandles> {
        self.log.native_handles.get()
    }

    fn set_title(&self, title: &str) {
        self.log.titles.borrow_mut().push(title.to_owned());
    }

    fn show(&self) {
        self.log.shown.set(true);
        self.log.shown_count.set(self.log.shown_count.get() + 1);

        if let Some(images) = self.images.borrow().as_ref() {
            self.log.images_when_shown.set(Some(images()));
        }
    }

    fn show_unseen(&self) {
        if let Some(images) = self.images.borrow().as_ref() {
            self.log.images_when_put_up_unseen.set(Some(images()));
        }
    }

    fn set_background(&self, color: Color) {
        self.log.backgrounds.borrow_mut().push(color);
    }

    fn hands_first_frame_over(&self) -> bool {
        self.log.hands_first_frame_over.get() && !self.log.shown.get()
    }

    fn hide(&self) {
        self.log.shown.set(false);
    }

    fn can_hide(&self) -> bool {
        !self.log.cannot_hide.get()
    }

    fn request_size(&self, _size: (f32, f32)) {}

    fn request_fullscreen(&self, fullscreen: bool) {
        self.log.fullscreen_requests.borrow_mut().push(fullscreen);
    }

    fn title_bar_double_click(&self) -> elg_platform::controls::DoubleClick {
        self.log.double_click.get()
    }

    fn system_controls_frame(&self) -> elg_geometry::Rect {
        self.log.system_controls.get()
    }

    fn request_drag_move(&self) {
        self.log.drags.borrow_mut().push("move".to_owned());
    }

    fn request_drag_resize(&self, edge: elg_platform::ResizeEdge) {
        self.log.drags.borrow_mut().push(format!("{edge:?}"));
    }

    fn set_cursor(&self, cursor: elg_platform::Cursor) {
        self.log.cursors.borrow_mut().push(cursor);
    }

    fn request_minimize(&self) {
        self.log.chrome_requests.borrow_mut().push("minimize");
    }

    fn request_toggle_maximize(&self) {
        self.log
            .chrome_requests
            .borrow_mut()
            .push("toggle maximize");
    }

    fn focus(&self) {
        self.log.chrome_requests.borrow_mut().push("focus");
    }

    fn request_attention(&self, critical: bool) {
        self.log.chrome_requests.borrow_mut().push(if critical {
            "attention (critical)"
        } else {
            "attention"
        });
    }

    fn start_text_input(&self, secure: bool) {
        self.log
            .text_input
            .borrow_mut()
            .push(format!("start {secure}"));
    }

    fn stop_text_input(&self) {
        self.log.text_input.borrow_mut().push("stop".into());
    }

    fn set_text_input_area(&self, area: (f32, f32, f32, f32), cursor: f32) {
        self.log
            .text_input
            .borrow_mut()
            .push(format!("area {area:?} {cursor}"));
    }

    fn request_close(&self) {}

    fn handles(&self) -> Result<Handles, Error> {
        Err(Error::new(
            elg_core::ErrorKind::Platform,
            "a fake window has no handles",
        ))
    }
}

struct FakeWindowShared {
    id: WindowId,
    pixel_size: Cell<(u32, u32)>,
    position: Rc<Cell<Option<(i32, i32)>>>,
    scale: Cell<f32>,
    log: Rc<WindowLog>,
}

/// Shared between [`FakePlatform`] (owned by the app) and the test that scripts it.
#[derive(Default)]
pub struct Control {
    events: Events,
    windows: RefCell<Vec<Rc<FakeWindowShared>>>,
    pub destroyed: RefCell<Vec<WindowId>>,
    /// The windows that were made, with their titles, in order. Popups are not here.
    pub created: RefCell<Vec<(WindowId, String)>>,
    /// What each of those windows was asked for, in the same order.
    pub descs: RefCell<Vec<WindowDesc>>,
    pub waits: Cell<u64>,
    /// What a window made from now on reports of the system's colour scheme.
    pub initial_dark_mode: Cell<Option<bool>>,
    /// What a window made from now on reports of reduced motion.
    pub initial_reduced_motion: Cell<bool>,
    /// What a window made from now on reports of dynamic text scale (0.0 defaults to 1.0).
    pub initial_text_scale: Cell<f32>,
    /// What a window made from now on reports of safe-area insets.
    pub initial_safe_area_insets: Cell<elg_geometry::SafeAreaInsets>,
    /// Where a window made from now on reports the controls that the system draws over its content.
    pub initial_system_controls: Cell<elg_geometry::Rect>,
    /// How often the screen of a window made from now on refreshes, thousandths of a hertz; none
    /// for the fake screen's own, which is very fast.
    pub initial_refresh_millihertz: Cell<Option<u32>>,
    /// Whether a window made from now on has a clock of the window system's own: it is told of its
    /// ticks only when a test sends `Event::FrameDue`.
    pub initial_frame_clock: Cell<bool>,
    /// Whether a window made from now on has its first frame held for the thread of the window to
    /// present as it is shown.
    pub initial_hands_first_frame_over: Cell<bool>,
    /// Whether a window made from now on hands every frame over to the thread of the window
    /// (Wayland behaviour).
    pub initial_hands_all_over: Cell<bool>,
    /// Whether the window system has no way to hide a window made from now on (Wayland behaviour).
    pub initial_cannot_hide: Cell<bool>,
    /// The accent colour that the fake system has, and how many times the app asked for it.
    pub accent: Cell<Option<Color>>,
    pub accent_asked: Cell<u32>,
    /// Whether the fake system answers later, from another thread, as one that has to wait does.
    pub accent_later: Cell<bool>,
    /// How many windows can be made before making one fails.
    pub window_limit: Cell<Option<usize>>,
    /// The in-memory clipboard exposed to the app by [`FakePlatform::clipboard`].
    pub clipboard: Rc<FakeClipboard>,
    /// Connected monitors reported by [`FakePlatform::monitors`].
    pub monitors: RefCell<Vec<MonitorInfo>>,
    /// Initial monitor assigned to newly created fake windows.
    pub initial_monitor: RefCell<Option<MonitorInfo>>,
    /// What the window system calls a window made from now on. None, as by default, is a window that only the test has.
    pub initial_native_handles: Cell<Option<NativeHandles>>,
    /// Whether the platform can make popups of windows.
    pub popups_supported: Cell<bool>,
    /// Whether the fake platform behaves as a single-window backend (like Web).
    pub single_window: Cell<bool>,
    /// Whether the fake system shows the app's menus itself, and what it was given for each window,
    /// in order.
    pub shows_menus: Cell<bool>,
    pub menus: RefCell<Vec<(WindowId, Vec<elg_platform::MenuEntry>)>>,
    /// Whether the host runs the turns, so that the platform cannot wait for events.
    pub hosted: Cell<bool>,
    /// The popups that were made, with the window that each is a popup of.
    pub popup_windows: RefCell<Vec<(WindowId, elg_platform::PopupSpec)>>,
    /// Where popups were put, in order: `(x, y, width, height)` in the points of the parent.
    pub popup_frames: RefCell<Vec<(WindowId, PopupFrame)>>,
    /// What the fake system asks before it ends the program.
    pub may_quit: RefCell<Option<elg_platform::QuitQuery>>,
    /// The trees that screen readers were given, in order.
    pub access: RefCell<Vec<(WindowId, elg_platform::AccessSnapshot)>>,
}

impl Control {
    /// Tells the app something happened.
    pub fn send(&self, event: Event) {
        let (queue, signal) = &*self.events;

        queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(event);
        signal.notify_all();
    }

    /// A way to tell the app something from another thread.
    pub fn sender(&self) -> impl Fn(Event) + Send + 'static {
        let events = self.events.clone();

        move |event| {
            let (queue, signal) = &*events;

            queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back(event);
            signal.notify_all();
        }
    }

    /// Makes the system dark or light for a window, and tells the app.
    pub fn set_dark_mode(&self, window: WindowId, dark: bool) {
        if let Some(log) = self.try_log(window) {
            log.dark_mode.set(Some(dark));
        }

        self.send(Event::DarkModeChanged { window, dark });
    }

    /// Changes the system reduced-motion setting for a window, and tells the app.
    pub fn set_reduced_motion(&self, window: WindowId, reduced: bool) {
        if let Some(log) = self.try_log(window) {
            log.reduced_motion.set(reduced);
        }

        self.send(Event::ReducedMotionChanged { window, reduced });
    }

    /// Changes the system dynamic text scale for a window, and tells the app.
    pub fn set_text_scale(&self, window: WindowId, scale: f32) {
        if let Some(log) = self.try_log(window) {
            log.text_scale.set(scale);
        }

        self.send(Event::TextScaleChanged { window, scale });
    }

    /// Changes the physical safe-area insets for a window, and tells the app.
    pub fn set_safe_area_insets(&self, window: WindowId, insets: elg_geometry::SafeAreaInsets) {
        if let Some(log) = self.try_log(window) {
            log.safe_area_insets.set(insets);
        }

        self.send(Event::SafeAreaInsetsChanged { window, insets });
    }

    /// Makes a window another size, and tells the app.
    pub fn resize(&self, window: WindowId, pixel_size: (u32, u32)) {
        if let Some(shared) = self.windows.borrow().iter().find(|w| w.id == window) {
            shared.pixel_size.set(pixel_size);
        }

        self.send(Event::Resized { window, pixel_size });
    }

    /// Moves a window on the fake desktop, as the person would; the window system tells the app
    /// nothing of it.
    pub fn move_window(&self, window: WindowId, position: (i32, i32)) {
        self.place_window(window, Some(position));
    }

    /// Like [`move_window`](Self::move_window), where `None` is a place that the window system
    /// does not report.
    pub fn place_window(&self, window: WindowId, position: Option<(i32, i32)>) {
        if let Some(shared) = self.windows.borrow().iter().find(|w| w.id == window) {
            shared.position.set(position);
        }
    }

    /// Returns the [`WindowLog`] for `window`, if it was created.
    pub fn try_log(&self, window: WindowId) -> Option<Rc<WindowLog>> {
        self.windows
            .borrow()
            .iter()
            .find(|w| w.id == window)
            .map(|w| w.log.clone())
    }

    /// Returns the [`WindowLog`] for `window`.
    ///
    /// # Panics
    ///
    /// Panics if `window` has not been created by this platform.
    pub fn log(&self, window: WindowId) -> Rc<WindowLog> {
        self.try_log(window).expect("the window exists")
    }
}

/// A displayless [`Platform`] controlled through [`Control`].
pub struct FakePlatform {
    control: Rc<Control>,
    windows: HashMap<WindowId, FakeWindow>,
    next: u32,
    shown: Shown,
}

impl FakePlatform {
    /// Creates a fake platform paired with its [`Control`] handle.
    pub fn new(shown: Shown) -> (Self, Rc<Control>) {
        let control = Rc::new(Control::default());

        (
            Self {
                control: control.clone(),
                windows: HashMap::new(),
                next: 1,
                shown,
            },
            control,
        )
    }
}

impl Platform for FakePlatform {
    fn request_accent_color(&self, done: elg_platform::AccentAnswer) {
        self.control
            .accent_asked
            .set(self.control.accent_asked.get() + 1);

        let color = self.control.accent.get();

        if self.control.accent_later.get() {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                done(color);
            });
        } else {
            done(color);
        }
    }

    fn can_wait(&self) -> bool {
        !self.control.hosted.get()
    }

    fn supports_multiple_windows(&self) -> bool {
        !self.control.single_window.get()
    }

    fn supports_popups(&self) -> bool {
        self.control.popups_supported.get()
    }

    fn ask_before_quitting(&mut self, may_quit: Option<elg_platform::QuitQuery>) {
        *self.control.may_quit.borrow_mut() = may_quit;
    }

    fn shows_menus(&self) -> bool {
        self.control.shows_menus.get()
    }

    fn set_menus(&mut self, window: WindowId, menus: &[elg_platform::MenuEntry]) {
        self.control
            .menus
            .borrow_mut()
            .push((window, menus.to_vec()));
    }

    fn set_popup_frame(&self, popup: WindowId, frame: (f32, f32, f32, f32)) {
        self.control.popup_frames.borrow_mut().push((popup, frame));
    }

    fn usable_area(&self, _window: WindowId) -> Option<(f32, f32, f32, f32)> {
        Some((0.0, 0.0, 800.0, 600.0))
    }

    fn update_accessibility(&mut self, window: WindowId, tree: &elg_platform::AccessSnapshot) {
        self.control
            .access
            .borrow_mut()
            .push((window, tree.clone()));
    }

    fn create_window(&mut self, desc: &WindowDesc) -> Result<WindowId, Error> {
        if self
            .control
            .window_limit
            .get()
            .is_some_and(|limit| self.windows.len() >= limit)
        {
            return Err(Error::new(
                elg_core::ErrorKind::Platform,
                "a fake window could not be made",
            ));
        }

        let id = WindowId(self.next);

        self.next += 1;

        if let Some(popup) = desc.popup {
            self.control.popup_windows.borrow_mut().push((id, popup));
        } else {
            self.control
                .created
                .borrow_mut()
                .push((id, desc.title.clone()));
            self.control.descs.borrow_mut().push(desc.clone());
        }

        let log = Rc::new(WindowLog::default());

        log.made_fullscreen.set(desc.fullscreen);
        log.dark_mode.set(self.control.initial_dark_mode.get());
        log.reduced_motion
            .set(self.control.initial_reduced_motion.get());
        log.text_scale.set(self.control.initial_text_scale.get());
        log.safe_area_insets
            .set(self.control.initial_safe_area_insets.get());
        log.system_controls
            .set(self.control.initial_system_controls.get());
        log.refresh_millihertz
            .set(self.control.initial_refresh_millihertz.get());
        log.has_frame_clock
            .set(self.control.initial_frame_clock.get());
        log.hands_first_frame_over
            .set(self.control.initial_hands_first_frame_over.get());
        log.hands_all_over
            .set(self.control.initial_hands_all_over.get());
        log.cannot_hide.set(self.control.initial_cannot_hide.get());
        *log.current_monitor.borrow_mut() = self.control.initial_monitor.borrow().clone();
        log.native_handles
            .set(self.control.initial_native_handles.get());

        let pixel_size = (desc.size.0 as u32, desc.size.1 as u32);
        let position = Rc::new(Cell::new(desc.position));
        let shared = Rc::new(FakeWindowShared {
            id,
            pixel_size: Cell::new(pixel_size),
            position: position.clone(),
            scale: Cell::new(1.0),
            log: log.clone(),
        });

        self.control.windows.borrow_mut().push(shared);

        let shown = self.shown.clone();
        let images = Box::new(move || images_in(&shown, id.0));

        self.windows.insert(
            id,
            FakeWindow {
                id,
                pixel_size: Cell::new(pixel_size),
                position,
                scale: Cell::new(1.0),
                log,
                images: RefCell::new(Some(images)),
            },
        );

        Ok(id)
    }

    fn destroy_window(&mut self, window: WindowId) {
        self.windows.remove(&window);
        self.control.destroyed.borrow_mut().push(window);
    }

    fn window(&self, window: WindowId) -> Option<&dyn Window> {
        let fake = self.windows.get(&window)?;

        if let Some(shared) = self
            .control
            .windows
            .borrow()
            .iter()
            .find(|w| w.id == window)
        {
            fake.pixel_size.set(shared.pixel_size.get());
            fake.scale.set(shared.scale.get());
        }

        Some(fake)
    }

    fn wait_event(&mut self, timeout: Option<Duration>) -> Option<Event> {
        self.control.waits.set(self.control.waits.get() + 1);

        assert!(
            !self.control.hosted.get(),
            "a platform that cannot wait was waited on"
        );

        let (queue, signal) = &*self.control.events;
        let mut events = queue.lock().unwrap_or_else(|e| e.into_inner());
        let end = timeout.map(|t| Instant::now() + t);

        loop {
            if let Some(event) = events.pop_front() {
                return Some(event);
            }

            events = match end {
                None => signal.wait(events).unwrap_or_else(|e| e.into_inner()),
                Some(end) => {
                    let left = end.saturating_duration_since(Instant::now());

                    if left.is_zero() {
                        return None;
                    }

                    signal
                        .wait_timeout(events, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
            };
        }
    }

    fn poll_event(&mut self) -> Option<Event> {
        self.control
            .events
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
    }

    fn waker(&self) -> Waker {
        let events = self.control.events.clone();

        Arc::new(move || {
            events
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back(Event::Wake);
            events.1.notify_all();
        })
    }

    fn clipboard(&mut self) -> Option<Rc<dyn Clipboard>> {
        Some(self.control.clipboard.clone())
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        self.control.monitors.borrow().clone()
    }
}

/// How many images were shown in `window`.
pub fn images_in(shown: &Shown, window: u32) -> u64 {
    shown
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&elg_render::WindowId(window))
        .map_or(0, |record| {
            record.lock().unwrap_or_else(|e| e.into_inner()).count
        })
}

/// How many images of `window` the render thread was asked to hold for the thread of the window.
pub fn held_in(shown: &Shown, window: u32) -> u64 {
    shown
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&elg_render::WindowId(window))
        .map_or(0, |record| {
            record.lock().unwrap_or_else(|e| e.into_inner()).held
        })
}
