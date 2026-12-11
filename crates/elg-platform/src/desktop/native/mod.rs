//! The desktop services of each operating system: what the app's dialogs, notifications, badge and
//! progress, and tray icon are made of.
//!
//! The parent module has the interface ([`DesktopBackend`]) and what is the same everywhere; this
//! module is where code that belongs to one system lives. `App::new` asks for [`backend`].

use crate::desktop::DesktopBackend;
use std::sync::Arc;

#[cfg(target_os = "linux")]
mod linux;

/// The backend of this system, or none where there is nothing to give yet.
pub fn backend() -> Option<Arc<dyn DesktopBackend>> {
    #[cfg(target_os = "linux")]
    {
        Some(Arc::new(linux::LinuxDesktop::new()))
    }

    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
#[doc(hidden)]
pub mod testing {
    //! What the tests of this crate reach into.
    pub use crate::desktop::native::linux::LinuxDesktop;
}
