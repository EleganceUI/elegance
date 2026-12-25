//! The app: windows, an error handler, and a run.

use crate::{AppError, Backend, WindowContent, WindowDesc};
use elg_core::{Error, ErrorAction, ErrorKind};
use elg_platform::Platform;
use elg_ui::Fonts;
use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) type ErrorHandler = Box<dyn FnMut(&AppError) -> ErrorAction>;

pub(crate) struct PendingWindow {
    pub desc: WindowDesc,
    pub content: Box<dyn WindowContent>,
}

/// An app. It belongs to the UI thread, which must be the process's main thread when it is run.
pub struct App {
    pub(crate) windows: RefCell<Vec<PendingWindow>>,
    pub(crate) error_handler: Rc<RefCell<Option<ErrorHandler>>>,
    pub(crate) quit: Arc<AtomicBool>,
    /// What is asked before a window closes or the app quits.
    pub(crate) closing: Rc<crate::closing::Closing>,
    pub(crate) fonts: RefCell<Option<Fonts>>,
    pub(crate) menu_bar: elg_ui::MenuBar,
    /// What the app does with the events of its windows.
    pub(crate) events: crate::AppEvents,
    pub(crate) desktop: RefCell<Option<Arc<dyn elg_platform::desktop::DesktopBackend>>>,
    /// Whether the inspector may open in the windows of the app.
    pub(crate) inspector: std::cell::Cell<bool>,
    /// Whether the F7 / Ctrl+F12 frame-time overlay shortcut is enabled.
    pub(crate) perf_overlay: std::cell::Cell<bool>,
    /// Whether this app is running, which is not whether any is: a second app that is not running
    /// can still be set up.
    pub(crate) running: std::cell::Cell<bool>,
    /// How long the first frame of a window is waited for before the window is shown anyway.
    pub(crate) first_frame_timeout: std::cell::Cell<std::time::Duration>,
    /// What paces the building of the frames of a window.
    pub(crate) frame_clock: std::cell::Cell<FrameClock>,
    /// How long a window that the display's clock paces waits for its tick before it builds again.
    pub(crate) gate_timeout: std::cell::Cell<std::time::Duration>,
    /// How long the end of a run waits for the render thread to finish what it is drawing and stop.
    pub(crate) stop_timeout: std::cell::Cell<std::time::Duration>,
    /// The cache of glyph fields that the run is given in place of the system's: a page's, kept in memory.
    pub(crate) glyph_cache: RefCell<Option<elg_text::GlyphCache>>,
}

/// What paces the building of the frames of a window that is changed or animating.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameClock {
    /// A refresh, a little less, after the last frame was built: the app's own pace, which a window that has no clock
    /// of the window system's keeps (X11, Windows, macOS).
    Legacy,
    /// The window system's clock where the window has one (the frame callbacks of a Wayland compositor): one frame
    /// for each tick of the display. A window that has none keeps the pace of `Legacy`. This is the default.
    Display,
}

impl FrameClock {
    /// `Display` unless `ELG_FRAME_CLOCK` is `legacy`: a window that has a clock of the window system's is paced by
    /// it, and a window that has none is paced by the app as before. The variable is a switch for comparing the two.
    fn from_environment() -> Self {
        Self::from_setting(std::env::var("ELG_FRAME_CLOCK").ok().as_deref())
    }

    /// The clock that `ELG_FRAME_CLOCK` asks for, when it is `setting`.
    fn from_setting(setting: Option<&str>) -> Self {
        match setting {
            Some("legacy") => Self::Legacy,
            _ => Self::Display,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FrameClock;

    #[test]
    fn the_display_clock_is_the_default_and_only_legacy_turns_it_off() {
        assert_eq!(FrameClock::from_setting(None), FrameClock::Display);
        assert_eq!(FrameClock::from_setting(Some("")), FrameClock::Display);
        assert_eq!(
            FrameClock::from_setting(Some("display")),
            FrameClock::Display
        );
        assert_eq!(FrameClock::from_setting(Some("legacy")), FrameClock::Legacy);
    }
}

/// How long the first frames are waited for before the windows are shown anyway: a second, so that where the first
/// frame is slow (a software adapter makes its pipelines as it first draws with them) a window shows blank for no
/// longer than that.
pub(crate) const FIRST_FRAME_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// Quits an app from anywhere. A handle to an app that is not running does nothing.
#[derive(Clone)]
pub struct AppHandle {
    quit: Arc<AtomicBool>,
}

/// Says that an app is running for as long as it lives, and puts back what it was.
pub(crate) struct RunningGuard<'a>(&'a std::cell::Cell<bool>, bool);

impl<'a> RunningGuard<'a> {
    pub(crate) fn set(flag: &'a std::cell::Cell<bool>) -> Self {
        Self(flag, flag.replace(true))
    }
}

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        self.0.set(self.1);
    }
}

