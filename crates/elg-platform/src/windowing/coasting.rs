//! The coasting that macOS adds to a scroll after the fingers left the touch pad. winit gives it the phases of a
//! gesture of its own, so that it looks like fingers that came down again.

#[cfg(target_os = "macos")]
pub(super) use macos::mark;

use crate::InputEvent;

/// Says of what a scroll was told as, as it comes, whether it is coasting.
#[cfg(not(target_os = "macos"))]
pub(super) fn mark(_told: &mut [InputEvent]) {}

#[cfg(target_os = "macos")]
mod macos {
    use super::InputEvent;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventPhase, NSEventType};

    /// Says of what a scroll was told as, as it comes, whether it is coasting.
    pub(in crate::windowing) fn mark(told: &mut [InputEvent]) {
        // winit tells of an event while AppKit hands it out.
        let coasting = MainThreadMarker::new()
            .and_then(|mtm| NSApplication::sharedApplication(mtm).currentEvent())
            .is_some_and(|event| coasts(&event));

        for event in told {
            if let InputEvent::Scroll { momentum, .. } = event {
                *momentum = coasting;
            }
        }
    }

    fn coasts(event: &NSEvent) -> bool {
        event.r#type() == NSEventType::ScrollWheel && event.momentumPhase() != NSEventPhase::None
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use objc2::rc::Retained;
        use objc2::{ClassType, msg_send};
        use objc2_core_graphics::{CGEvent, CGEventField, CGScrollEventUnit};

        /// A scroll of a touch pad in these phases, as the system makes them.
        fn scroll(phase: i64, momentum: i64) -> Retained<NSEvent> {
            let event =
                CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, 0, 5, 0)
                    .expect("an event");

            for (field, value) in [
                (CGEventField::ScrollWheelEventScrollPhase, phase),
                (CGEventField::ScrollWheelEventMomentumPhase, momentum),
            ] {
                CGEvent::set_integer_value_field(Some(&event), field, value);
            }

            // SAFETY: the method takes a `CGEventRef` and returns an autoreleased event, or nil.
            let event: Option<Retained<NSEvent>> =
                unsafe { msg_send![NSEvent::class(), eventWithCGEvent: &*event] };

            event.expect("an event of AppKit")
        }

        #[test]
        fn a_scroll_coasts_only_once_the_fingers_are_lifted() {
            const BEGAN: i64 = 1;
            const CHANGED: i64 = 2;
            const ENDED: i64 = 4;
            const COASTING_ENDED: i64 = 3;

            assert!(!coasts(&scroll(BEGAN, 0)));
            assert!(!coasts(&scroll(CHANGED, 0)));
            assert!(!coasts(&scroll(ENDED, 0)));
            assert!(coasts(&scroll(0, BEGAN)));
            assert!(coasts(&scroll(0, CHANGED)));
            assert!(coasts(&scroll(0, COASTING_ENDED)));
        }
    }
}
