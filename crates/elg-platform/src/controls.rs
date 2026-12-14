//! Where the controls of a window that the window system draws over its content are, and where they
//! are asked to be. The numbers here are plain: reading and moving the controls themselves is what the
//! window system's own calls do (`windowing`).
//!
//! Positions are in points from the top left corner of the content. The window system's own
//! coordinates may start at the bottom left, as AppKit's do: the functions below turn between them.

use elg_geometry::Rect;

/// What a double press on the title bar of a window does, as the person set it where the system lets
/// them: macOS has the setting "Double-click a window's title bar to".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DoubleClick {
    /// Maximizes the window, or puts it back: what it does where there is no setting.
    #[default]
    Maximize,
    Minimize,
    Nothing,
}

/// The action for the value of the setting (`AppleActionOnDoubleClick` on macOS): "None" and
/// "Minimize" are those, and anything else, or no value, maximizes, as the C++ does.
pub fn double_click_for(setting: Option<&str>) -> DoubleClick {
    match setting {
        Some("None") => DoubleClick::Nothing,
        Some("Minimize") => DoubleClick::Minimize,
        _ => DoubleClick::Maximize,
    }
}

/// A finite number, and 0 for what is not one.
fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// Where the left edges of `count` buttons go when the first is at `x` and AppKit puts them `spacing`
/// apart, from the left edge of one to the left edge of the next.
pub fn button_origins_x(x: f32, spacing: f32, count: usize) -> Vec<f32> {
    let (x, spacing) = (finite(x), finite(spacing));

    (0..count).map(|index| x + index as f32 * spacing).collect()
}

/// The height of the bar that holds the buttons when they are `y` from its top and from its bottom,
/// and `button_height` tall.
pub fn bar_height(button_height: f32, y: f32) -> f32 {
    finite(button_height).max(0.0) + 2.0 * finite(y).max(0.0)
}

/// The rectangle of the buttons in coordinates of the content, as the smallest one that holds
/// `buttons`, each `(x, y, width, height)` in the coordinates of the window, where y is the distance
/// from the bottom. `content_height` is the height of the content, which covers the window. Empty for
/// no buttons.
pub fn controls_frame(buttons: &[(f32, f32, f32, f32)], content_height: f32) -> Rect {
    // The sides of the smallest rectangle that holds the buttons: left, bottom, right and top.
    let mut sides: Option<(f32, f32, f32, f32)> = None;

    for &(x, y, width, height) in buttons {
        let (x, y) = (finite(x), finite(y));
        let (right, top) = (x + finite(width).max(0.0), y + finite(height).max(0.0));

        sides = Some(match sides {
            None => (x, y, right, top),
            Some((left, bottom, max_right, max_top)) => (
                left.min(x),
                bottom.min(y),
                max_right.max(right),
                max_top.max(top),
            ),
        });
    }

    let Some((left, bottom, right, top)) = sides else {
        return Rect::default();
    };

    // The content is as tall as the window, and the top of the buttons is where y is largest.
    Rect::new(
        left,
        finite(content_height) - top,
        right - left,
        top - bottom,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_double_press_follows_the_setting_and_maximizes_when_there_is_none_or_it_is_not_known() {
        assert_eq!(double_click_for(Some("None")), DoubleClick::Nothing);
        assert_eq!(double_click_for(Some("Minimize")), DoubleClick::Minimize);
        assert_eq!(double_click_for(Some("Maximize")), DoubleClick::Maximize);
        assert_eq!(double_click_for(Some("Fill")), DoubleClick::Maximize);
        assert_eq!(double_click_for(None), DoubleClick::Maximize);
    }

    #[test]
    fn the_buttons_are_a_spacing_apart_from_the_first() {
        assert_eq!(button_origins_x(20.0, 20.0, 3), [20.0, 40.0, 60.0]);
        assert!(button_origins_x(20.0, 20.0, 0).is_empty());
        assert_eq!(button_origins_x(f32::NAN, f32::INFINITY, 2), [0.0, 0.0]);
    }

    #[test]
    fn the_bar_is_as_tall_as_the_buttons_with_the_distance_above_and_below_them() {
        assert_eq!(bar_height(14.0, 10.0), 34.0);
        assert_eq!(bar_height(14.0, -3.0), 14.0, "a negative distance is none");
        assert_eq!(bar_height(f32::NAN, f32::NAN), 0.0);
    }

    #[test]
    fn the_controls_are_where_the_buttons_are_from_the_top_of_the_content() {
        // Three buttons of 14 in a window whose content is 400 high: the bottom of them is 376 above
        // the bottom of the window, so the top is at 400 - 390.
        let buttons = [
            (20.0, 376.0, 14.0, 14.0),
            (40.0, 376.0, 14.0, 14.0),
            (60.0, 376.0, 14.0, 14.0),
        ];

        assert_eq!(
            controls_frame(&buttons, 400.0),
            Rect::new(20.0, 10.0, 54.0, 14.0)
        );
    }

    #[test]
    fn no_buttons_have_an_empty_frame_and_a_number_that_is_not_one_is_nothing() {
        assert_eq!(controls_frame(&[], 400.0), Rect::default());
        assert_eq!(
            controls_frame(&[(f32::NAN, 10.0, 14.0, 14.0)], 100.0),
            Rect::new(0.0, 76.0, 14.0, 14.0)
        );
    }
}
