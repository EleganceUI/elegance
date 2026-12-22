//! Whether the X server has a compositing manager, which popups as windows of their own need, and what is asked of it.
//!
//! A popup is a window with an alpha channel, so that its margin shows what is behind it. Where nothing
//! composites the windows of the screen that does not work: a window with a 32 bit visual has its
//! content ignored or its margin black. A compositing manager says it is there by owning the
//! selection `_NET_WM_CM_S<n>` of the screen (the convention of the Extended Window Manager Hints).
//!
//! `ELG_POPUP_WINDOWS` overrides what is asked of the server: `1` for popups as windows (the
//! tests of real windows run on a virtual display that has no compositor), `0` for panels in the
//! window.

#[cfg(target_os = "linux")]
use x11rb::protocol::xproto::ConnectionExt;
#[cfg(target_os = "linux")]
use x11rb::rust_connection::RustConnection;

/// The name of the selection that a compositing manager owns for `screen`.
#[cfg(target_os = "linux")]
pub(in crate::windowing) fn selection_name(screen: usize) -> String {
    format!("_NET_WM_CM_S{screen}")
}

/// What the override in the environment says, if it says anything.
pub(in crate::windowing) fn forced(value: Option<&str>) -> Option<bool> {
    match value?.trim() {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
thread_local! {
    /// A connection to the X server of the display, and the number of its screen, made when it is first asked: on the
    /// thread of the windows, which is the one that asks.
    static CONNECTION: std::cell::OnceCell<Option<(RustConnection, usize)>> = const { std::cell::OnceCell::new() };
}

/// Calls `ask` with the connection to the X server of the display. None where there is none.
#[cfg(target_os = "linux")]
fn with_connection<R>(ask: impl FnOnce(&RustConnection, usize) -> Option<R>) -> Option<R> {
    CONNECTION.with(|connection| {
        let (connection, screen) = connection
            .get_or_init(|| RustConnection::connect(None).ok())
            .as_ref()?;

        ask(connection, *screen)
    })
}

/// Whether a compositing manager runs on the X server of the display. None where it cannot be asked.
#[cfg(target_os = "linux")]
pub(in crate::windowing) fn manager_runs() -> Option<bool> {
    with_connection(|connection, screen| {
        let name = selection_name(screen);
        let atom = connection
            .intern_atom(false, name.as_bytes())
            .ok()?
            .reply()
            .ok()?
            .atom;
        let owner = connection
            .get_selection_owner(atom)
            .ok()?
            .reply()
            .ok()?
            .owner;

        Some(owner != x11rb::NONE)
    })
}

/// Has the compositing manager draw the X window `window` fully see-through (`clear`), or as it is
/// (`_NET_WM_WINDOW_OPACITY`, which compositing managers follow). The request has reached the server when this returns,
/// so a request that another connection makes after it (winit's mapping of the window) comes after it. False where the
/// server cannot be asked.
#[cfg(target_os = "linux")]
pub(in crate::windowing) fn set_clear(window: u32, clear: bool) -> bool {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, PropMode};
    use x11rb::wrapper::ConnectionExt as _;

    with_connection(|connection, _| {
        let atom = connection
            .intern_atom(false, b"_NET_WM_WINDOW_OPACITY")
            .ok()?
            .reply()
            .ok()?
            .atom;

        if clear {
            connection
                .change_property32(PropMode::REPLACE, window, atom, AtomEnum::CARDINAL, &[0])
                .ok()?;
        } else {
            connection.delete_property(window, atom).ok()?;
        }

        // A request with a reply: the server has done what came before it.
        connection.get_input_focus().ok()?.reply().ok()?;
        connection.flush().ok()?;

        Some(())
    })
    .is_some()
}

/// Makes `rgb` the background pixel of the X window `window`, with which the server paints what of it nothing else
/// draws, and paints it with it now. The pixel is the colour's in the 24 bits of a true-colour visual (red in the high
/// byte), which an opaque window of winit has.
#[cfg(target_os = "linux")]
pub(in crate::windowing) fn set_background(window: u32, [r, g, b]: [u8; 3]) {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ChangeWindowAttributesAux;

    let pixel = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);

    let _ = with_connection(|connection, _| {
        connection
            .change_window_attributes(
                window,
                &ChangeWindowAttributesAux::new().background_pixel(pixel),
            )
            .ok()?;
        connection.clear_area(false, window, 0, 0, 0, 0).ok()?;
        connection.flush().ok()
    });
}

/// Whether popups may be windows of their own on X11: a compositing manager runs, or the server cannot be asked,
/// which is how it was before this was asked.
pub(in crate::windowing) fn allows_popup_windows() -> bool {
    if let Some(forced) = forced(std::env::var("ELG_POPUP_WINDOWS").ok().as_deref()) {
        return forced;
    }

    #[cfg(target_os = "linux")]
    return manager_runs().unwrap_or(true);

    #[cfg(not(target_os = "linux"))]
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn the_selection_of_a_compositing_manager_is_named_by_the_screen() {
        assert_eq!(selection_name(0), "_NET_WM_CM_S0");
        assert_eq!(selection_name(2), "_NET_WM_CM_S2");
    }

    #[test]
    fn the_override_in_the_environment_is_one_of_two_answers_or_none() {
        assert_eq!(forced(Some("1")), Some(true));
        assert_eq!(forced(Some("0")), Some(false));
        assert_eq!(forced(Some("yes please")), None);
        assert_eq!(forced(None), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_server_of_the_display_can_be_asked_whether_a_manager_runs() {
        // Where there is a display; what it answers depends on the desktop, that it answers does not.
        if std::env::var_os("DISPLAY").is_none() {
            return;
        }

        assert!(manager_runs().is_some());
    }
}
