//! Running an app on a desktop: in the windows of the system, on the thread that is the process's
//! main thread. (In a page the same call is in `web.rs`.)

use crate::{App, SurfaceBackend};
use elg_core::{Error, ErrorKind};
use elg_render::gpu::GpuOptions;
use std::process::ExitCode;

impl App {
    pub(crate) fn run_here(&self) -> Result<ExitCode, Error> {
        // ELG_PROFILE=1 says each second where the time went.
        install_profilers();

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

        // The loop of the window system runs the app: the platform is given to the run, and the loop is
        // run with the run in it.
        let (system, platform) = on_main_thread(elg_platform::system_desktop)?;
        let backend = SurfaceBackend {
            options: GpuOptions::from_env(),
        };

        self.run_on_loop(system, platform, Box::new(backend))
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

/// `ELG_PROFILE=puffin` (with the `puffin` feature) sends the zones to puffin and serves them to
/// `puffin_viewer`; `ELG_PROFILE=1` prints a summary each second.
fn install_profilers() {
    #[cfg(feature = "puffin")]
    if elg_core::profile_puffin::install_from_env() {
        serve_puffin();

        return;
    }

    elg_core::profile_summary::install_from_env();
}

/// Where `puffin_viewer` connects to: its own default.
#[cfg(feature = "puffin")]
const PUFFIN_ADDRESS: &str = "127.0.0.1:8585";

#[cfg(feature = "puffin")]
fn serve_puffin() {
    use std::sync::OnceLock;

    static SERVER: OnceLock<puffin_http::Server> = OnceLock::new();

    match puffin_http::Server::new(PUFFIN_ADDRESS) {
        Ok(server) => {
            let _ = SERVER.set(server);

            elg_core::log_message(
                elg_core::log::LogLevel::Info,
                &format!("profile: connect puffin_viewer to {PUFFIN_ADDRESS}"),
            );
        }
        Err(error) => {
            elg_core::log_warning(&format!("the profile server could not start: {error}"));
        }
    }
}
