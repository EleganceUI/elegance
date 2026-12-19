//! (Elegance) Popups: windows that are `xdg_popup`s of another window.
//!
//! A popup is made with [`WindowAttributesExtWayland::with_popup`] and is an entry of the same map
//! of windows as a toplevel is, so the pointer, the cursor, the scale and the frame callbacks reach it
//! as they reach any window. What differs is the role of its surface (`Shell`): the compositor
//! places it, relative to its parent, from a positioner, and answers a move with a configure.
//!
//! A popup cannot be hidden: `set_visible` does nothing, as for every window on Wayland. A surface that
//! was taken off the screen would need a new initial commit and configure before it was drawn in again,
//! and a program may still draw in a window that it has hidden. A popup goes when its window is dropped.
//!
//! [`WindowAttributesExtWayland::with_popup`]: crate::platform::wayland::WindowAttributesExtWayland::with_popup

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use sctk::reexports::client::protocol::wl_surface::WlSurface;
use sctk::reexports::client::Proxy;
use sctk::reexports::protocols::xdg::shell::client::xdg_positioner::{
    Anchor, ConstraintAdjustment, Gravity,
};
use sctk::reexports::protocols::xdg::shell::client::xdg_surface::XdgSurface as XdgSurfaceObject;
use sctk::shell::xdg::popup::Popup;
use sctk::shell::xdg::window::Window as Toplevel;
use sctk::shell::xdg::{XdgPositioner, XdgSurface};
use sctk::shell::WaylandSurface;

use crate::dpi::LogicalSize;
use crate::error::OsError as RootOsError;
use crate::platform::wayland::PopupRect;
use crate::platform_impl::wayland::state::WinitState;
use crate::platform_impl::{OsError, PopupAttributes};
use crate::window::{Cursor, WindowAttributes};

use super::state::WindowState;
use super::{ActiveEventLoop, Window, WindowRequests};
use crate::platform_impl::wayland::WaylandError;

/// The role of a window's surface.
pub enum Shell {
    Toplevel(Toplevel),
    Popup(PopupShell),
}

/// The `xdg_popup` of a popup window.
pub struct PopupShell {
    popup: Popup,

    /// What the popup is placed by: changed, and given to `xdg_popup.reposition`, to move it.
    positioner: XdgPositioner,

    /// Whether the compositor has configured the popup. Until then it has no size.
    pub configured: bool,

    // NOTE: last, so that it is dropped after the popup's objects: the parent's `xdg_surface` and
    // the `wl_surface` under it must outlive the popups that were made from them, and xdg-shell
    // makes destroying the parent first an error that ends the connection.
    /// The window this is a popup of.
    pub parent: Arc<Mutex<WindowState>>,
}

impl Shell {
    pub fn wl_surface(&self) -> &WlSurface {
        match self {
            Shell::Toplevel(window) => window.wl_surface(),
            Shell::Popup(popup) => popup.popup.wl_surface(),
        }
    }

    pub fn xdg_surface(&self) -> &XdgSurfaceObject {
        match self {
            Shell::Toplevel(window) => window.xdg_surface(),
            Shell::Popup(popup) => popup.popup.xdg_surface(),
        }
    }

    /// The `xdg_toplevel` of the window, which a popup has none of.
    pub fn toplevel(&self) -> Option<&Toplevel> {
        match self {
            Shell::Toplevel(window) => Some(window),
            Shell::Popup(_) => None,
        }
    }

    pub fn popup(&self) -> Option<&PopupShell> {
        match self {
            Shell::Toplevel(_) => None,
            Shell::Popup(popup) => Some(popup),
        }
    }

    pub fn popup_mut(&mut self) -> Option<&mut PopupShell> {
        match self {
            Shell::Toplevel(_) => None,
            Shell::Popup(popup) => Some(popup),
        }
    }

    pub fn set_buffer_scale(&self, scale: u32) {
        match self {
            Shell::Toplevel(window) => {
                let _ = window.set_buffer_scale(scale);
            }
            Shell::Popup(popup) => {
                if scale > 0 {
                    popup.popup.wl_surface().set_buffer_scale(scale as i32);
                }
            }
        }
    }
}

impl PopupShell {
    /// Moves and sizes the popup, to what `placement` says.
    fn reposition(&self, placement: &Placement) {
        apply(&self.positioner, placement);

        // The token is what `xdg_popup.repositioned` answers with: there is one move in flight
        // that matters, the last (the compositor may skip the others).
        self.popup.reposition(&self.positioner, 0);
    }
}

/// What a positioner says about a popup, in the logical points of the parent's window geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Placement {
    /// The point of the parent that the popup's top left corner is put at: where that is inside the
    /// parent's window geometry, which an anchor has to be, and the nearest point of it where not.
    anchor: (i32, i32),

    /// From the anchor to where the corner is wanted. Zero but for a popup that is outside the parent.
    offset: (i32, i32),

    /// The popup's size, which is that of its window geometry.
    size: (i32, i32),
}

