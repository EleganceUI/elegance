//! What a press does in a window that the app gives its own frame: it resizes at the edges, moves
//! the window from the views that are drag areas, and a second press there maximizes it.

use elg_core::Os;
use elg_geometry::Point;
use elg_platform::{ResizeEdge, TitleBar, resize_edge_at};

/// What the frame of a window is, as it was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CustomFrame {
    /// Drag areas move the window: it has no title bar of the system's to do that.
    drags: bool,
    /// The edges resize it: it has no frame of the system's to do that.
    edges: bool,
    resizable: bool,
}

/// What a press that starts in the window is, instead of being the content's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PressAction {
    Resize(ResizeEdge),
    Move,
    ToggleMaximized,
}

/// What the window is now, for [`CustomFrame::press`] and [`CustomFrame::edge_at`].
pub(crate) struct FrameNow {
    /// The size of the part that has content, in points.
    pub size: (f32, f32),
    pub maximized: bool,
    pub fullscreen: bool,
}

impl CustomFrame {
    pub fn new(title_bar: TitleBar, resizable: bool, os: Os) -> Self {
        let hidden = title_bar == TitleBar::Hidden;
        // Where the system keeps its frame under integrated content (macOS), what is drawn there is
        // still moved by the app's drag areas, and the edges are the system's.
        let integrated_on_macos = title_bar == TitleBar::Integrated && os == Os::MacOs;

        Self {
            drags: hidden || integrated_on_macos,
            edges: hidden,
            resizable,
        }
    }

    /// The edge of the window at `point` that a press would resize by.
    pub fn edge_at(&self, point: (f32, f32), now: &FrameNow) -> Option<ResizeEdge> {
        if !self.edges || !self.resizable || now.maximized || now.fullscreen {
            return None;
        }

        resize_edge_at(point, now.size)
    }

    /// What a press of the left button at `point` does, if it is not the content's: `drags` says
    /// whether the view there is a drag area, and `clicks` is 2 for the second of a double press.
    pub fn press(
        &self,
        point: (f32, f32),
        clicks: u32,
        now: &FrameNow,
        drags: impl Fn(Point) -> bool,
    ) -> Option<PressAction> {
        if let Some(edge) = self.edge_at(point, now) {
            return Some(PressAction::Resize(edge));
        }

        if !self.drags || !drags(Point::new(point.0, point.1)) {
            return None;
        }

        if clicks == 2 && self.resizable && !now.fullscreen {
            return Some(PressAction::ToggleMaximized);
        }

        Some(PressAction::Move)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: FrameNow = FrameNow {
        size: (200.0, 100.0),
        maximized: false,
        fullscreen: false,
    };

    fn hidden() -> CustomFrame {
        CustomFrame::new(TitleBar::Hidden, true, Os::Other)
    }

    fn drag_in_the_top(point: Point) -> bool {
        point.y < 30.0
    }

    #[test]
    fn a_press_at_an_edge_resizes_and_one_on_a_drag_area_moves_and_the_rest_is_the_contents() {
        let frame = hidden();

        assert_eq!(
            frame.press((100.0, 2.0), 1, &NOW, drag_in_the_top),
            Some(PressAction::Resize(ResizeEdge::Top))
        );
        assert_eq!(
            frame.press((100.0, 10.0), 1, &NOW, drag_in_the_top),
            Some(PressAction::Move)
        );
        assert_eq!(frame.press((100.0, 60.0), 1, &NOW, drag_in_the_top), None);
    }

    #[test]
    fn a_second_press_on_a_drag_area_maximizes_unless_the_window_cannot_be_resized() {
        let fixed = CustomFrame::new(TitleBar::Hidden, false, Os::Other);

        assert_eq!(
            hidden().press((100.0, 10.0), 2, &NOW, drag_in_the_top),
            Some(PressAction::ToggleMaximized)
        );
        assert_eq!(
            fixed.press((100.0, 10.0), 2, &NOW, drag_in_the_top),
            Some(PressAction::Move)
        );
        assert_eq!(fixed.edge_at((1.0, 50.0), &NOW), None);
    }

    #[test]
    fn a_maximized_or_fullscreen_window_has_no_edges() {
        let maximized = FrameNow {
            maximized: true,
            ..NOW
        };
        let fullscreen = FrameNow {
            fullscreen: true,
            ..NOW
        };

        assert_eq!(hidden().edge_at((1.0, 50.0), &maximized), None);
        assert_eq!(hidden().edge_at((1.0, 50.0), &fullscreen), None);
        assert_eq!(
            hidden().press((1.0, 10.0), 1, &maximized, drag_in_the_top),
            Some(PressAction::Move)
        );
    }

    #[test]
    fn the_system_frame_does_nothing_and_integrated_content_on_macos_only_moves() {
        let system = CustomFrame::new(TitleBar::System, true, Os::MacOs);
        let integrated = CustomFrame::new(TitleBar::Integrated, true, Os::MacOs);
        let elsewhere = CustomFrame::new(TitleBar::Integrated, true, Os::Other);

        assert_eq!(system.press((100.0, 10.0), 1, &NOW, drag_in_the_top), None);
        assert_eq!(
            integrated.press((100.0, 10.0), 1, &NOW, drag_in_the_top),
            Some(PressAction::Move)
        );
        assert_eq!(integrated.edge_at((100.0, 2.0), &NOW), None);
        assert_eq!(
            elsewhere.press((100.0, 10.0), 1, &NOW, drag_in_the_top),
            None
        );
    }
}
