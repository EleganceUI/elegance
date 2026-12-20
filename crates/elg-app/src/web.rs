//! Running an app in a page: the one place of this crate that is for the web alone. The page runs
//! the turns of the loop itself, so the app is started and handed to it.

use crate::{App, InlineBackend, Step};
use elg_core::{Error, ErrorKind, log_error};
use elg_platform::web::{
    Scheduler, WebPlatform, default_mount, explain_missing_webgpu, init, mark, mark_state,
    query_param, show_failure,
};
use elg_render::gpu::{EffectsSetting, GpuOptions};
use elg_ui::Fonts;
use std::cell::RefCell;

impl App {
    /// Moves what the app has to a new app, leaving this one empty: for a run that outlives the call
    /// that starts it, as one in a page does.
    pub(crate) fn detach(&self) -> App {
        App {
            windows: RefCell::new(self.windows.take()),
            error_handler: self.error_handler.clone(),
            quit: self.quit.clone(),
            fonts: RefCell::new(self.fonts.take()),
            menu_bar: self.menu_bar.clone(),
            desktop: RefCell::new(self.desktop.take()),
            inspector: std::cell::Cell::new(self.inspector.get()),
            running: std::cell::Cell::new(false),
            first_frame_timeout: std::cell::Cell::new(self.first_frame_timeout.get()),
            frame_clock: std::cell::Cell::new(self.frame_clock.get()),
            gate_timeout: std::cell::Cell::new(self.gate_timeout.get()),
            stop_timeout: std::cell::Cell::new(self.stop_timeout.get()),
        }
    }

    /// What [`run`](Self::run) does in a page: the app goes to the element with the id `app` and
    /// is started there, and the call returns.
    pub(crate) fn run_here(&self) -> Result<std::process::ExitCode, Error> {
        let app = self.detach();
        let mount = default_mount();

        wasm_bindgen_futures::spawn_local(async move {
            // The failure is in the page, and in the console; there is no one to return it to.
            let _ = app.run_web(&mount).await;
        });

        Ok(std::process::ExitCode::SUCCESS)
    }

    /// Runs the app in the element of the page with the id `mount`, which has the size of the
    /// window, and which the canvas of the app fills. It returns when the app is started: the page
    /// runs it from then on, a turn at a time, until the app ends. The word `ready` is in the
    /// attribute `data-elegance` of the root element of the page when it has started and `failed` when it could not or
    /// when something went wrong that ended it.
    ///
    /// The app makes one window, with no popups of their own, as there are none on a page.
    pub(crate) async fn run_web(self, mount: &str) -> Result<(), Error> {
        init(mount);
        mark("elegance:program-started");

        match self.start_web(mount).await {
            Ok(()) => {
                mark_state("ready");

                Ok(())
            }
            Err(error) => {
                show_failure(mount, &error.to_string());

                Err(error)
            }
        }
    }

    async fn start_web(self, mount: &str) -> Result<(), Error> {
        // An app that brought no fonts has Inter, which is in the program.
        if self.fonts.borrow().is_none() {
            *self.fonts.borrow_mut() = Some(Fonts::bundled(elg_text::FontLibrary::new(), None));
        }

        // The canvas is made first: the graphics are chosen for it.
        let platform = WebPlatform::new(mount)?;
        let handles = platform.first_window_handles().ok_or_else(|| {
            Error::new(ErrorKind::Platform, "the page has no canvas for the window")
        })?;

        // WebGPU where the browser has it, and WebGL where it has not (an old browser, a phone).
        let backend = match InlineBackend::for_window(gpu_options(), handles).await {
            Ok(backend) => backend,
            Err(error) => {
                let why = explain_missing_webgpu().await;

                return Err(Error::new(
                    ErrorKind::Gpu,
                    format!("this page needs WebGPU or WebGL: {why}\n\n({error})"),
                ));
            }
        };

        mark("elegance:gpu-ready");

        let mut run = self.start_stepped(Box::new(platform), Box::new(backend))?;
        let mount = mount.to_owned();

        let mut told = false;
        let mut first = true;

        Scheduler::start(move || match run.step() {
            Step::Next(next) => {
                // The first turn makes the first frame.
                if first {
                    first = false;

                    mark("elegance:first-turn-done");
                }

                // The loop must never wait for the renderer here: a wait would stop the page.
                if !told && run.blocked_waits() > 0 {
                    told = true;

                    log_error("the loop waited for the renderer, which a page cannot do");
                }

                Some(next)
            }
            Step::Finished(result) => {
                match result {
                    Ok(_) => mark_state("finished"),
                    Err(error) => {
                        log_error(&error.to_string());
                        show_failure(&mount, &error.to_string());
                    }
                }

                None
            }
        })?;

        Ok(())
    }
}

/// The options of the graphics: `?effects=full` or `?effects=fewer` in the address of the page says
/// which effects to draw, as `ELG_GPU_EFFECTS` does on the desktop; by default the adapter decides.
fn gpu_options() -> GpuOptions {
    let effects = match query_param("effects").as_deref() {
        Some("full") => EffectsSetting::Full,
        Some("fewer") => EffectsSetting::Fewer,
        _ => EffectsSetting::Auto,
    };

    GpuOptions {
        effects,
        ..GpuOptions::default()
    }
}
