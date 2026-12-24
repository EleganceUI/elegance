//! What an app is asked before a window of it closes, and before it quits.

use crate::WindowHandle;
use elg_core::{AppCode, run_app_code};
use elg_reactive::DeferEffects;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What an app answers when it is asked whether a window may close, or whether it may quit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAnswer {
    /// It goes on now.
    Proceed,
    /// Nothing happens, unless [`CloseRequest::proceed`] is called later, as after the user was asked.
    Stay,
}

/// A window that is about to close, or the app that is about to quit, for the handler of
/// [`App::on_close_request`](crate::App::on_close_request). It is cheap to copy and can be kept for as long as it
/// takes the user to answer.
///
/// It belongs to the UI thread and cannot be sent to another one, which an [`AppHandle`](crate::AppHandle) can. An app
/// that saves on another thread keeps the request on the UI thread, as in what its dialog knows, has the thread say
/// with [`post_to_ui_thread`](elg_core::post_to_ui_thread) that it is done, and calls [`proceed`](Self::proceed) then.
#[derive(Clone)]
pub struct CloseRequest {
    window: Option<WindowHandle>,
    ends_app: bool,
    quit: Rc<Cell<bool>>,
}

impl std::fmt::Debug for CloseRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloseRequest")
            .field("window", &self.window)
            .field("ends_app", &self.ends_app)
            .finish_non_exhaustive()
    }
}

impl CloseRequest {
    /// The window that would close, or `None` when the whole app would quit.
    pub fn window(&self) -> Option<&WindowHandle> {
        self.window.as_ref()
    }

    /// Whether the app would be over: it would quit, or the window is its last one.
    pub fn ends_app(&self) -> bool {
        self.ends_app
    }

    /// Closes the window or quits after all, without asking again. It does nothing once the window is gone or the
    /// app is not running.
    pub fn proceed(&self) {
        match &self.window {
            Some(window) => window.close_unasked(),
            None => self.quit.set(true),
        }
    }
}

type Handler = Rc<dyn Fn(&CloseRequest) -> CloseAnswer>;

/// The handler of an app, and whether the app agreed to quit since it was asked.
#[derive(Default)]
pub(crate) struct Closing {
    handler: RefCell<Option<Handler>>,
    quit: Rc<Cell<bool>>,
}

impl Closing {
    pub fn set_handler(&self, handler: Handler) {
        *self.handler.borrow_mut() = Some(handler);
    }

    /// Forgets what a run before this one agreed to.
    pub fn begin_run(&self) {
        self.quit.set(false);
    }

    /// Whether the app agreed to quit and has not been told to yet.
    pub fn agreed_to_quit(&self) -> bool {
        self.quit.get()
    }

    /// Whether the app agreed to quit since this was last asked.
    pub fn take_quit(&self) -> bool {
        self.quit.replace(false)
    }

    /// Asks the app whether the window may close, or with none whether it may quit itself. An app without a handler
    /// lets everything go, and so does one whose handler panics, which could not be ended otherwise. The effects of
    /// what the handler changes run with those of the turn.
    pub fn ask(&self, window: Option<WindowHandle>, ends_app: bool) -> CloseAnswer {
        let Some(handler) = self.handler.borrow().clone() else {
            return CloseAnswer::Proceed;
        };
        let request = CloseRequest {
            window,
            ends_app,
            quit: self.quit.clone(),
        };
        let mut answer = CloseAnswer::Proceed;
        let _defer = DeferEffects::new();

        run_app_code(AppCode::EventHandler, || answer = handler(&request));

        answer
    }
}
