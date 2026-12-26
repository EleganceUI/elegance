//! Damped spring ODE solver and shared playback scheduling for animations and keyframe timelines.

use std::f64::consts::PI;

/// How close to the target a spring must be to count as settled.
pub(crate) const SPRING_TOLERANCE: f64 = 0.0005;

/// Clamps a duration to a finite non-negative number of seconds.
pub(crate) fn finite_duration(duration: f64) -> f64 {
    if duration.is_finite() {
        duration.max(0.0)
    } else {
        0.0
    }
}

/// Physical parameters of a damped spring for [`KeyframeSegment::Spring`](crate::KeyframeSegment::Spring)
/// and [`Animation::spring`](crate::Animation::spring).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    /// Undamped natural period in seconds (smaller is stiffer/faster).
    pub response: f64,
    /// Damping ratio (`1.0` settles without overshoot, `< 1.0` bounces, `> 1.0` is overdamped).
    pub damping: f64,
}

impl Default for Spring {
    fn default() -> Self {
        Self::smooth()
    }
}

impl Spring {
    /// A damped spring with the given `response` (seconds) and `damping` ratio. Non-finite inputs
    /// fall back to sensible defaults and values are clamped to safe ranges.
    pub fn new(response: f64, damping: f64) -> Self {
        // A response or damping that is not finite counts as the usual one, not as an extreme.
        let response = if response.is_finite() {
            response.clamp(0.01, 1e6)
        } else {
            0.5
        };
        let damping = if damping.is_finite() {
            damping.clamp(0.01, 1e4)
        } else {
            0.825
        };

        Self { response, damping }
    }

    /// Smooth spring with no overshoot (`response = 0.5`, `damping = 1.0`).
    pub const fn smooth() -> Self {
        Self {
            response: 0.5,
            damping: 1.0,
        }
    }

    /// Quick, crisp spring with subtle overshoot (`response = 0.35`, `damping = 0.85`).
    pub const fn snappy() -> Self {
        Self {
            response: 0.35,
            damping: 0.85,
        }
    }

    /// Playful, bouncy spring (`response = 0.5`, `damping = 0.7`).
    pub const fn bouncy() -> Self {
        Self {
            response: 0.5,
            damping: 0.7,
        }
    }

    /// Advances a 1D spring from `(pos, vel)` toward `target` by `dt` seconds, returning
    /// `(new_pos, new_vel)`.
    pub fn step(self, pos: f64, vel: f64, target: f64, dt: f64) -> (f64, f64) {
        if !dt.is_finite() || dt <= 0.0 {
            return (pos, vel);
        }

        let spring = Self::new(self.response, self.damping);
        let omega = 2.0 * PI / spring.response;
        let zeta = spring.damping;
        let y0 = pos - target;
        let v0 = vel;

        let (y, v) = if zeta < 1.0 - 1e-6 {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let decay = (-zeta * omega * dt).exp();
            let a = y0;
            let b = (v0 + zeta * omega * y0) / wd;
            let (sin, cos) = (wd * dt).sin_cos();
            let y = decay * (a * cos + b * sin);
            let v = decay * ((b * wd - a * zeta * omega) * cos - (a * wd + b * zeta * omega) * sin);

            (y, v)
        } else if zeta <= 1.0 + 1e-6 {
            let decay = (-omega * dt).exp();
            let a = y0;
            let b = v0 + omega * y0;
            let y = decay * (a + b * dt);
            let v = decay * (b - omega * (a + b * dt));

            (y, v)
        } else {
            // Cancellation-free root computation for large damping ratios.
            let sum = zeta + (zeta * zeta - 1.0).sqrt();
            let (r1, r2) = (-omega / sum, -omega * sum);
            let c1 = (v0 - r2 * y0) / (r1 - r2);
            let c2 = (r1 * y0 - v0) / (r1 - r2);
            let (e1, e2) = ((r1 * dt).exp(), (r2 * dt).exp());
            let y = c1 * e1 + c2 * e2;
            let v = c1 * r1 * e1 + c2 * r2 * e2;

            (y, v)
        };

        let next_pos = target + y;

        if next_pos.is_finite() && v.is_finite() {
            (next_pos, v)
        } else {
            (target, 0.0)
        }
    }

