//! What the app needs of the graphics side: a render thread, and a way to show each window.

use elg_core::Error;
use elg_gpu::{GpuOptions, RawWindow};
use elg_platform::Window;
use elg_render::{
    FrameMailbox, OffscreenPresenter, Prepared, Record, RenderCommand, RenderThread, WindowId,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Starts the render thread and adds windows to it.
pub trait Backend {
    /// Starts the render thread, with `first` as its first window.
    fn start(
        &mut self,
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        first: (WindowId, &dyn Window),
    ) -> Result<RenderThread, Error>;

    /// The command that adds a window the render thread shows.
    fn add_window(&mut self, id: WindowId, window: &dyn Window) -> Result<RenderCommand, Error>;

    /// The same for a window that is see-through, as a popup is, where what is drawn blends with
    /// what is behind it by its alpha, as far as the system can.
    fn add_popup_window(
        &mut self,
        id: WindowId,
        window: &dyn Window,
    ) -> Result<RenderCommand, Error> {
        self.add_window(id, window)
    }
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
    ) -> Result<RenderThread, Error> {
        let raw = raw_window(first.1)?;

        RenderThread::start(mailbox, self.options, Some((first.0, raw)))
    }

    fn add_window(&mut self, id: WindowId, window: &dyn Window) -> Result<RenderCommand, Error> {
        Ok(RenderCommand::add_raw_window(id, raw_window(window)?))
    }

    fn add_popup_window(
        &mut self,
        id: WindowId,
        window: &dyn Window,
    ) -> Result<RenderCommand, Error> {
        Ok(RenderCommand::add_raw_popup_window(id, raw_window(window)?))
    }
}

/// What an [`OffscreenBackend`] has shown in each window.
pub type Shown = Arc<Mutex<HashMap<WindowId, Arc<Mutex<Record>>>>>;

/// Keeps what is shown in each window instead of showing it, for tests and for embedding.
pub struct OffscreenBackend {
    pub options: GpuOptions,
    shown: Shown,
}

impl OffscreenBackend {
    /// A backend, and the record of what it shows in each window.
    pub fn new(options: GpuOptions) -> (Self, Shown) {
        let shown = Shown::default();

        (
            Self {
                options,
                shown: shown.clone(),
            },
            shown,
        )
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
    ) -> Result<RenderThread, Error> {
        let id = first.0;
        let presenter = self.presenter(id);
        let options = self.options;

        RenderThread::start_with_context(mailbox, move || {
            Ok(Prepared {
                context: elg_gpu::GpuContext::new(options)?,
                first: Some((id, Box::new(presenter))),
            })
        })
    }

    fn add_window(&mut self, id: WindowId, _window: &dyn Window) -> Result<RenderCommand, Error> {
        let presenter = self.presenter(id);

        Ok(RenderCommand::AddWindow {
            window: id,
            make_presenter: Box::new(move |_| {
                Ok(Box::new(presenter) as Box<dyn elg_render::Presenter>)
            }),
        })
    }
}
