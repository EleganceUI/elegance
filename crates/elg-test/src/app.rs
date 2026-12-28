//! Headless [`App`] runner on top of [`FakePlatform`] and [`OffscreenBackend`].

use crate::platform::{Control, FakePlatform, Shown, images_in};
use crate::storage::FakeStorage;
use elg_app::{
    App, Built, FrameRequest, InputEvent, OffscreenBackend, WindowContent, WindowHandle,
};
use elg_core::Error;
use elg_geometry::{CornerRadii, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Command, RectCommand, Scene};
use elg_render::gpu::GpuOptions;
use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Only one `App` runs in a process at a time, so tests that run one take turns.
static LOOPS: Mutex<()> = Mutex::new(());

/// Serialises tests that invoke `App::run_with` or `App::start_stepped` in the same process.
pub fn one_at_a_time() -> MutexGuard<'static, ()> {
    LOOPS.lock().unwrap_or_else(|e| e.into_inner())
}

/// One frame a window's content was asked for: its size in points, the scale, and its size in
/// pixels.
pub type SeenFrame = (Size, f32, (u32, u32));

/// Record of every frame a [`Counting`] window content was asked to build.
#[derive(Default)]
pub struct Seen {
    pub frames: RefCell<Vec<SeenFrame>>,
}

/// What content does with user input: returns `true` when it needs a frame.
pub type OnInput = Box<dyn FnMut(&WindowHandle, &InputEvent) -> bool>;

/// What content does as it builds frame number `n` (starting at 1): returns `true` when animating.
pub type OnBuild = Box<dyn FnMut(usize, &FrameRequest) -> bool>;

/// Test [`WindowContent`] that draws a moving bar and records every frame it is asked for.
pub struct Counting {
    pub seen: Rc<Seen>,
    pub on_build: OnBuild,
    pub on_input: Option<OnInput>,
}

impl Counting {
    /// Creates counting content that logs frames into `seen` and invokes `on_build` each frame.
    pub fn new(
        seen: Rc<Seen>,
        on_build: impl FnMut(usize, &FrameRequest) -> bool + 'static,
    ) -> Self {
        Self {
            seen,
            on_build: Box::new(on_build),
            on_input: None,
        }
    }

    /// Attaches an input callback to this counting content.
    pub fn with_input(
        mut self,
        on_input: impl FnMut(&WindowHandle, &InputEvent) -> bool + 'static,
    ) -> Self {
        self.on_input = Some(Box::new(on_input));

        self
    }
}

impl WindowContent for Counting {
    fn input(&mut self, window: &WindowHandle, event: &InputEvent) -> bool {
        match &mut self.on_input {
            Some(on_input) => on_input(window, event),
            None => false,
        }
    }

    fn build(&mut self, request: &FrameRequest) -> Built {
        let number = {
            let mut frames = self.seen.frames.borrow_mut();

            frames.push((request.size, request.scale, request.pixel_size));

            frames.len()
        };

        let animating = (self.on_build)(number, request);
        let bar = Command::Rect(RectCommand {
            rect: Rect::new(2.0 + (number % 20) as f32, 2.0, 10.0, 10.0),
            radii: CornerRadii::default(),
            fill: ShapeStyle::Color(Color::new(0.9, 0.2, 0.2, 1.0)),
            border: Color::CLEAR,
            border_width: 0.0,
        });

        Built {
            scene: Scene {
                size: request.size,
                scale: request.scale,
                background: request.background.unwrap_or(Color::BLACK),
                commands: vec![bar],
            },
            animating,
        }
    }
}

/// An [`App`] wired to a [`FakePlatform`] and an [`OffscreenBackend`] for headless integration
/// testing without a display server.
pub struct AppHarness {
    pub app: App,
    pub control: Rc<Control>,
    pub shown: Shown,
    /// What the app saves to, under the id that the test gives it with `App::id`.
    pub storage: Arc<FakeStorage>,
    platform: Option<FakePlatform>,
    backend: Option<OffscreenBackend>,
}

impl Default for AppHarness {
    fn default() -> Self {
        Self::new()
    }
}

impl AppHarness {
    /// Creates an app harness using `GpuOptions::from_env()`.
    pub fn new() -> Self {
        Self::with_options(GpuOptions::from_env())
    }

    /// Creates an app harness with custom GPU options.
    pub fn with_options(options: GpuOptions) -> Self {
        let (backend, shown) = OffscreenBackend::new(options);
        let (platform, control) = FakePlatform::new(shown.clone());
        let app = App::new();

        // Software adapters and Metal can compile initial pipelines slowly.
        app.set_first_frame_timeout(Duration::from_secs(30));
        app.set_stop_timeout(Duration::from_secs(60));

        let storage = FakeStorage::new();

        app.storage_backend(storage.clone());

        Self {
            app,
            control,
            shown,
            storage,
            platform: Some(platform),
            backend: Some(backend),
        }
    }

    /// Makes the offscreen backend draw on the thread that runs the app, as the web does.
    pub fn inline_renderer(&mut self) {
        self.backend = self.backend.take().map(OffscreenBackend::inline);
    }

    /// Runs the app to completion on the fake platform and offscreen backend.
    pub fn run(&mut self) -> Result<ExitCode, Error> {
        let platform = self.platform.take().ok_or_else(|| {
            Error::new(
                elg_core::ErrorKind::Usage,
                "AppHarness::run(): harness can only be run once",
            )
        })?;
        let backend = self.backend.take().ok_or_else(|| {
            Error::new(
                elg_core::ErrorKind::Usage,
                "AppHarness::run(): harness can only be run once",
            )
        })?;

        self.app.run_with(Box::new(platform), Box::new(backend))
    }

    /// Runs the app under a custom loop driver `drive`, as a window system loop does.
    pub fn run_on_loop(
        &mut self,
        drive: impl FnOnce(&mut dyn elg_platform::Host) -> Result<ExitCode, Error> + 'static,
    ) -> Result<ExitCode, Error> {
        let platform = self.platform.take().ok_or_else(|| {
            Error::new(
                elg_core::ErrorKind::Usage,
                "AppHarness::run_on_loop(): harness can only be run once",
            )
        })?;
        let backend = self.backend.take().ok_or_else(|| {
            Error::new(
                elg_core::ErrorKind::Usage,
                "AppHarness::run_on_loop(): harness can only be run once",
            )
        })?;

        self.app.run_on_loop(
            elg_platform::SystemLoop::new(drive),
            Box::new(platform),
            Box::new(backend),
        )
    }

    /// Runs on a custom graphics `backend` instead of the default offscreen one.
    pub fn run_on(&mut self, backend: Box<dyn elg_app::Backend>) -> Result<ExitCode, Error> {
        let platform = self.platform.take().ok_or_else(|| {
            Error::new(
                elg_core::ErrorKind::Usage,
                "AppHarness::run_on(): harness can only be run once",
            )
        })?;

        self.app.run_with(Box::new(platform), backend)
    }

    /// How many images were shown in `window`.
    pub fn images(&self, window: u32) -> u64 {
        images_in(&self.shown, window)
    }
}