/// Where a popup at `rect`, which is given from the top left of the parent's content, goes in the
/// window geometry of the parent: `origin` is where that geometry starts in the parent's content
/// (not at 0, 0 where the parent has a frame that is drawn around its surface), and `geometry` is
/// its size.
fn placement(rect: PopupRect, origin: (i32, i32), geometry: (u32, u32)) -> Placement {
    let corner = (rect.x.saturating_sub(origin.0), rect.y.saturating_sub(origin.1));

    let last = |side: u32| i32::try_from(side).unwrap_or(i32::MAX).saturating_sub(1).max(0);
    let anchor = (corner.0.clamp(0, last(geometry.0)), corner.1.clamp(0, last(geometry.1)));

    let side = |side: u32| i32::try_from(side).unwrap_or(i32::MAX).max(1);

    Placement {
        anchor,
        offset: (corner.0.saturating_sub(anchor.0), corner.1.saturating_sub(anchor.1)),
        size: (side(rect.width), side(rect.height)),
    }
}

/// Gives a positioner what `placement` says. The compositor puts a popup that would be off the
/// screen on it again (it slides it), and does nothing else with its place: flipping it would be
/// around the anchor, which is the popup's own corner and not what it opened from.
fn apply(positioner: &XdgPositioner, placement: &Placement) {
    positioner.set_size(placement.size.0, placement.size.1);
    positioner.set_anchor_rect(placement.anchor.0, placement.anchor.1, 1, 1);
    positioner.set_anchor(Anchor::TopLeft);
    positioner.set_gravity(Gravity::BottomRight);
    positioner
        .set_constraint_adjustment(ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY);
    positioner.set_offset(placement.offset.0, placement.offset.1);
}

impl Window {
    /// Moves a popup: see [`WindowExtWayland::set_popup_rect`].
    ///
    /// [`WindowExtWayland::set_popup_rect`]: crate::platform::wayland::WindowExtWayland::set_popup_rect
    pub fn set_popup_rect(&self, rect: PopupRect) {
        let state = self.window_state.lock().unwrap();

        let Some(popup) = state.window.popup() else {
            return;
        };

        let (origin, geometry) = {
            let parent = popup.parent.lock().unwrap();
            (parent.geometry_origin(), parent.outer_size())
        };

        popup.reposition(&placement(rect, origin, (geometry.width, geometry.height)));
    }
}

/// Makes a window that is a popup of another, as `attributes.platform_specific.popup` says.
///
/// Like a toplevel it is returned once the compositor has configured it, which is when it has a
/// size; unlike one it fails if the compositor dismisses it first.
pub(super) fn new(
    event_loop_window_target: &ActiveEventLoop,
    attributes: WindowAttributes,
) -> Result<Window, RootOsError> {
    let Some(PopupAttributes { parent, rect }) = attributes.platform_specific.popup else {
        return Err(os_error!(OsError::Misc("a popup was asked for without its parent")));
    };

    let queue_handle = event_loop_window_target.queue_handle.clone();
    let mut state = event_loop_window_target.state.borrow_mut();

    // Moving a popup is `xdg_popup.reposition`, since version 3 of `xdg_wm_base`.
    if state.xdg_shell.xdg_wm_base().version() < 3 {
        return Err(os_error!(OsError::Misc("the compositor's xdg_wm_base is too old for popups")));
    }

    let Some(parent_state) = state.windows.get_mut().get(&parent.0).cloned() else {
        return Err(os_error!(OsError::Misc("the parent of a popup is not a window of this loop")));
    };

    let (origin, geometry, scale_factor, parent_surface) = {
        let parent = parent_state.lock().unwrap();
        let geometry = parent.outer_size();

        (
            parent.geometry_origin(),
            (geometry.width, geometry.height),
            parent.scale_factor(),
            parent.window.xdg_surface().clone(),
        )
    };
    let placed = placement(rect, origin, geometry);

    let positioner = XdgPositioner::new(&state.xdg_shell)
        .map_err(|_| os_error!(OsError::Misc("could not make the positioner of a popup")))?;
    apply(&positioner, &placed);

    let surface = state.compositor_state.create_surface(&queue_handle);
    let popup = Popup::from_surface(
        Some(&parent_surface),
        &positioner,
        &queue_handle,
        surface.clone(),
        &state.xdg_shell,
    )
    .map_err(|_| os_error!(OsError::Misc("could not make the xdg_popup of a popup")))?;

    let size = LogicalSize::new(placed.size.0 as u32, placed.size.1 as u32);
    let shell = Shell::Popup(PopupShell {
        popup: popup.clone(),
        positioner,
        configured: false,
        parent: parent_state,
    });
    let mut window_state = WindowState::new(
        event_loop_window_target.connection.clone(),
        &event_loop_window_target.queue_handle,
        &state,
        size.into(),
        shell,
        attributes.preferred_theme,
    );

    window_state.set_transparent(attributes.transparent);

    // The popup is where its parent is: its own scale comes with the first enter of an output, which
    // is after it is mapped, and what it draws first would be at the wrong scale.
    window_state.set_scale_factor(scale_factor);

    match attributes.cursor {
        Cursor::Icon(icon) => window_state.set_cursor(icon),
        Cursor::Custom(cursor) => window_state.set_custom_cursor(cursor),
    }

    // The initial commit, which the compositor answers with the first configure.
    popup.wl_surface().commit();

    let window_state = Arc::new(Mutex::new(window_state));
    let window_id = super::super::make_wid(&surface);
    state.windows.get_mut().insert(window_id, window_state.clone());

    let window_requests = Arc::new(WindowRequests {
        redraw_requested: AtomicBool::new(true),
        closed: AtomicBool::new(false),
    });
    state.window_requests.get_mut().insert(window_id, window_requests.clone());

    let wait = wait_for_configure(event_loop_window_target, &mut state, &window_state, window_id);

    if let Err(error) = wait {
        forget(&mut state, window_id);

        return Err(error);
    }

    // Wake-up event loop, so it'll send initial redraw requested.
    event_loop_window_target.event_loop_awakener.ping();

    Ok(Window {
        surface,
        toplevel: None,
        display: event_loop_window_target.connection.display(),
        monitors: state.monitors.clone(),
        window_id,
        compositor: state.compositor_state.clone(),
        window_state,
        queue_handle,
        xdg_activation: None,
        attention_requested: Arc::new(AtomicBool::new(false)),
        event_loop_awakener: event_loop_window_target.event_loop_awakener.clone(),
        window_requests,
        window_events_sink: state.window_events_sink.clone(),
    })
}

