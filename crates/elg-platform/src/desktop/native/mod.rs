//! The desktop services of each operating system: what the app's dialogs, notifications, badge and
//! progress, and tray icon are made of.
//!
//! The parent module has the interface ([`DesktopBackend`]) and what is the same everywhere; this
//! module is where code that belongs to one system lives, a folder for each. `App::new` asks for [`backend`].

use crate::desktop::DesktopBackend;
use std::sync::Arc;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod rfd_dialogs;
#[cfg(windows)]
mod windows;

/// The backend of this system, or none where there is nothing to give.
pub fn backend() -> Option<Arc<dyn DesktopBackend>> {
    #[cfg(target_os = "linux")]
    {
        Some(Arc::new(linux::LinuxDesktop::new()))
    }

    #[cfg(target_os = "macos")]
    {
        Some(Arc::new(macos::MacDesktop))
    }

    #[cfg(windows)]
    {
        Some(Arc::new(windows::WindowsDesktop))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        None
    }
}

/// How full a bar of progress is shown, from what was asked: none where there is no bar, and full for one that is
/// busy with no fraction, where the system has no bar that says so (Windows has one).
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn shown_progress(fraction: Option<f64>, state: crate::desktop::ProgressState) -> Option<f64> {
    match state {
        crate::desktop::ProgressState::Indeterminate => Some(1.0),
        _ => fraction,
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
/// Flips the check box with this number, wherever it is in the menu, and says what it became.
fn flip(entries: &mut [crate::desktop::TrayEntry], id: u32) -> Option<bool> {
    for entry in entries {
        match &mut entry.kind {
            crate::desktop::TrayEntryKind::Check { checked } if entry.id == id => {
                *checked = !*checked;

                return Some(*checked);
            }
            crate::desktop::TrayEntryKind::Submenu(inner) => {
                if let Some(now) = flip(inner, id) {
                    return Some(now);
                }
            }
            _ => {}
        }
    }

    None
}

#[cfg(target_os = "linux")]
#[doc(hidden)]
pub mod testing {
    //! What the tests of this crate reach into.
    pub use crate::desktop::native::linux::LinuxDesktop;
}
