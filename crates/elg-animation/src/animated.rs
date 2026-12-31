//! Values that move toward a target over time, and the trigger for implicit animations.

use crate::{Animation, frame_time};
use elg_geometry::{CornerRadii, Point, Rect, Size, Transform2D};
use elg_reactive::current_update;
use std::cell::Cell;
use std::ops::AddAssign;

/// A value that can be blended between two states.
pub trait Interpolate: Clone {
    /// The value `t` of the way from `self` to `to`. `t` may leave 0..=1 for springs.
    fn interpolate(&self, to: &Self, t: f64) -> Self;
}

impl Interpolate for f32 {
    fn interpolate(&self, to: &Self, t: f64) -> Self {
        self + (to - self) * t as f32
    }
}

impl Interpolate for f64 {
    fn interpolate(&self, to: &Self, t: f64) -> Self {
        self + (to - self) * t
    }
}

impl Interpolate for Point {
    fn interpolate(&self, to: &Self, t: f64) -> Self {
        Point::new(self.x.interpolate(&to.x, t), self.y.interpolate(&to.y, t))
    }
}

impl Interpolate for Size {
    fn interpolate(&self, to: &Self, t: f64) -> Self {
        Size::new(
            self.width.interpolate(&to.width, t),
            self.height.interpolate(&to.height, t),
        )
    }
}

impl Interpolate for Rect {
    fn interpolate(&self, to: &Self, t: f64) -> Self {
        Rect::new(
            self.x.interpolate(&to.x, t),
            self.y.interpolate(&to.y, t),
            self.width.interpolate(&to.width, t),
            self.height.interpolate(&to.height, t),
        )
    }
}

impl Interpolate for CornerRadii {
    fn interpolate(&self, to: &Self, t: f64) -> Self {
        CornerRadii {
            top_left: self.top_left.interpolate(&to.top_left, t),
            top_right: self.top_right.interpolate(&to.top_right, t),
            bottom_right: self.bottom_right.interpolate(&to.bottom_right, t),
            bottom_left: self.bottom_left.interpolate(&to.bottom_left, t),
        }
    }
}

impl Interpolate for Transform2D {
    fn interpolate(&self, to: &Self, t: f64) -> Self {
        Transform2D::from_matrix(
            self.a.interpolate(&to.a, t),
            self.b.interpolate(&to.b, t),
            self.c.interpolate(&to.c, t),
            self.d.interpolate(&to.d, t),
            self.tx.interpolate(&to.tx, t),
            self.ty.interpolate(&to.ty, t),
        )
    }
}

/// A value that is moving, or has moved, to a target. Reads sample the frame clock.
#[derive(Debug, Clone)]
pub struct Animated<T> {
    from: T,
    to: T,
    animation: Option<Animation>,
    start: f64,
}

impl<T: Interpolate> Animated<T> {
    /// A value at rest at `value`.
    pub fn new(value: T) -> Self {
        Self {
            from: value.clone(),
            to: value,
            animation: None,
            start: 0.0,
        }
    }

    /// Moves to `value`: at once when `animation` is `None`, otherwise from wherever the value is
    /// now, starting at the current frame time.
    pub fn set(&mut self, value: T, animation: Option<&Animation>) {
        match animation {
            None => {
                self.from = value.clone();
                self.to = value;
                self.animation = None;
            }
            Some(animation) => {
                self.from = self.current();
                self.to = value;
                self.animation = Some(animation.clone());
                self.start = frame_time();
            }
        }
    }

    /// Moves on to `value` instead, for a target that is known better on the way: a value that is moving
    /// goes on from where it is and arrives when it would have, and one at rest is there at once. A spring that
    /// is about to pass its target starts again from where it is, and passes `value` by no more than it would have.
    pub fn retarget(&mut self, value: T) {
        let elapsed = frame_time() - self.start;
        let (left, farthest) = match &self.animation {
            Some(animation) if !animation.finished(elapsed) => (
                1.0 - animation.progress(elapsed),
                animation.farthest_after(elapsed),
            ),
            _ => return self.set(value, None),
        };
        let current = self.current();

        // What is left of the way is stretched to the one to `value`, and how far it goes past the target with it.
        if left.abs() < 0.01 || farthest > left.abs() + 1e-6 {
            self.from = current;
            self.start = frame_time();
        } else {
            // The start from which it would be here now on its way to `value`.
            self.from = current.interpolate(&value, 1.0 - 1.0 / left);
        }

        self.to = value;
    }

    /// The value at the current frame time.
    pub fn current(&self) -> T {
        match &self.animation {
            Some(animation) if !animation.finished(frame_time() - self.start) => self
                .from
                .interpolate(&self.to, animation.progress(frame_time() - self.start)),
            _ => self.to.clone(),
        }
    }

    /// The value it is moving to.
    pub fn target(&self) -> &T {
        &self.to
    }

    /// Whether it is still moving.
    pub fn animating(&self) -> bool {
        self.animation
            .as_ref()
            .is_some_and(|animation| !animation.finished(frame_time() - self.start))
    }
}

impl Animated<Rect> {
    /// Moves the start and the target by `x` and `y`, for what is laid out elsewhere and is to be seen where it was.
    pub fn translate(&mut self, x: f32, y: f32) {
        self.from = self.from.translated(x, y);
        self.to = self.to.translated(x, y);
    }
}

impl<T: Interpolate + AddAssign + Copy> Animated<T> {
    /// Moves the start and the target by `delta`, so a view that scrolled its content keeps its
    /// place in an animation that is under way.
    pub fn shift(&mut self, delta: T) {
        self.from += delta;
        self.to += delta;
    }
}

/// The animation an `.animation(...)` modifier applies, and when it last fired.
///
/// A priority effect calls [`fire`](ImplicitAnimation::fire) when the watched value changes. It
/// stays fired until the frame's layout ends the current update.
#[derive(Debug)]
pub struct ImplicitAnimation {
    /// The animation to apply while fired.
    pub animation: Animation,
    fired_update: Cell<u64>,
}

impl ImplicitAnimation {
    /// An implicit animation that has not fired.
    pub fn new(animation: Animation) -> Self {
        Self {
            animation,
            fired_update: Cell::new(0),
        }
    }

    /// Marks it as fired in the current update.
    pub fn fire(&self) {
        self.fired_update.set(current_update());
    }

    /// Whether it fired in the current update.
    pub fn fired(&self) -> bool {
        self.fired_update.get() != 0 && self.fired_update.get() == current_update()
    }
}
