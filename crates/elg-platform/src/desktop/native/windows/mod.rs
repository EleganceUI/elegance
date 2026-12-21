//! Windows: the services of the desktop through Win32 and the shell. Dialogs are `rfd`'s, which shows the common
//! item dialog; the badge and the bar of progress are the taskbar buttons'.

mod taskbar;

use crate::desktop::{DesktopBackend, DialogRequest, Done, ProgressState};
use std::path::PathBuf;

/// What this system gives for the desktop. What it makes belongs to the thread of the windows, which is the UI thread
/// of an app and the one that calls this; it is kept by the modules, not here.
#[derive(Default)]
pub struct WindowsDesktop;

impl DesktopBackend for WindowsDesktop {
    fn choose(&self, request: DialogRequest, done: Done<Vec<PathBuf>>) {
        super::dialogs::choose(request, done);
    }

    fn set_badge(&self, text: Option<String>) {
        taskbar::set_badge(text);
    }

    fn set_progress(&self, fraction: Option<f64>, state: ProgressState) {
        taskbar::set_progress(fraction, state);
    }
}
