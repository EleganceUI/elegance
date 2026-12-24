//! How the content of a window moves it: where the app says so (`Window::set_drag_areas` on macOS,
//! `Window::request_drag_move` elsewhere), and nowhere else.
//!
//! On macOS, `performWindowDragWithEvent:` asks the window server for a client-initiated drag after
//! the press has already reached the app, which macOS 27's SkyLight can refuse ("Window move
//! completed without beginning"). Instead, we use AppKit's native server-side drag regions:
//!
//! - The window enables `setMovableByWindowBackground(true)` so any uncovered point of the content
//!   view is eligible for server-side window dragging (with full native tiling, snapping, Spaces,
//!   and Mission Control), both under the transparent title bar and below it.
//! - Invisible `ElgNonDragView` subviews cover the complement of the app's drag areas. Each view
//!   answers `NO` to `mouseDownCanMoveWindow` (blocking background drags below the title bar),
//!   `YES` to `acceptsFirstResponder` with a `mouseDown:` override (so AppKit's title-bar region
//!   calculation treats it as interactive content under a transparent title bar), and `nil` to
//!   `hitTest:` (so every mouse, hover, scroll, cursor, and accessibility event still goes straight
//!   to winit's view).

#[cfg(any(target_os = "macos", test))]
use elg_geometry::Rect;

pub use imp::DragAreas;

/// Subtracts `cut` from `rect`, pushing up to four disjoint remaining rectangles into `out`.
#[cfg(any(target_os = "macos", test))]
fn subtract_rect(rect: Rect, cut: Rect, out: &mut Vec<Rect>) {
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = x0 + rect.width;
    let y1 = y0 + rect.height;

    let cx0 = cut.x.max(x0).min(x1);
    let cy0 = cut.y.max(y0).min(y1);
    let cx1 = (cut.x + cut.width).max(x0).min(x1);
    let cy1 = (cut.y + cut.height).max(y0).min(y1);

    if cx0 >= cx1 || cy0 >= cy1 {
        out.push(rect);

        return;
    }

    if cy0 > y0 {
        out.push(Rect::new(x0, y0, x1 - x0, cy0 - y0));
    }

    if cy1 < y1 {
        out.push(Rect::new(x0, cy1, x1 - x0, y1 - cy1));
    }

    if cx0 > x0 {
        out.push(Rect::new(x0, cy0, cx0 - x0, cy1 - cy0));
    }

    if cx1 < x1 {
        out.push(Rect::new(cx1, cy0, x1 - cx1, cy1 - cy0));
    }
}

/// The complement of `drag` within `bounds`: disjoint rectangles covering every point of `bounds`
/// that is not inside any rectangle of `drag`.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn complement(bounds: Rect, drag: &[Rect]) -> Vec<Rect> {
    if bounds.width <= 0.0 || bounds.height <= 0.0 {
        return Vec::new();
    }

    let mut remaining = vec![bounds];
    let mut next = Vec::new();

    for &area in drag {
        if area.width <= 0.0 || area.height <= 0.0 {
            continue;
        }

        next.clear();

        for rect in remaining.drain(..) {
            subtract_rect(rect, area, &mut next);
        }

        std::mem::swap(&mut remaining, &mut next);

        if remaining.is_empty() {
            break;
        }
    }

    remaining
}

#[cfg(target_os = "macos")]
mod imp {
    use super::complement;
    use elg_geometry::Rect;
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{NSAutoresizingMaskOptions, NSEvent, NSView};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    define_class!(
        /// Invisible subview that excludes its frame from AppKit's server-side window drag region
        /// (both under a transparent title bar and in the window background) while passing every
        /// hit test through to winit's content view.
        #[unsafe(super(NSView))]
        #[thread_kind = MainThreadOnly]
        #[name = "ElgNonDragView"]
        struct NonDragView;

        impl NonDragView {
            #[unsafe(method(mouseDownCanMoveWindow))]
            fn mouse_down_can_move_window(&self) -> bool {
                false
            }

            #[unsafe(method(acceptsFirstResponder))]
            fn accepts_first_responder(&self) -> bool {
                true
            }

            #[unsafe(method(mouseDown:))]
            fn mouse_down(&self, _event: &NSEvent) {}

            #[unsafe(method(hitTest:))]
            fn hit_test(&self, _point: NSPoint) -> *mut NSView {
                std::ptr::null_mut()
            }

            #[unsafe(method(isAccessibilityElement))]
            fn is_accessibility_element(&self) -> bool {
                false
            }
        }
    );

    impl NonDragView {
        fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
            let allocated = Self::alloc(mtm);