impl AppHandle {
    /// Asks the app to quit after the event it is handling, which it does unless its
    /// [`on_close_request`](App::on_close_request) says otherwise. Callable from any thread: it is carried
    /// to the UI thread as a task of the run, so it ends the run it is made in and no later one.
    pub fn quit(&self) {
        let flag = self.quit.clone();

        elg_core::ui_tasks::post_ui_task(move || flag.store(true, Ordering::SeqCst));
    }
}

impl App {
    pub fn new() -> Self {
        // Cameras and players are made before `run`, so the media of this system is there from now.
        if let Some(backend) = elg_platform::system_media_backend() {
            elg_media::set_media_backend(backend);
        }

        // The render thread asks it for the importer of frames in GPU memory when it has a device.
        if let Some(backend) = elg_platform::gpu_image::backend() {
            elg_render::gpu::set_external_backend(Some(backend));
        }

        Self {
            windows: RefCell::new(Vec::new()),
            error_handler: Rc::new(RefCell::new(None)),
            quit: Arc::new(AtomicBool::new(false)),
            closing: Rc::default(),
            fonts: RefCell::new(None),
            menu_bar: elg_ui::MenuBar::new(),
            events: crate::AppEvents::default(),
            desktop: RefCell::new(elg_platform::system_desktop_backend()),
            inspector: std::cell::Cell::new(true),
            perf_overlay: std::cell::Cell::new(true),
            running: std::cell::Cell::new(false),
            first_frame_timeout: std::cell::Cell::new(FIRST_FRAME_TIMEOUT),
            frame_clock: std::cell::Cell::new(FrameClock::from_environment()),
            gate_timeout: std::cell::Cell::new(crate::run::GATE_TIMEOUT),
            stop_timeout: std::cell::Cell::new(elg_render::STOP_TIMEOUT),
            glyph_cache: RefCell::new(None),
        }
    }

    /// What paces the building of the frames of the windows. For tests, and for the comparison of the two.
    #[doc(hidden)]
    pub fn set_frame_clock(&self, clock: FrameClock) {
        self.frame_clock.set(clock);
    }

    /// How long a window that the display's clock paces waits for its tick before it builds again. For tests that
    /// must tell a frame that waited for the tick from one that its time ended, on a machine of any speed.
    #[doc(hidden)]
    pub fn set_gate_timeout(&self, timeout: std::time::Duration) {
        self.gate_timeout.set(timeout);
    }

    /// How long the end of a run waits for the render thread to stop, which is [`elg_render::STOP_TIMEOUT`] unless
    /// this says more. For tests on an adapter that is slow to finish a frame (a software one that is making its
    /// first pipelines): a thread that is not stopped in time leaves the windows of the run undestroyed.
    #[doc(hidden)]
    pub fn set_stop_timeout(&self, timeout: std::time::Duration) {
        self.stop_timeout.set(timeout);
    }

    /// How long the run waits for the first frame of a window before it shows the window without it. For tests that
    /// check what a window has in it as it is shown, on a machine of any speed.
    #[doc(hidden)]
    pub fn set_first_frame_timeout(&self, timeout: std::time::Duration) {
        self.first_frame_timeout.set(timeout);
    }

    /// Sets whether the inspector, the developer tool that F12 opens, may open in the windows of this
    /// app. In a build without the `inspector` feature it never opens, whatever this says.
    /// It may, unless this says it may not: F12 is then the app's, and its key handlers and menu
    /// shortcuts get it like any key. The setting holds for every run of the app.
    ///
    /// Panics with a usage error while the app runs: it can't change then.
    pub fn inspector(&self, enabled: bool) -> &Self {
        if self.running.get() {
            elg_core::throw_usage("App::inspector(): the setting can't change while the app runs");
        }

        self.inspector.set(enabled);

        self
    }

