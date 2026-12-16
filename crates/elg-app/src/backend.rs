//! What the app needs of the graphics side: a render thread, and a way to show each window.

use elg_core::Error;
use elg_platform::Window;
use elg_render::gpu::{GpuContext, GpuOptions, RawWindow, SurfacePresenter, WindowSurface};
use elg_render::{
    FrameMailbox, OffscreenPresenter, Prepared, Record, RenderCommand, RenderThread, WindowId,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Starts the render thread and adds windows to it.
pub trait Backend {
    /// Starts the render thread, with `first` as its first window.
    ///
    /// `see_through`: whether the first window is see-through, as in [`add_window`](Self::add_window).
    fn start(
        &mut self,
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        first: (WindowId, &dyn Window),
        see_through: bool,
    ) -> Result<RenderThread, Error>;

    /// The command that adds a window the render thread shows. `see_through`: what is drawn blends
    /// with what is behind the window by its alpha, as far as the system can, as a popup's does.
    fn add_window(
        &mut self,
        id: WindowId,
        window: &dyn Window,
        see_through: bool,
    ) -> Result<RenderCommand, Error>;
}

/// The handles of a window, for the render thread.
fn raw_window(window: &dyn Window) -> Result<RawWindow, Error> {
    let handles = window.handles()?;

    // SAFETY: the app destroys a window only after the render thread has removed it, and destroys
    // none of its windows, nor the platform, unless the render thread has stopped.
    Ok(unsafe { RawWindow::new(handles.display, handles.window) })
}

/// Draws in the system's windows, through surfaces made from their handles.
pub struct SurfaceBackend {
    pub options: GpuOptions,
}

impl Backend for SurfaceBackend {
    fn start(
        &mut self,
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        first: (WindowId, &dyn Window),
        see_through: bool,
    ) -> Result<RenderThread, Error> {
        let raw = raw_window(first.1)?;

        RenderThread::start(mailbox, self.options, Some((first.0, raw)), see_through)
    }

    fn add_window(
        &mut self,
        id: WindowId,
        window: &dyn Window,
        see_through: bool,
    ) -> Result<RenderCommand, Error> {
        Ok(RenderCommand::add_raw_window(
            id,
            raw_window(window)?,
            see_through,
        ))
    }
}

/// Draws in the system's windows on the thread that drives it, with a context that was made before:
/// awaited, where the thread cannot wait for it. No thread is started, and nothing waits.
pub struct InlineBackend {
    context: Option<GpuContext>,
    /// The surface that the context was chosen for, which the first window is shown on.
    surface: Option<WindowSurface>,
    recover_lost_device: bool,
}

impl InlineBackend {
    /// A backend that draws on `context`, and does not replace a device that is lost: that waits for
    /// an adapter, and the run ends with an error instead.
    pub fn new(context: GpuContext) -> Self {
        Self {
            context: Some(context),
            surface: None,
            recover_lost_device: false,
        }
    }

    /// A backend whose graphics are chosen for the window that `handles` name, which must be there
    /// already and stay until the run has ended: the adapter is one that can show on it, which on
    /// the web is how the choice between WebGPU and WebGL is made (a canvas has one kind of
    /// context, and WebGL has no adapter without a canvas).
    pub async fn for_window(
        options: GpuOptions,
        handles: elg_platform::Handles,
    ) -> Result<Self, Error> {
        // SAFETY: the caller keeps the window, which the platform made, until the run has ended.
        let raw = unsafe { RawWindow::new(handles.display, handles.window) };
        let (context, surface) = GpuContext::new_for_surface_async(options, |instance| {
            match raw.make_surface(instance) {
                Ok(surface) => Some(surface),
                Err(error) => {
                    elg_core::log_warning(&format!("no surface for the window: {error}"));

                    None
                }
            }
        })
        .await?;

        elg_core::log_message(
            elg_core::LogLevel::Info,
            &format!(
                "the graphics adapter is {} ({:?}, {:?}), effects: {:?}",
                context.info().name,
                context.info().backend,
                context.kind(),
                context.effects()
            ),
        );

        Ok(Self {
            context: Some(context),
            surface,
            recover_lost_device: false,
        })
    }

    /// Says whether a lost device is replaced, which waits for an adapter.
    pub fn recover_lost_device(mut self, recover: bool) -> Self {
        self.recover_lost_device = recover;

        self
    }
}

impl Backend for InlineBackend {
    fn start(
        &mut self,
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        first: (WindowId, &dyn Window),
        see_through: bool,
    ) -> Result<RenderThread, Error> {
        let raw = raw_window(first.1)?;
        let context = self.context.take().ok_or_else(|| {
            Error::new(
                elg_core::ErrorKind::Usage,
                "the graphics context of this backend was used already",
            )
        })?;
        let presenter =
            SurfacePresenter::new(&context, raw, self.surface.take())?.transparent(see_through);

        RenderThread::start_inline(
            mailbox,
            Prepared {
                context,
                first: Some((first.0, Box::new(presenter))),
            },
            self.recover_lost_device,
        )
    }

    fn add_window(
        &mut self,
        id: WindowId,
        window: &dyn Window,
        see_through: bool,
    ) -> Result<RenderCommand, Error> {
        Ok(RenderCommand::add_raw_window(
            id,
            raw_window(window)?,
            see_through,
        ))
    }
}

/// What an [`OffscreenBackend`] has shown in each window.
pub type Shown = Arc<Mutex<HashMap<WindowId, Arc<Mutex<Record>>>>>;

/// Keeps what is shown in each window instead of showing it, for tests and for embedding.
pub struct OffscreenBackend {
    pub options: GpuOptions,
    shown: Shown,
    inline: bool,
}

impl OffscreenBackend {
    /// A backend, and the record of what it shows in each window.
    pub fn new(options: GpuOptions) -> (Self, Shown) {
        let shown = Shown::default();

        (
            Self {
                options,
                shown: shown.clone(),
                inline: false,
            },
            shown,
        )
    }

    /// Draws on the thread that drives the run instead of one of its own, as the web does. For a
    /// host that has threads to wait on (tests): it makes its graphics context by waiting, and reads
    /// pixels back by waiting, which a page cannot do (`InlineBackend` is the one for a page).
    pub fn inline(mut self) -> Self {
        self.inline = true;

        self
    }

    fn presenter(&self, id: WindowId) -> OffscreenPresenter {
        let (presenter, record) = OffscreenPresenter::new();

        self.shown
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, record);

        presenter
    }
}

impl Backend for OffscreenBackend {
    fn start(
        &mut self,
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        first: (WindowId, &dyn Window),
        _see_through: bool,
    ) -> Result<RenderThread, Error> {
        let id = first.0;
        let presenter = self.presenter(id);
        let options = self.options;

        if self.inline {
            let prepared = Prepared {
                context: elg_render::gpu::GpuContext::new(options)?,
                first: Some((id, Box::new(presenter))),
            };

            return RenderThread::start_inline(mailbox, prepared, true);
        }

        RenderThread::start_with_context(mailbox, move || {
            Ok(Prepared {
                context: elg_render::gpu::GpuContext::new(options)?,
                first: Some((id, Box::new(presenter))),
            })
        })
    }

    fn add_window(
        &mut self,
        id: WindowId,
        _window: &dyn Window,
        _see_through: bool,
    ) -> Result<RenderCommand, Error> {
        let presenter = self.presenter(id);

        Ok(RenderCommand::AddWindow {
            window: id,
            make_presenter: Box::new(move |_| {
                Ok(Box::new(presenter) as Box<dyn elg_render::Presenter>)
            }),
        })
    }
}
