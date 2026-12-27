//! The units that the position of a window is told in, for a window to be made there again.
//!
//! X11 and Windows have one desktop in pixels, and what winit says is a place on it. macOS has one in points, and
//! winit makes pixels of it by the scale of the display that the window is on, but points of them by the scale of the
//! display in front when a window is made. Where the two differ that is another place, so points are told there.

use winit::dpi::{LogicalPosition, PhysicalPosition, Position};
use winit::window::Window;

const IN_POINTS: bool = cfg!(target_os = "macos");

/// What is told of a window that winit says is at `at`, on a display of `scale`.
pub(super) fn told(at: PhysicalPosition<i32>, scale: f64) -> (i32, i32) {
    told_in(IN_POINTS, at, scale)
}

/// Where winit is to make a window, for it to be where `told` said that one was.
pub(super) fn given_back(place: (i32, i32)) -> Position {
    given_back_in(IN_POINTS, place)
}

fn told_in(points: bool, at: PhysicalPosition<i32>, scale: f64) -> (i32, i32) {
    if points {
        let at: LogicalPosition<i32> = at.to_logical(scale);

        (at.x, at.y)
    } else {
        (at.x, at.y)
    }
}

fn given_back_in(points: bool, (x, y): (i32, i32)) -> Position {
    if points {
        LogicalPosition::new(x, y).into()
    } else {
        PhysicalPosition::new(x, y).into()
    }
}

/// Puts a window that was just made there where `told` said that one was. On macOS winit makes it with the content
/// there and the title bar above, and moves the frame there when it is asked again.
pub(super) fn settle(window: &Window, place: (i32, i32)) {
    if IN_POINTS {
        window.set_outer_position(given_back(place));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_made_where_one_was_whichever_displays_there_are() {
        // As winit says it of a window on a display of `on`, and reads it with one of `front` in front: on macOS as a
        // place in points, and elsewhere as one in pixels.
        let again = |points: bool, at: PhysicalPosition<i32>, on: f64, front: f64| {
            let made = given_back_in(points, told_in(points, at, on));

            if points {
                made.to_logical::<i32>(front).to_physical(on)
            } else {
                made.to_physical::<i32>(front)
            }
        };

        for points in [true, false] {
            for (on, front) in [(1.0, 1.0), (2.0, 2.0), (1.0, 2.0), (2.0, 1.0)] {
                let at = PhysicalPosition::new(1500, -200);

                assert_eq!(
                    again(points, at, on, front),
                    at,
                    "in points: {points}, on {on}, with {front} in front"
                );
            }
        }
    }
}