    /// Sets whether the F7 / Ctrl+F12 frame-time performance overlay shortcut is active.
    ///
    /// Panics with a usage error while the app runs: it can't change then.
    pub fn perf_overlay(&self, enabled: bool) -> &Self {
        if self.running.get() {
            elg_core::throw_usage(
                "App::perf_overlay(): the setting can't change while the app runs",
            );
        }

        self.perf_overlay.set(enabled);

        self
    }

    /// The desktop services (dialogs for files, notifications, the badge and progress on the icon,
    /// the tray) that this app runs with, instead of the ones of the system.
    pub fn desktop_backend(
        &self,
        backend: Arc<dyn elg_platform::desktop::DesktopBackend>,
    ) -> &Self {
        *self.desktop.borrow_mut() = Some(backend);

        self
    }

    /// The fonts that text is laid out and drawn with, and the family that is the system font.
    /// They are given to every window's content and to the renderer when the app runs.
    pub fn set_fonts(&self, fonts: Fonts) -> &Self {
        *self.fonts.borrow_mut() = Some(fonts);

        self
    }

    /// The menus of the app. Windows that draw them show them as they are given, and what is chosen
    /// in them runs the item's action or, with none, what its role does. It can be called while the
    /// app runs, which shows the new menus; the marks that were chosen so far are forgotten.
    pub fn menu_bar(&self, menus: Vec<elg_ui::MenuBarItem>) -> &Self {
        self.menu_bar.set(menus);

        self
    }

    /// Whether the system's standard menus are there, with the menus that [`menu_bar`](Self::menu_bar) gives added to
    /// them: on macOS, where every app has them, the app menu, File, Edit, View, Window and Help, which are on unless
    /// this turns them off; other systems have none. Off, the app's own menus are all there is, and an app that gives
    /// none has none.
    pub fn standard_menus(&self, standard: bool) -> &Self {
        self.menu_bar.set_standard(standard);

        self
    }

    /// Who shows the menu bar, which can be another on each system. It counts for the windows that the app runs with.
    ///
    /// ```no_run
    /// # use elg_app::App;
    /// # use elg_core::Os;
    /// # use elg_ui::MenuBarPlacement;
    /// # let app = App::new();
    /// app.menu_bar_placement(match Os::current() {
    ///     Os::MacOs => MenuBarPlacement::Native,
    ///     _ => MenuBarPlacement::Hidden,
    /// });
    /// ```
    ///
    /// The bar of the screen on macOS is always there. Where the menus of the app are not in it, it has the standard ones
    /// that [`standard_menus`](Self::standard_menus) turns on and off.
    pub fn menu_bar_placement(&self, placement: elg_ui::MenuBarPlacement) -> &Self {
        self.menu_bar.set_placement(placement);

        self
    }

    /// How the menu bar looks where Elegance draws it, at the top of a window or in a
    /// [`MenuBarView`](elg_ui::MenuBarView). The system draws its own as it does.
    pub fn menu_bar_style(&self, style: impl elg_ui::MenuBarStyle) -> &Self {
        self.menu_bar.set_style(style);

        self
    }

    /// Adds a window, which is opened when the app runs. A run uses up the windows it opens.
    pub fn window(&self, desc: WindowDesc, content: impl WindowContent + 'static) -> &Self {
        self.windows.borrow_mut().push(PendingWindow {
            desc,
            content: Box::new(content),
        });

        self
    }

    /// Sets what is told of every error or panic that escapes app code while the app runs. The handler
    /// is called on the UI thread, between events and before the next frame is drawn, after the
    /// report has been logged, and answers whether the app goes on or the run ends. It can be set
    /// before or during the run, and again from inside itself.
    pub fn on_error(&self, handler: impl FnMut(&AppError) -> ErrorAction + 'static) -> &Self {
        *self.error_handler.borrow_mut() = Some(Box::new(handler));

        self
    }

