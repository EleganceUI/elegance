//! What this build has of the system, for the layers above that must not know which one it is: the
//! services of the desktop and the platform that runs an app. Without the `system` feature there is
//! none of them, as on the web, where the page is the window system and the browser has the services.

use crate::desktop::DesktopBackend;
use crate::storage::StorageBackend;
use crate::{HistoryBackend, HistoryMode, Platform, SystemLoop};
use elg_core::Error;
use elg_media::MediaBackend;
use std::rc::Rc;
use std::sync::Arc;

/// Whether a window can be opened from this process now. macOS and Windows have a window system for every program that
/// runs in a user's session. Elsewhere it is a display server that the environment names (X11's `DISPLAY`, Wayland's
/// `WAYLAND_DISPLAY` or `WAYLAND_SOCKET`), and a process without one, as on a server with no desktop, can make no
/// window. False where this is built without `system`.
pub fn system_has_display() -> bool {
    #[cfg(feature = "system")]
    {
        crate::windowing::display_available()
    }

    #[cfg(not(feature = "system"))]
    {
        false
    }
}

/// The media backend of the system: none where there is none, or this is built without `system`.
pub fn system_media_backend() -> Option<Arc<dyn MediaBackend>> {
    #[cfg(feature = "system")]
    {
        crate::media::backend()
    }

    #[cfg(not(feature = "system"))]
    {
        None
    }
}

/// The desktop services of the system (dialogs, notifications, the badge, the tray, external
/// launchers): native services on desktop, browser launcher on the web, none otherwise.
pub fn system_desktop_backend() -> Option<Arc<dyn DesktopBackend>> {
    #[cfg(feature = "system")]
    {
        crate::desktop::native::backend()
    }

    #[cfg(all(not(feature = "system"), target_arch = "wasm32"))]
    {
        Some(Arc::new(crate::web::WebDesktop))
    }

    #[cfg(all(not(feature = "system"), not(target_arch = "wasm32")))]
    {
        None
    }
}

/// Where the values of an app are kept: by the system on a desktop, and by the browser on the web, none otherwise.
pub fn system_storage_backend() -> Option<Arc<dyn StorageBackend>> {
    #[cfg(feature = "system")]
    {
        Some(crate::storage::native::backend())
    }

    #[cfg(all(not(feature = "system"), target_arch = "wasm32"))]
    {
        Some(Arc::new(crate::web::WebStorage::default()))
    }

    #[cfg(all(not(feature = "system"), not(target_arch = "wasm32")))]
    {
        None
    }
}

/// The history backend for the active platform: browser History API on Web (`wasm32`), and an
/// in-memory history stack seeded with `initial_url` (or `"/"`) on Desktop and headless targets.
pub fn system_history(mode: HistoryMode, initial_url: Option<&str>) -> Rc<dyn HistoryBackend> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = initial_url;

        Rc::new(crate::web::WebHistory::new(mode))
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        Rc::new(crate::MemoryHistory::with_mode(
            initial_url.unwrap_or("/"),
            mode,
        ))
    }
}

/// The platform that runs an app in this process, which the window system allows only the main thread
/// to make. An error where this is built without `system`: such a build says how it starts an app.
pub fn system_platform() -> Result<Box<dyn Platform>, Error> {
    #[cfg(feature = "system")]
    {
        Ok(Box::new(crate::windowing::WinitPlatform::new()?))
    }

    #[cfg(not(feature = "system"))]
    {
        Err(Error::new(
            elg_core::ErrorKind::Usage,
            "this build has no window system of its own to run an app on",
        ))
    }
}

/// The loop of the window system and the platform of the program that it will run: the program is
/// given the platform, and the loop is run with the program. Which the window system allows only the main
/// thread to make. An error where this is built without `system`.
pub fn system_desktop() -> Result<(SystemLoop, Box<dyn Platform>), Error> {
    #[cfg(feature = "system")]
    {
        let (looped, platform) = crate::windowing::DesktopLoop::new()?;

        Ok((
            SystemLoop::new(move |host| looped.run(host)),
            Box::new(platform),
        ))
    }

    #[cfg(not(feature = "system"))]
    {
        Err(Error::new(
            elg_core::ErrorKind::Usage,
            "this build has no window system of its own to run an app on",
        ))
    }
}
