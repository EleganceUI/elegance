//! The colour that the window system shows in a window where the app has no frame: before the first frame is in what it
//! shows, while it animates the window opening and closing (closing, after the render thread has let go of the surface),
//! and where a frame does not cover the window as it is resized. Without it each system showed its own: white on
//! Windows, where nothing painted what is behind the frame, and the window's colour of the system on macOS.
//!
//! Each system has its way, in a file of its own: the brush that the window's class paints its background with on
//! Windows, the window's `backgroundColor` on macOS, and the window's background pixel on X11. Wayland shows nothing
//! of a window that has no frame.

use elg_paint::Color;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub(in crate::windowing) use windows::see_through;
#[cfg(target_os = "linux")]
mod x11;

/// The colour as bytes of sRGB, or none for one that is not opaque: a window that shows what is behind it has no
/// colour of its own.
fn srgb_bytes(color: Color) -> Option<[u8; 3]> {
    // NaN is not opaque either.
    if color.a.is_nan() || color.a < 1.0 {
        return None;
    }

    let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;

    Some([byte(color.r), byte(color.g), byte(color.b)])
}

/// Makes `color` what the window system shows in `window` where the app has no frame.
pub(in crate::windowing) fn set(window: &winit::window::Window, color: Color) {
    let Some(rgb) = srgb_bytes(color) else {
        return;
    };
    let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) else {
        return;
    };
    let handle = handle.as_raw();

    #[cfg(target_os = "macos")]
    macos::set(handle, rgb);

    #[cfg(windows)]
    windows::set(handle, rgb);

    #[cfg(target_os = "linux")]
    x11::set(handle, rgb);

    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    let _ = (handle, rgb);
}

/// The window was shown: where the system keeps no colour of its own for the window, what it shows is painted with it
/// now, before it is composed (Windows).
pub(in crate::windowing) fn shown(window: &winit::window::Window) {
    #[cfg(windows)]
    if let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) {
        windows::paint(handle.as_raw());
    }

    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opaque_colour_is_given_as_bytes_and_one_that_is_not_is_not_given() {
        assert_eq!(
            srgb_bytes(Color::new(1.0, 0.5, 0.0, 1.0)),
            Some([255, 128, 0])
        );
        assert_eq!(srgb_bytes(Color::new(1.0, 1.0, 1.0, 0.5)), None);
        assert_eq!(
            srgb_bytes(Color::new(f32::NAN, 2.0, -1.0, 1.0)),
            Some([0, 255, 0])
        );
        assert_eq!(srgb_bytes(Color::new(0.0, 0.0, 0.0, f32::NAN)), None);
    }
}