    /// Sets what is asked before a window closes and before the app quits, whoever wants that: the user, by the
    /// window's close button, a menu, a key or the Dock, or the app itself, by [`WindowHandle::close`] and
    /// [`quit`](Self::quit). It is the place to ask about work that is not saved: open a dialog, answer
    /// [`CloseAnswer::Stay`], and call [`CloseRequest::proceed`] when the user agreed.
    ///
    /// ```no_run
    /// # use elg_app::{App, CloseAnswer};
    /// # let app = App::new();
    /// # let (unsaved, ask) = (|| true, |_: Box<dyn Fn()>| {});
    /// app.on_close_request(move |request| {
    ///     if !unsaved() {
    ///         return CloseAnswer::Proceed;
    ///     }
    ///
    ///     let request = request.clone();
    ///
    ///     ask(Box::new(move || request.proceed()));
    ///
    ///     CloseAnswer::Stay
    /// });
    /// ```
    ///
    /// The last window that closes ends the app, which is not asked about again: [`CloseRequest::ends_app`] says so.
    /// An app that is ended by an error, or by a system that does not wait for it, is not asked. The handler is called
    /// on the UI thread, as an event handler. It can be set before or during the run.
    ///
    /// macOS asks as it ends the app on its own account, for Quit in the Dock or as the user logs out. The answer
    /// [`CloseAnswer::Proceed`] lets it: the windows close and what they show is taken down as at the end of any run,
    /// but then AppKit ends the process, so that [`run`](Self::run) does not return and nothing after it is reached.
    /// What has to be done before the app is gone belongs in the handler. The answer [`CloseAnswer::Stay`] keeps the
    /// app open, which cancels a logout as well, and an app that proceeds later returns from `run`.
    ///
    /// [`WindowHandle::close`]: crate::WindowHandle::close
    /// [`CloseAnswer::Proceed`]: crate::CloseAnswer::Proceed
    /// [`CloseAnswer::Stay`]: crate::CloseAnswer::Stay
    /// [`CloseRequest::proceed`]: crate::CloseRequest::proceed
    /// [`CloseRequest::ends_app`]: crate::CloseRequest::ends_app
    pub fn on_close_request(
        &self,
        handler: impl Fn(&crate::CloseRequest) -> crate::CloseAnswer + 'static,
    ) -> &Self {
        self.closing.set_handler(Rc::new(handler));

        self
    }

    /// A handle that quits the app from any thread.
    pub fn handle(&self) -> AppHandle {
        AppHandle {
            quit: self.quit.clone(),
        }
    }

    /// Quits after the event it is handling, unless [`on_close_request`](Self::on_close_request) says otherwise.
    pub fn quit(&self) {
        self.handle().quit();
    }

    /// Opens the windows and runs the app until its last window closes or it quits. Returns when
    /// it has stopped, with an error if the run could not start, or if the error handler ended it
    /// with one; a panic the handler ends it with is raised again here. It does not return where macOS ends the app
    /// ([`on_close_request`](Self::on_close_request)).
    ///
    /// This must be called on the process's main thread. Only one app runs in a process at a time.
    ///
    /// In a page the same call starts the app in the element with the id `app` (which is made where
    /// the page has none) and returns at once, with success: the page runs the app from then on, and
    /// says in the attribute `data-elegance` of its root element how it went. The program is the same
    /// on every platform.
    pub fn run(&self) -> Result<ExitCode, Error> {
        self.run_here()
    }
    /// Runs the app in the loop of a window system, which calls it a turn at a time, on the platform that
    /// goes with the loop: what `run` does on a desktop. It does not check which thread it is on, as the loop
    /// was made on it.
    #[doc(hidden)]
    pub fn run_on_loop(
        &self,
        system: elg_platform::SystemLoop,
        platform: Box<dyn Platform>,
        backend: Box<dyn Backend>,
    ) -> Result<ExitCode, Error> {
        // Set for as long as this run goes, and put back as it was, whatever ends it.
        let _running = RunningGuard::set(&self.running);
        let mut host = crate::run::DesktopHost::new(self, platform, backend);

        system.run(&mut host)
    }

    /// Like [`run`](Self::run), on the platform and graphics backend it is given, which is how tests
    /// and embedding run an app. It does not check which thread it is on.
    pub fn run_with(
        &self,
        platform: Box<dyn Platform>,
        backend: Box<dyn Backend>,
    ) -> Result<ExitCode, Error> {
        // Set for as long as this run goes, and put back as it was, whatever ends it.
        let _running = RunningGuard::set(&self.running);

        // A turn of this loop waits for an event: a host that does the waiting runs the turns itself.
        if !platform.can_wait() {
            return Err(Error::new(
                ErrorKind::Usage,
                "App::run_with(): the platform cannot wait for events; the host runs the turns, with start_stepped()",
            ));
        }

        crate::run::run(self, platform, backend)
    }
}
