//! What this build has of the system, for the layers above that must not know which one it is: the
//! services of the desktop and the platform that runs an app. Without the `system` feature there is
//! none of them, as on the web, where the page is the window system and the browser has the services.

use crate::desktop::DesktopBackend;
use crate::{Platform, SystemLoop};
use elg_core::Error;
use elg_media::MediaBackend;
use std::sync::Arc;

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

/// The desktop services of the system (dialogs, notifications, the badge, the tray): none where there
/// are none, or this is built without `system`.
pub fn system_desktop_backend() -> Option<Arc<dyn DesktopBackend>> {
    #[cfg(feature = "system")]
    {
        crate::desktop::native::backend()
    }

    #[cfg(not(feature = "system"))]
    {
        None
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