            // SAFETY: `initWithFrame:` is the designated initializer of `NSView`.
            unsafe { msg_send![allocated, initWithFrame: frame] }
        }
    }

    /// Server-side window drag region manager for one macOS window.
    pub struct DragAreas {
        mtm: MainThreadMarker,
        view: Retained<NSView>,
        views: Vec<Retained<NonDragView>>,
        /// Last applied `(width, height, drag_areas)` to avoid redundant AppKit view updates.
        last: Option<(f32, f32, Vec<Rect>)>,
    }

    impl DragAreas {
        /// Enables background dragging on `window` and initially blocks the entire content area so
        /// nothing drags the window until the app reports its drag areas.
        pub fn new(window: &Window) -> Option<Self> {
            let mtm = MainThreadMarker::new()?;
            let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            // SAFETY: winit's handle names a view of this window that it keeps alive, and this is
            // the main thread.
            let view: Retained<NSView> =
                unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }?;
            let ns_window = view.window()?;

            ns_window.setMovableByWindowBackground(true);

            let mut drag_areas = Self {
                mtm,
                view,
                views: Vec::new(),
                last: None,
            };

            drag_areas.set_areas(&[]);

            Some(drag_areas)
        }

        /// Updates the non-draggable exclusion subviews so that only `areas` (in points from the
        /// top left of the content view) remain in AppKit's server-side drag region.
        pub fn set_areas(&mut self, areas: &[Rect]) {
            let bounds = self.view.bounds();
            let width = bounds.size.width as f32;
            let height = bounds.size.height as f32;

            if width <= 0.0 || height <= 0.0 {
                return;
            }

            if let Some((last_w, last_h, last_areas)) = &self.last
                && *last_w == width
                && *last_h == height
                && last_areas.as_slice() == areas
            {
                return;
            }

            let exclusions = complement(Rect::new(0.0, 0.0, width, height), areas);
            let full_block = areas.is_empty() && exclusions.len() == 1;
            let mask = if full_block {
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable
            } else {
                NSAutoresizingMaskOptions::empty()
            };

            while self.views.len() > exclusions.len() {
                if let Some(extra) = self.views.pop() {
                    extra.removeFromSuperview();
                }
            }

            let flipped = self.view.isFlipped();

            for (index, rect) in exclusions.iter().enumerate() {
                let y = if flipped {
                    f64::from(rect.y)
                } else {
                    bounds.size.height - f64::from(rect.y + rect.height)
                };
                let frame = NSRect::new(
                    NSPoint::new(f64::from(rect.x), y),
                    NSSize::new(f64::from(rect.width), f64::from(rect.height)),
                );

                if let Some(existing) = self.views.get(index) {
                    existing.setAutoresizingMask(mask);
                    existing.setFrame(frame);
                } else {
                    let added = NonDragView::new(self.mtm, frame);

                    added.setAutoresizingMask(mask);
                    self.view.addSubview(&added);
                    self.views.push(added);
                }
            }

            self.last = Some((width, height, areas.to_vec()));
        }
    }

    impl Drop for DragAreas {
        fn drop(&mut self) {
            for view in self.views.drain(..) {
                view.removeFromSuperview();
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use elg_geometry::Rect;
    use winit::window::Window;

    pub struct DragAreas;

    impl DragAreas {
        pub fn new(_: &Window) -> Option<Self> {
            None
        }

        pub fn set_areas(&mut self, _: &[Rect]) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_drag_areas_exclude_the_whole_window() {
        let bounds = Rect::new(0.0, 0.0, 640.0, 480.0);

        assert_eq!(complement(bounds, &[]), vec![bounds]);
    }

    #[test]
    fn a_full_window_drag_area_leaves_no_exclusions() {
        let bounds = Rect::new(0.0, 0.0, 640.0, 480.0);

        assert!(complement(bounds, &[bounds]).is_empty());
    }

    #[test]
    fn a_title_bar_drag_area_with_a_button_cut_out_excludes_body_and_button() {
        let bounds = Rect::new(0.0, 0.0, 400.0, 300.0);
        // Title bar (0, 0, 400, 40) minus button (200, 8, 80, 24).
        let drag = [
            Rect::new(0.0, 0.0, 400.0, 8.0),
            Rect::new(0.0, 32.0, 400.0, 8.0),
            Rect::new(0.0, 8.0, 200.0, 24.0),
            Rect::new(280.0, 8.0, 120.0, 24.0),
        ];
        let excluded = complement(bounds, &drag);

        // Button center is excluded; title bar open space is not; body below title bar is excluded.
        let contains = |x: f32, y: f32| {
            excluded
                .iter()
                .any(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
        };

        assert!(contains(240.0, 20.0), "button is excluded");
        assert!(!contains(100.0, 20.0), "open title bar is draggable");
        assert!(!contains(350.0, 20.0), "right of button is draggable");
        assert!(contains(100.0, 100.0), "body below title bar is excluded");
    }
}
