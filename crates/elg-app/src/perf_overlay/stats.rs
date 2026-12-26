//! What a run of frame times comes to: the numbers that tell smooth from not.

/// Visual severity bucket for one frame time relative to the target refresh budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameSeverity {
    Good,
    Warn,
    Late,
}

/// Classifies a single frame duration (`ms`) against the target `budget_ms` and `late_ms`
/// threshold.
pub fn classify_frame(ms: f32, budget_ms: f32, late_ms: f32) -> FrameSeverity {
    if ms >= late_ms {
        FrameSeverity::Late
    } else if ms > budget_ms * 1.15 {
        FrameSeverity::Warn
    } else {
        FrameSeverity::Good
    }
}

/// The numbers of a run of frame times.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Summary {
    /// Frames each second over the run, from their mean.
    pub fps: f32,
    pub mean_ms: f32,
    pub median_ms: f32,
    /// The frames per second of the slowest 1 % of frames: 1000 over their mean time.
    pub low_1_fps: f32,
    /// The same for the slowest 0.1 %.
    pub low_01_fps: f32,
    pub worst_ms: f32,
    /// How far the frame times stray from their mean, in milliseconds (standard deviation): what
    /// makes smooth motion look uneven even when the rate is right.
    pub jitter_ms: f32,
    /// How many frames took longer than `late_ms` given to [`summarize`].
    pub late: usize,
}

/// The numbers of `frame_times` (milliseconds, in the order they came). A frame is late when it took
/// more than `late_ms`. All zero for no frames. Times that are not finite are left out.
pub fn summarize(frame_times: &[f32], late_ms: f32) -> Summary {
    let mut sorted: Vec<f32> = frame_times
        .iter()
        .copied()
        .filter(|t| t.is_finite() && *t >= 0.0)
        .collect();

    if sorted.is_empty() {
        return Summary::default();
    }

    sorted.sort_by(f32::total_cmp);

    let count = sorted.len() as f32;
    let mean = sorted.iter().sum::<f32>() / count;
    let variance = sorted.iter().map(|t| (t - mean) * (t - mean)).sum::<f32>() / count;
    let median = sorted[(sorted.len() - 1) / 2];
    // The mean of the slowest `fraction` of the frames (at least one), which is what a "1 % low" is.
    let slowest = |fraction: f32| {
        let taken = ((sorted.len() as f32 * fraction).ceil() as usize).clamp(1, sorted.len());
        let worst = &sorted[sorted.len() - taken..];

        worst.iter().sum::<f32>() / taken as f32
    };
    let per_second = |ms: f32| if ms > 0.0 { 1000.0 / ms } else { 0.0 };

    Summary {
        fps: per_second(mean),
        mean_ms: mean,
        median_ms: median,
        low_1_fps: per_second(slowest(0.01)),
        low_01_fps: per_second(slowest(0.001)),
        worst_ms: sorted[sorted.len() - 1],
        jitter_ms: variance.sqrt(),
        late: sorted.iter().filter(|t| **t > late_ms).count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_frames_have_no_jitter_and_their_rate_is_the_rate_of_every_one() {
        let summary = summarize(&[10.0; 200], 15.0);

        assert_eq!(summary.fps, 100.0);
        assert_eq!(summary.median_ms, 10.0);
        assert_eq!(summary.low_1_fps, 100.0);
        assert_eq!(summary.jitter_ms, 0.0);
        assert_eq!(summary.late, 0);
    }

    #[test]
    fn the_slowest_one_percent_and_the_worst_frame_show_a_stutter_the_mean_hides() {
        // 99 frames of 10 ms and one of 100 ms.
        let mut times = vec![10.0; 99];

        times.push(100.0);

        let summary = summarize(&times, 20.0);

        assert!(summary.mean_ms < 11.0);
        assert_eq!(summary.median_ms, 10.0);
        assert_eq!(summary.worst_ms, 100.0);
        // The slowest 1 % of 100 frames is the one frame.
        assert_eq!(summary.low_1_fps, 10.0);
        assert_eq!(summary.low_01_fps, 10.0);
        assert_eq!(summary.late, 1);
        assert!(summary.jitter_ms > 8.0);
    }

    #[test]
    fn no_frames_and_odd_numbers_make_no_trouble() {
        assert_eq!(summarize(&[], 10.0), Summary::default());
        assert_eq!(
            summarize(&[f32::NAN, f32::INFINITY, -1.0], 10.0),
            Summary::default()
        );
        assert_eq!(summarize(&[0.0, 0.0], 10.0).fps, 0.0);
    }

    #[test]
    fn frame_severity_buckets_on_budget_warn_and_late_frames() {
        let budget = 1000.0 / 60.0;
        let late = budget * 1.5;

        assert_eq!(classify_frame(16.0, budget, late), FrameSeverity::Good);
        assert_eq!(classify_frame(20.0, budget, late), FrameSeverity::Warn);
        assert_eq!(classify_frame(26.0, budget, late), FrameSeverity::Late);
    }
}
