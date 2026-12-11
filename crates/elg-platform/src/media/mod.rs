//! The media of each operating system: what captures from cameras, and later what plays video.
//!
//! This module is where media code that belongs to one system lives; `elg-media` has only the
//! interface ([`MediaBackend`]) and what is the same everywhere. The app installs what
//! [`backend`] gives with `set_media_backend`.

use elg_media::MediaBackend;
use std::sync::Arc;

#[cfg(target_os = "linux")]
mod linux;

/// The backend of this system, or none where there is nothing to give yet.
pub fn backend() -> Option<Arc<dyn MediaBackend>> {
    #[cfg(target_os = "linux")]
    {
        Some(Arc::new(linux::LinuxMedia))
    }

    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}
