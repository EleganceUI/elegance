//! The media of each operating system: what captures from cameras and what plays video.
//!
//! This module is where media code that belongs to one system lives; `elg-media` has only the
//! interface ([`MediaBackend`]) and what is the same everywhere. The app installs what
//! [`backend`] gives with `set_media_backend`.

use elg_media::MediaBackend;
use std::sync::Arc;

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod camera_worker;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod nv12;
#[cfg(any(target_os = "macos", windows))]
mod video_worker;
#[cfg(windows)]
mod windows;

/// The backend of this system, or none where there is nothing to give yet.
pub fn backend() -> Option<Arc<dyn MediaBackend>> {
    #[cfg(target_os = "linux")]
    {
        Some(Arc::new(linux::LinuxMedia))
    }

    #[cfg(target_os = "macos")]
    {
        Some(Arc::new(macos::MacMedia))
    }

    #[cfg(windows)]
    {
        Some(Arc::new(windows::WindowsMedia))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        None
    }
}
