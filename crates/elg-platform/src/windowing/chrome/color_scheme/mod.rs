//! The colour scheme of the system, where the window system does not say it of a window. winit says it on macOS and
//! Windows (`Window::theme`, `ThemeChanged`), and nothing of the system's on Linux, where the desktop's portal has it
//! (`linux.rs`). What is known here is what a window says when winit says nothing, and a change is told to every
//! window.

use std::sync::atomic::{AtomicU8, Ordering};

#[cfg(target_os = "linux")]
mod linux;

const UNKNOWN: u8 = 0;
const DARK: u8 = 1;
const LIGHT: u8 = 2;

static SCHEME: AtomicU8 = AtomicU8::new(UNKNOWN);

/// Whether the system's scheme is the dark one, where it was said here; none where it is not known.
pub(in crate::windowing) fn dark() -> Option<bool> {
    match SCHEME.load(Ordering::Relaxed) {
        DARK => Some(true),
        LIGHT => Some(false),
        _ => None,
    }
}

/// Keeps what the system says of its scheme, and whether that changed it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn set(dark: bool) -> bool {
    let scheme = if dark { DARK } else { LIGHT };

    SCHEME.swap(scheme, Ordering::Relaxed) != scheme
}

/// Follows the scheme of the system where the window system does not, telling `changed` when it changes. The first
/// answer is waited for a little, so that the first frames are drawn in it.
pub(in crate::windowing) fn follow(changed: impl Fn(bool) + Send + 'static) {
    #[cfg(target_os = "linux")]
    linux::follow(changed);

    #[cfg(not(target_os = "linux"))]
    drop(changed);
}
