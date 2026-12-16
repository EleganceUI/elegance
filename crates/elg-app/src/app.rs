//! The app: windows, an error handler, and a run.

use crate::{AppError, Backend, SurfaceBackend, WindowContent, WindowDesc};
use elg_core::{Error, ErrorAction, ErrorKind};
use elg_platform::Platform;
use elg_render::gpu::GpuOptions;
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
    pub(crate) fonts: RefCell<Option<Fonts>>,
    pub(crate) menu_bar: elg_ui::MenuBar,
    pub(crate) desktop: RefCell<Option<Arc<dyn elg_platform::desktop::DesktopBackend>>>,
    /// Whether the inspector may open in the windows of the app.
    pub(crate) inspector: std::cell::Cell<bool>,
    /// Whether this app is running, which is not whether any is: a second app that is not running
    /// can still be set up.
    pub(crate) running: std::cell::Cell<bool>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// Ends a run from anywhere. A handle to an app that is not running does nothing.
#[derive(Clone)]
pub struct AppHandle {
    quit: Arc<AtomicBool>,
}

impl AppHandle {
    /// Asks the run to end after the event it is handling. Callable from any thread: it is carried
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
            fonts: RefCell::new(None),
            menu_bar: elg_ui::MenuBar::new(),
            desktop: RefCell::new(elg_platform::system_desktop_backend()),
            inspector: std::cell::Cell::new(true),
            running: std::cell::Cell::new(false),
        }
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

    /// A handle that ends the run from any thread.
    pub fn handle(&self) -> AppHandle {
        AppHandle {
            quit: self.quit.clone(),
        }
    }

    /// Ends the run after the event it is handling.
    pub fn quit(&self) {
        self.handle().quit();
    }

    /// Opens the windows and runs the app until its last window closes or it quits. Returns when
    /// it has stopped, with an error if the run could not start, or if the error handler ended it
    /// with one; a panic the handler ends it with is raised again here.
    ///
    /// This must be called on the process's main thread. Only one app runs in a process at a time.
    pub fn run(&self) -> Result<ExitCode, Error> {
        // Before the platform is made, which only one can be.
        if crate::run::running() {
            return Err(Error::new(
                ErrorKind::Usage,
                "App::run(): an app is already running in this process",
            ));
        }

        // An app that brought no fonts draws text with the platform's, and Inter where that has no glyph.
        if self.fonts.borrow().is_none() {
            *self.fonts.borrow_mut() = Some(crate::fonts::platform_fonts());
        }

        let platform = on_main_thread(elg_platform::system_platform)?;
        let backend = SurfaceBackend {
            options: GpuOptions::from_env(),
        };

        self.run_with(platform, Box::new(backend))
    }

    /// Like [`run`](Self::run), on the platform and graphics backend it is given, which is how tests
    /// and embedding run an app. It does not check which thread it is on.
    pub fn run_with(
        &self,
        platform: Box<dyn Platform>,
        backend: Box<dyn Backend>,
    ) -> Result<ExitCode, Error> {
        // Set for as long as this run goes, and put back as it was, whatever ends it.
        struct Running<'a>(&'a std::cell::Cell<bool>, bool);

        impl Drop for Running<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }

        let _running = Running(&self.running, self.running.replace(true));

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

/// Makes the platform, which the window system only lets the main thread do. A refusal is reported
/// as the misuse it is, not as a panic.
fn on_main_thread<P>(make: impl FnOnce() -> Result<P, Error>) -> Result<P, Error> {
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make));

    match made {
        Ok(platform) => platform,
        Err(_) => Err(Error::new(
            ErrorKind::Usage,
            "App::run() must be called on the process's main thread",
        )),
    }
}
