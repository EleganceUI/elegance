//! The platform of a page: one window, which is a canvas in an element of it.

use super::shared::{Shared, request_turn};
use super::window::{WebWindow, canvas_handles, make_canvas};
use crate::{Clipboard, Event, Handles, Platform, Waker, Window, WindowDesc, WindowId};
use elg_core::{Error, ErrorKind};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// The platform of a page. It makes its window as a canvas inside `mount`, the element that the page
/// has for the app, which has the size that the window is to have.
pub struct WebPlatform {
    mount: web_sys::Element,
    shared: Rc<Shared>,
    window: Option<WebWindow>,
    /// The canvas of the first window, made with the platform so that the graphics can be made for
    /// it before the window is.
    spare: Option<(WindowId, web_sys::HtmlCanvasElement)>,
    next_id: u32,
}

impl WebPlatform {
    /// A platform whose window goes in the element with the id `mount`.
    pub fn new(mount: &str) -> Result<Self, Error> {
        let element = super::dom::document()?
            .get_element_by_id(mount)
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::Platform,
                    format!("the page has no element with the id \"{mount}\""),
                )
            })?;

        let first = WindowId(1);
        let canvas = make_canvas(first, &element)?;

        Ok(Self {
            mount: element,
            shared: Rc::new(Shared::default()),
            window: None,
            spare: Some((first, canvas)),
            next_id: first.0,
        })
    }

    /// The handles of the canvas that the first window will be, which is there already: what the
    /// graphics are made for. None once the window is made.
    pub fn first_window_handles(&self) -> Option<Handles> {
        self.spare.as_ref().map(|(id, _)| canvas_handles(*id))
    }
}

impl Platform for WebPlatform {
    fn create_window(&mut self, desc: &WindowDesc) -> Result<WindowId, Error> {
        if desc.popup.is_some() {
            return Err(Error::new(
                ErrorKind::Usage,
                "a page has no popups that are windows of their own",
            ));
        }

        if self.window.is_some() {
            return Err(Error::new(
                ErrorKind::Usage,
                "a page has one window: the app has made it already",
            ));
        }

        let id = WindowId(self.next_id);

        self.next_id += 1;

        // The first window is on the canvas that was made for it; one made after is on its own.
        let canvas = match self.spare.take() {
            Some((spare, canvas)) if spare == id => canvas,
            _ => make_canvas(id, &self.mount)?,
        };

        self.window = Some(WebWindow::create(id, desc, canvas, self.shared.clone())?);

        Ok(id)
    }

    fn destroy_window(&mut self, window: WindowId) {
        if self.window.as_ref().is_some_and(|w| w.id() == window) {
            self.window = None;
        }
    }

    fn window(&self, window: WindowId) -> Option<&dyn Window> {
        self.window
            .as_ref()
            .filter(|w| w.id() == window)
            .map(|w| w as &dyn Window)
    }

    // A page cannot wait: it runs the turns of the app itself, and a wait would be the end of it.
    fn wait_event(&mut self, _timeout: Option<Duration>) -> Option<Event> {
        self.poll_event()
    }

    fn poll_event(&mut self) -> Option<Event> {
        // The display can change its scale without a word of it to the canvas.
        if let Some(window) = &self.window {
            window.refresh();
        }

        self.shared.pop()
    }

    fn update_accessibility(&mut self, window: WindowId, tree: &crate::AccessSnapshot) {
        if let Some(own) = self.window.as_ref().filter(|w| w.id() == window) {
            own.update_accessibility(tree);
        }
    }

    fn clipboard(&mut self) -> Option<Rc<dyn Clipboard>> {
        Some(self.shared.clipboard())
    }

    fn monitors(&self) -> Vec<crate::MonitorInfo> {
        super::dom::current_monitor().into_iter().collect()
    }

    fn waker(&self) -> Waker {
        Arc::new(request_turn)
    }

    fn supports_multiple_windows(&self) -> bool {
        false
    }

    fn can_wait(&self) -> bool {
        false
    }

    #[cfg(feature = "webview")]
    fn webview_backend(&self, window: WindowId) -> Option<Rc<dyn crate::webview::WebViewBackend>> {
        self.window
            .as_ref()
            .filter(|w| w.id() == window)
            .map(|_| Rc::new(super::webview::WebIframeBackend::new(self.mount.clone())) as _)
    }
}