    /// Evaluates spring progress from `0.0` toward `1.0` starting from rest at `t` seconds.
    pub(crate) fn progress(self, t: f64) -> f64 {
        if !t.is_finite() {
            return if t.is_sign_positive() { 1.0 } else { 0.0 };
        }

        if t <= 0.0 {
            return 0.0;
        }

        self.step(0.0, 0.0, 1.0, t).0
    }

    /// Approximate time in seconds for the spring to settle within [`SPRING_TOLERANCE`].
    pub(crate) fn settle_duration(self) -> f64 {
        let spring = Self::new(self.response, self.damping);
        let omega = 2.0 * PI / spring.response;
        let zeta = spring.damping;
        let decay = if zeta <= 1.0 {
            zeta * omega
        } else {
            omega / (zeta + (zeta * zeta - 1.0).sqrt())
        };

        (1.0 / SPRING_TOLERANCE).ln() / decay + if zeta >= 1.0 - 1e-6 { 1.0 / omega } else { 0.0 }
    }
}

/// Shared delay, repeat-count, and autoreverse scheduling for timed animations and keyframe
/// timelines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PlaybackSchedule {
    pub delay: f64,
    /// Number of plays; negative repeats forever.
    pub plays: i32,
    pub autoreverses: bool,
}

/// Where an elapsed time lands within a [`PlaybackSchedule`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PlaybackPosition {
    /// Before the delay has elapsed.
    BeforeStart,
    /// Single-play evaluation at `t >= 0.0` (unclamped so springs continue settling past
    /// `length`), alongside whether `t >= length`.
    SinglePlay { t: f64, finished: bool },
    /// Active repeating cycle at `local` seconds within `0.0..length`.
    Cycle { local: f64, reversed: bool },
    /// All finite plays have completed; `at_start` is true when an even autoreversing count ends
    /// back at `0.0`.
    Finished { at_start: bool },
}

impl PlaybackSchedule {
    /// Maps `elapsed` seconds against one cycle `length` into a [`PlaybackPosition`].
    pub(crate) fn position(self, elapsed: f64, length: f64) -> PlaybackPosition {
        if elapsed.is_nan() {
            return PlaybackPosition::BeforeStart;
        }

        let t = elapsed - self.delay;

        if t < 0.0 || t.is_nan() {
            return PlaybackPosition::BeforeStart;
        }

        if !t.is_finite() {
            return if self.plays < 0 {
                PlaybackPosition::BeforeStart
            } else {
                PlaybackPosition::Finished { at_start: false }
            };
        }

        if self.plays == 1 {
            return PlaybackPosition::SinglePlay {
                t,
                finished: t >= length,
            };
        }

        if length <= 0.0
            || length.is_nan()
            || (self.plays > 0 && t >= length * f64::from(self.plays))
        {
            return PlaybackPosition::Finished {
                at_start: self.autoreverses && self.plays > 0 && self.plays % 2 == 0,
            };
        }

        let play = (t / length).floor();
        let local = t - play * length;
        let reversed = self.autoreverses && play % 2.0 == 1.0;

        PlaybackPosition::Cycle { local, reversed }
    }

    /// Whether all plays are complete at `elapsed` seconds. Never true when `plays < 0`.
    pub(crate) fn finished(self, elapsed: f64, length: f64) -> bool {
        if self.plays < 0 {
            return false;
        }

        let elapsed = if elapsed.is_nan() { 0.0 } else { elapsed };

        elapsed - self.delay >= length * f64::from(self.plays)
    }
}