/// Dispatches until the compositor has configured the popup, and fails if it dismisses it first,
/// which it does for a parent that is not mapped.
fn wait_for_configure(
    event_loop_window_target: &ActiveEventLoop,
    state: &mut WinitState,
    window_state: &Arc<Mutex<WindowState>>,
    window_id: crate::platform_impl::WindowId,
) -> Result<(), RootOsError> {
    let dispatch_error =
        |error| os_error!(OsError::WaylandError(Arc::new(WaylandError::Dispatch(error))));

    let mut wayland_source = event_loop_window_target.wayland_dispatcher.as_source_mut();
    let event_queue = wayland_source.queue();

    event_queue.roundtrip(state).map_err(dispatch_error)?;

    while !window_state.lock().unwrap().is_configured() {
        let dismissed = state
            .window_compositor_updates
            .iter()
            .any(|update| update.window_id == window_id && update.close_window);

        if dismissed {
            return Err(os_error!(OsError::Misc("the compositor dismissed the popup at once")));
        }

        event_queue.blocking_dispatch(state).map_err(dispatch_error)?;
    }

    Ok(())
}

/// Takes a popup that was not made out of what the event loop keeps of windows.
fn forget(state: &mut WinitState, window_id: crate::platform_impl::WindowId) {
    state.windows.get_mut().remove(&window_id);
    state.window_requests.get_mut().remove(&window_id);
    state.window_compositor_updates.retain(|update| update.window_id != window_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> PopupRect {
        PopupRect { x, y, width, height }
    }

    #[test]
    fn a_popup_inside_its_parent_is_anchored_at_its_corner() {
        let placed = placement(rect(40, 30, 200, 100), (0, 0), (800, 600));

        assert_eq!(placed.anchor, (40, 30));
        assert_eq!(placed.offset, (0, 0));
        assert_eq!(placed.size, (200, 100));
    }

    #[test]
    fn a_frame_around_the_parent_moves_the_corner_into_its_window_geometry() {
        // The geometry starts 1 left of and 37 above the content: the content's 0, 0 is 1, 37 in it.
        let placed = placement(rect(0, 0, 10, 10), (-1, -37), (802, 637));

        assert_eq!(placed.anchor, (1, 37));
        assert_eq!(placed.offset, (0, 0));
    }

    #[test]
    fn a_corner_outside_the_parent_is_anchored_at_the_nearest_point_and_offset_the_rest() {
        let above = placement(rect(100, -50, 80, 40), (0, 0), (800, 600));
        let below_right = placement(rect(900, 650, 80, 40), (0, 0), (800, 600));

        assert_eq!((above.anchor, above.offset), ((100, 0), (0, -50)));
        assert_eq!((below_right.anchor, below_right.offset), ((799, 599), (101, 51)));
    }

    #[test]
    fn a_popup_of_no_size_is_one_point() {
        let placed = placement(rect(0, 0, 0, 0), (0, 0), (800, 600));

        assert_eq!(placed.size, (1, 1));
    }

    #[test]
    fn a_parent_of_no_size_and_extreme_numbers_do_not_overflow() {
        let placed =
            placement(rect(i32::MIN, i32::MAX, u32::MAX, u32::MAX), (i32::MAX, i32::MIN), (0, 0));

        assert_eq!(placed.anchor, (0, 0));
        assert_eq!(placed.size, (i32::MAX, i32::MAX));
    }
}
