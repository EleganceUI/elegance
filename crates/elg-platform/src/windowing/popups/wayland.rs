//! Popups as windows of their own on Wayland.
//!
//! winit's Wayland backend (`eleganceui-winit`, see AGENTS.md) can make a window an `xdg_popup` of another:
//! the compositor places it, relative to its parent, from a rectangle in the parent's own points, since a
//! Wayland client has no position on the screen. That is the one thing that differs from X11, where a
//! popup is put at a place of the screen.
//!
//! `ELG_POPUP_WINDOWS` overrides this too: `0` for panels in the window, which is also what a compositor
//! without `xdg_wm_base` 3 gets; `1` is no more than the default, since the compositor has to have them.

use super::x11::forced;
use crate::windowing::Wake;
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::event_loop::{ActiveEventLoop, EventLoop};

// NOTE: `Rect` and `rect_of` are used where winit has Wayland windows (`backend` below); they are built and
// tested everywhere, and on other systems they are not used.

/// Where a popup is, as winit's Wayland backend is told: logical points from the top left of the content
/// of its parent.
#[cfg_attr(
    not(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "redox"
        ))
    )),
    allow(dead_code)
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// What a frame, `(x, y, width, height)` in the logical points of the parent relative to its content, is
/// to the compositor: the corner to the nearest point, and the size rounded up, since a window a fraction
/// narrower than its content cuts it off. A size that is less than a point, or not finite, is one point, and a
/// position that is not finite is the parent's corner.
#[cfg_attr(
    not(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "redox"
        ))
    )),
    allow(dead_code)
)]
pub(super) fn rect_of(frame: (f32, f32, f32, f32)) -> Rect {
    let (x, y, width, height) = frame;
    let at = |at: f32| if at.is_finite() { at.round() as i32 } else { 0 };
    let side = |side: f32| {
        if side.is_finite() {
            (side - 0.01).ceil().max(1.0) as u32
        } else {
            1
        }
    };

    Rect {
        x: at(x),
        y: at(y),
        width: side(width),
        height: side(height),
    }
}

/// Whether the event loop is on a Wayland compositor.
pub(in crate::windowing) fn is_wayland(event_loop: &EventLoop<Wake>) -> bool {
    matches!(
        event_loop.display_handle().map(|h| h.as_raw()),
        Ok(RawDisplayHandle::Wayland(_))
    )
}

/// Whether popups may be windows of their own: the compositor can move them (`xdg_wm_base` 3), and the
/// environment does not say otherwise.
pub(in crate::windowing) fn allowed(event_loop: &EventLoop<Wake>) -> bool {
    let forced_off = forced(std::env::var("ELG_POPUP_WINDOWS").ok().as_deref()) == Some(false);

    !forced_off && supported(event_loop)
}

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "redox"
    ))
))]
mod backend {
    use super::*;
    use winit::platform::wayland::{
        ActiveEventLoopExtWayland, EventLoopExtWayland, PopupRect, WindowAttributesExtWayland,
        WindowExtWayland,
    };
    use winit::window::{Window, WindowAttributes, WindowId};

    pub(super) fn supported(event_loop: &EventLoop<Wake>) -> bool {
        event_loop.supports_popups()
    }

    pub(in crate::windowing) fn is_wayland_active(event_loop: &ActiveEventLoop) -> bool {
        event_loop.is_wayland()
    }

    fn popup_rect(rect: Rect) -> PopupRect {
        PopupRect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }

    /// Makes the window a popup of `parent`, at its parent's corner and of the size that it is asked for:
    /// where it goes is told when its content has been measured.
    pub(in crate::windowing) fn attributes(
        attributes: WindowAttributes,
        parent: WindowId,
        size: (f32, f32),
    ) -> WindowAttributes {
        let rect = rect_of((0.0, 0.0, size.0, size.1));

        attributes.with_popup(parent, popup_rect(rect))
    }

    /// Puts a popup where `frame` says.
    pub(in crate::windowing) fn place(window: &Window, frame: (f32, f32, f32, f32)) {
        window.set_popup_rect(popup_rect(rect_of(frame)));
    }
}

#[cfg(not(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "redox"
    ))
)))]
mod backend {
    use super::*;
    use winit::window::{Window, WindowAttributes, WindowId};

    pub(super) fn supported(_event_loop: &EventLoop<Wake>) -> bool {
        false
    }

    pub(in crate::windowing) fn is_wayland_active(_event_loop: &ActiveEventLoop) -> bool {
        false
    }

    pub(in crate::windowing) fn attributes(
        attributes: WindowAttributes,
        _parent: WindowId,
        _size: (f32, f32),
    ) -> WindowAttributes {
        attributes
    }

    pub(in crate::windowing) fn place(_window: &Window, _frame: (f32, f32, f32, f32)) {}
}

use backend::supported;
pub(in crate::windowing) use backend::{attributes, is_wayland_active, place};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_put_at_the_nearest_point_and_sized_up_to_whole_points() {
        let rect = rect_of((10.4, 20.6, 100.2, 50.0));

        assert_eq!(
            rect,
            Rect {
                x: 10,
                y: 21,
                width: 101,
                height: 50
            }
        );
    }

    #[test]
    fn a_frame_above_or_left_of_its_parent_keeps_its_negative_corner() {
        let rect = rect_of((-14.0, -30.5, 80.0, 40.0));

        assert_eq!((rect.x, rect.y), (-14, -31));
    }

    #[test]
    fn a_size_that_is_nothing_or_not_finite_is_one_point_and_a_position_that_is_not_finite_is_zero()
    {
        let nothing = rect_of((0.0, 0.0, 0.0, -3.0));
        let not_a_number = rect_of((f32::NAN, f32::NAN, f32::NAN, f32::NAN));
        let unbounded = rect_of((
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::INFINITY,
        ));

        assert_eq!((nothing.width, nothing.height), (1, 1));
        assert_eq!((not_a_number.width, not_a_number.height), (1, 1));
        assert_eq!((not_a_number.x, not_a_number.y), (0, 0));
        assert_eq!((unbounded.width, unbounded.height), (1, 1));
        assert_eq!((unbounded.x, unbounded.y), (0, 0));
    }

    #[test]
    fn a_size_that_is_a_whole_number_of_points_is_not_made_larger() {
        // A width of 120 points that comes out of a sum of floats as 120.00001 is 120 points, not 121.
        let rect = rect_of((0.0, 0.0, 120.000_01, 80.0));

        assert_eq!((rect.width, rect.height), (120, 80));
    }
}
