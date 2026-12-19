//! Whether the X server has a compositing manager, which popups as windows of their own need.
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
pub(super) fn selection_name(screen: usize) -> String {
    format!("_NET_WM_CM_S{screen}")
}

/// What the override in the environment says, if it says anything.
pub(super) fn forced(value: Option<&str>) -> Option<bool> {
    match value?.trim() {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}

/// A connection to the X server of the display, made when it is first asked.
#[derive(Default)]
pub(super) struct Compositor {
    #[cfg(target_os = "linux")]
    connection: std::cell::OnceCell<Option<(RustConnection, usize)>>,
}

impl Compositor {
    /// Whether popups may be windows of their own: a compositing manager runs, or the server cannot
    /// be asked, which is how it was before this was asked.
    pub(super) fn allows_popup_windows(&self) -> bool {
        if let Some(forced) = forced(std::env::var("ELG_POPUP_WINDOWS").ok().as_deref()) {
            return forced;
        }

        self.manager_runs().unwrap_or(true)
    }

    #[cfg(target_os = "linux")]
    fn manager_runs(&self) -> Option<bool> {
        let (connection, screen) = self
            .connection
            .get_or_init(|| RustConnection::connect(None).ok())
            .as_ref()?;
        let name = selection_name(*screen);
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
    }

    #[cfg(not(target_os = "linux"))]
    fn manager_runs(&self) -> Option<bool> {
        None
    }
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

        assert!(Compositor::default().manager_runs().is_some());
    }
}
