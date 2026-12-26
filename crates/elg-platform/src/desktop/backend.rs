//! What a system gives to the desktop services of an app.
//!
//! The methods are called on the UI thread, never block, and are given plain closures that may be
//! called from any thread: the callbacks of an app are not `Send`, and the public side keeps them
//! on the UI thread and answers through these. A backend that does not support something does
//! nothing, and says it in the log.

use crate::desktop::files::DialogFilter;
use crate::desktop::launcher::ProgressState;
use crate::desktop::tray::TrayEntry;
use elg_core::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a backend calls when it has the answer to a request, once, from any thread.
pub type Done<T> = Box<dyn FnOnce(T) + Send>;

/// A number for a tray icon, given by the public side.
pub type TrayId = u64;

/// What a backend calls for what happens to a tray icon, from any thread.
pub type TrayEvents = Arc<dyn Fn(TrayEvent) + Send + Sync>;

/// What is asked of a dialog for files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogKind {
    OpenFiles {
        multiple: bool,
    },
    /// Answers with no path or one.
    SaveFile {
        name: String,
    },
    Folders {
        multiple: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogRequest {
    pub kind: DialogKind,
    /// An empty list is all files.
    pub filters: Vec<DialogFilter>,
    pub directory: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationRequest {
    pub title: String,
    pub body: String,
    /// Whether it is told when the notification is clicked.
    pub clickable: bool,
}

/// What became of a notification that was asked to be followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotificationOutcome {
    Clicked,
    #[default]
    Dismissed,
}

/// What a tray icon is made with.
#[derive(Debug, Clone)]
pub struct TrayConfig {
    pub picture: Arc<elg_render::display::Image>,
    pub tooltip: String,
    pub menu: Vec<TrayEntry>,
}

/// An entry of the menu was chosen. A backend flips a check box itself and says what it became.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayEvent {
    pub entry: u32,
    pub checked: Option<bool>,
}

/// A system that has no desktop services: dialogs answer that nothing was chosen, and the rest does
/// nothing. What an app runs with where the platform gives nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoDesktop;

impl DesktopBackend for NoDesktop {}

/// The services of the desktop on one system.
pub trait DesktopBackend: Send + Sync {
    /// Opens a dialog and calls `done` with the paths that were chosen, none when it was cancelled
    /// or failed.
    fn choose(&self, request: DialogRequest, done: Done<Vec<PathBuf>>) {
        drop(request);
        done(Vec::new());
    }

    /// Shows a notification. When it is clickable, `done` is called with what became of it.
    fn notify(&self, request: NotificationRequest, done: Option<Done<NotificationOutcome>>) {
        let _ = (request, done);
    }

    /// A short label on the icon of the app; only a number is shown where that is all there is.
    fn set_badge(&self, text: Option<String>) {
        let _ = text;
    }

    /// A progress bar on the icon of the app; the fraction is from 0 to 1.
    fn set_progress(&self, fraction: Option<f64>, state: ProgressState) {
        let _ = (fraction, state);
    }

    fn create_tray(&self, id: TrayId, config: TrayConfig, events: TrayEvents) {
        let _ = (id, config, events);
    }

    fn set_tray_tooltip(&self, id: TrayId, tooltip: String) {
        let _ = (id, tooltip);
    }

    fn set_tray_menu(&self, id: TrayId, menu: Vec<TrayEntry>) {
        let _ = (id, menu);
    }

    fn remove_tray(&self, id: TrayId) {
        let _ = id;
    }

    /// Opens an external URL in the default browser or handler.
    fn open_url(&self, url: &str) -> Result<(), Error> {
        let _ = url;

        Err(Error::platform(
            "opening URLs is not supported on this platform",
        ))
    }

    /// Opens a local file or directory with the system's default application.
    fn open_path(&self, path: &Path) -> Result<(), Error> {
        let _ = path;

        Err(Error::platform(
            "opening local paths is not supported on this platform",
        ))
    }

    /// Reveals a local file or directory in the system file manager (Finder, Explorer, or the
    /// desktop file manager on Linux).
    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), Error> {
        let _ = path;

        Err(Error::platform(
            "revealing paths in the file manager is not supported on this platform",
        ))
    }

    /// The app is over: what was kept for it goes.
    fn end_session(&self) {}
}
