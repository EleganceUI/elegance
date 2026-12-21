//! macOS: the services of the desktop through AppKit. Dialogs are `rfd`'s, which shows the panels of AppKit; the
//! badge and the bar of progress are the Dock tile's.

mod dock;

use crate::desktop::{DesktopBackend, DialogRequest, Done, ProgressState};
use std::path::PathBuf;

/// What this system gives for the desktop. AppKit's objects belong to the main thread, which is the UI thread of an
/// app and the one that calls this; they are kept by the modules, not here.
#[derive(Default)]
pub struct MacDesktop;

impl DesktopBackend for MacDesktop {
    fn choose(&self, request: DialogRequest, done: Done<Vec<PathBuf>>) {
        super::dialogs::choose(request, done);
    }

    fn set_badge(&self, text: Option<String>) {
        dock::set_badge(text);
    }

    fn set_progress(&self, fraction: Option<f64>, state: ProgressState) {
        dock::set_progress(fraction, state);
    }
}
