//! Animation curves, transitions, animated values and the frame clock.

mod animated;
mod animation;
mod clock;
mod keyframes;
mod scroll_physics;
mod spring;
mod timeline;
mod transition;

use elg_reactive::{
    Transaction, begin_transaction, current_transaction, end_transaction, open_transaction,
    take_flush_transaction,
};
use std::rc::Rc;

pub use animated::{Animated, ImplicitAnimation, Interpolate};
pub use animation::{Animation, REDUCED_MOTION_DURATION};
pub use clock::{
    LayoutAnimationScope, ReducedMotionScope, frame_time, layout_animation, reduced_motion_active,
    set_frame_time,
};
pub use keyframes::{
    KeyframePlayback, KeyframeProperty, KeyframeSegment, KeyframeTimeline, KeyframeValues,
    PropertyTrack, ValueTimeline,
};
pub use scroll_physics::{
    DEFAULT_DECAY_RATE, ScrollMotion, VelocityTracker, rubber_band, unrubber_band,
};
pub use spring::Spring;
pub use timeline::{
    MIN_TIMELINE_INTERVAL, PhaseClock, PhaseStep, ReducedMotionPolicy, TimelineCadence,
    TimelineClock, TimelineSample, TimelineSchedule, TimelineWake,
};
pub use transition::{Pose, Transition};

/// Runs `changes`, so that the effects its writes schedule run with `animation`. Calls nest: the
/// inner animation applies inside, and the outer one again after it returns.
///
/// What glides with it:
///
/// - where a view is and how large, whatever changed it: its frame, padding, the spacing of the stack around it, a row
///   that came before it. `.animates_layout(false)` turns that off for a view and what is inside it;
/// - what a view is drawn with: colors and gradients, opacity, offset, scale, rotation, blur, shadows, corners, the
///   width of a border, the value of a slider or a progress;
/// - views that come and go, as their `.transition` says, also the rows of a lazy stack;
/// - scrolling from code, with a `ScrollPosition`.
///
/// What changes at once: the content and the font of a text, what a `Canvas` draws, and the page of a tab view. Popovers,
/// menus, tooltips and sheets come and go with a motion of their own.
pub fn with_animation<R>(animation: impl Into<Animation>, changes: impl FnOnce() -> R) -> R {
    let animation = animation.into();
    struct Restore(Option<Transaction>);
    impl Drop for Restore {
        fn drop(&mut self) {
            end_transaction(self.0.take());
        }
    }
    let _restore = Restore(begin_transaction(Some(Rc::new(animation))));
    changes()
}

fn as_animation(transaction: Option<Transaction>) -> Option<Rc<Animation>> {
    transaction.and_then(|transaction| transaction.downcast::<Animation>().ok())
}

/// The animation the running effect was scheduled with, if any.
pub fn current_animation() -> Option<Rc<Animation>> {
    as_animation(current_transaction())
}

/// The animation around what is asked for now, for what is done later and not by an effect: that of the
/// [`with_animation`] it is asked in, or of the effect that asks for it.
pub fn enclosing_animation() -> Option<Rc<Animation>> {
    as_animation(open_transaction()).or_else(current_animation)
}

/// The latest animation an effect ran with since the last call, and forgets it. The app hands it
/// to [`LayoutAnimationScope`] around layout.
pub fn take_flush_animation() -> Option<Rc<Animation>> {
    as_animation(take_flush_transaction())
}

#[cfg(test)]
mod tests;
