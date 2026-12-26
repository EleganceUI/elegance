//! The performance overlay: F7 (or Ctrl+F12) puts a translucent panel in the corner of every window of the app,
//! with the frame times, the rate, the pacing of the frames, what each stage of a frame took, and what
//! the process uses.

mod draw;
mod stats;

use stats::summarize;
pub(crate) use stats::{FrameSeverity, classify_frame};

use elg_platform::{ProcessUsage, process_usage};
use elg_render::FrameTimings;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// How many frame intervals are kept for each window: about 15 s at 75 Hz.
const KEEP: usize = 1200;

/// How many frame times the graph shows.
const GRAPH_BARS: usize = 120;

/// A gap between two frames longer than this (when no posting metadata is present) is the app
/// being idle, not a frame that took that long.
const IDLE_GAP_MS: f32 = 250.0;

/// Upper bound on a continuous-motion frame interval so waking from OS sleep or minimize does not
/// record a multi-second pause as a frame time.
const CONTINUOUS_GAP_MS: f32 = 1000.0;

/// How often the panel is drawn again when nothing else asks for a frame, in seconds.
const REFRESH_EVERY: f64 = 0.25;

/// How often the processor time and memory are read, in seconds.
const USAGE_EVERY: f64 = 0.5;

/// Whether `ELG_PERF_OVERLAY` asks for the overlay to be on when the app starts: set, and not to `0`.
pub(crate) fn wanted_from_env() -> bool {
    std::env::var("ELG_PERF_OVERLAY").is_ok_and(|value| !value.is_empty() && value != "0")
}

/// What is known of the frames of one window.
#[derive(Default)]
struct History {
    last_shown_micros: Option<u64>,
    /// Wall-clock time (in seconds) when the last active frame-pacing interval was recorded.
    last_interval_at: Option<f64>,
    /// The time between one image shown and the next during active rendering, in milliseconds.
    intervals: VecDeque<f32>,
    /// When the images shown in the last second were shown, in seconds.
    shown: VecDeque<f64>,
    /// When the frames built in the last second were built, in seconds.
    built: VecDeque<f64>,
    /// What the UI thread took to build the last frame, in milliseconds.
    build_ms: f32,
    /// What the render thread measured of the last image shown.
    last: FrameTimings,
    /// The time from an event to the image shown for it, in milliseconds, newest last.
    latencies: VecDeque<f32>,
    /// How far each image shown was behind the size of the window when it was shown, in pixels, newest last.
    behind: VecDeque<u32>,
    /// How long each frame waited, from the oldest event that asked for it to the start of its build, in
    /// milliseconds, newest last: the time that a window held back for the tick of its display (or for the spacing
    /// of frames) is not in any stage of the frame, and is in "event to present".
    held: VecDeque<f32>,
}

/// How the UI thread spent a turn of its loop.
struct UiTurn {
    at: f64,
    /// Seconds of work, not counting the wait for a frame to be drawn.
    work: f64,
    /// Seconds waiting for the render thread to draw the frame the turn animates.
    waited: f64,
}

/// What the process used, and the rate it used it at.
#[derive(Default)]
struct Usage {
    last: Option<(f64, ProcessUsage)>,
    /// Of one core: more than 100 where several are busy.
    cpu_percent: Option<f32>,
    resident_bytes: Option<u64>,
}

/// Metadata about a posted frame, used when it is shown to separate real stutters from idle gaps.
pub(crate) struct PostedFrame {
    pub window: u32,
    pub sequence: u64,
    pub refresh_only: bool,
    /// When the oldest input event that triggered this frame arrived, in seconds.
    pub event_since: Option<f64>,
    /// When the UI thread started building this frame, in seconds.
    pub build_started: f64,
    /// True when the window was already continuously animating before this frame was built.
    pub continuous: bool,
    /// Refresh rate of the window's display in Hz.
    pub refresh_hz: f32,
}

/// Per-frame posting metadata retained until the render thread answers for that frame.
struct PostedMeta {
    event_since: Option<f64>,
    build_started: f64,
    continuous: bool,
    refresh_hz: f32,
}

/// Structured performance telemetry for a window, shared by the Inspector's Performance tab.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct PerfSnapshot {
    pub shown_fps: usize,
    pub built_fps: usize,
    /// Active frame rate computed from recent continuous intervals (ignores idle gaps).
    pub active_fps: f32,
    /// True when active frame-pacing intervals arrived within the last second.
    pub active: bool,
    /// Number of active frame-pacing intervals in the current history.
    pub sample_count: usize,
    pub last_ms: f32,
    pub refresh_hz: f32,
    pub mean_ms: f32,
    pub median_ms: f32,
    pub worst_ms: f32,
    pub low_1_fps: f32,
    pub low_01_fps: f32,
    pub jitter_ms: f32,
    pub late_count: usize,
    pub late_threshold_ms: f32,
    pub build_ms: f32,
    pub submit_ms: f32,
    pub present_ms: f32,
    pub gpu_ms: Option<f32>,
    pub ui_busy_pct: f32,
    pub ui_wait_pct: f32,
    pub held_ms: Option<(f32, f32, f32)>,
    pub latency_ms: Option<(f32, f32, f32)>,
    pub behind_px: Option<(u32, f32, u32)>,
    pub cpu_pct: Option<f32>,
    pub resident_bytes: Option<u64>,
    pub adapter: Option<String>,
    /// Up to the latest [`GRAPH_BARS`] frame intervals in milliseconds, oldest first.
    pub bars: Vec<f32>,
}

/// The overlay's state for the app.
#[derive(Default)]
pub(crate) struct PerfOverlay {
    enabled: bool,
    /// True while the Inspector window is open so telemetry is recorded for its Performance tab
    /// even when the F7 corner overlay is off.
    inspector_watching: bool,
    windows: HashMap<u32, History>,
    usage: Usage,
    next_refresh: f64,
    adapter: Option<String>,
    /// The turns of the UI thread in the last second.
    turns: VecDeque<UiTurn>,
    /// The windows that were asked for a frame only to show new numbers: such a frame is not a frame
    /// of the app, and the time since the one before it is the app being idle.
    refresh_only: HashSet<u32>,
    /// The frames posted for that reason, by window and sequence.
    refresh_frames: HashSet<(u32, u64)>,
    /// Per-frame metadata for posted frames not yet answered by the render thread.
    posted_frames: BTreeMap<(u32, u64), PostedMeta>,
    /// The lines of numbers as they were shaped at the last refresh, by window, scale and what the panel was
    /// shown with. Shaping text is most of what drawing the panel costs, and the numbers change only at a refresh,
    /// so a frame that is built between two refreshes takes these instead of shaping them again.
    panel_text: HashMap<PanelKey, PanelText>,
}

/// Which shaped text of the panel is for: the window, its scale and refresh rate (as bits), and whether there are fonts.
type PanelKey = (u32, u32, u32, bool);

/// The shaped lines of the panel: their count, which sets its height, and what draws them at the panel's origin.
struct PanelText {
    lines: usize,
    commands: Vec<elg_render::display::Command>,
}

impl PerfOverlay {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Whether telemetry is being collected (either for the F7 overlay or the Inspector).
    fn collecting(&self) -> bool {
        self.enabled || self.inspector_watching
    }

    /// Whether the times of frames are noted: for the panel, the inspector, and for the profiler
    /// that says each second where the time went, which has no panel.
    fn recording(&self) -> bool {
        self.collecting() || elg_core::profile::profiling()
    }

    /// Enables or disables telemetry collection for the Inspector without toggling the F7 overlay.
    #[cfg(feature = "inspector")]
    pub fn set_inspector_watching(&mut self, watching: bool, now: f64) {
        if self.inspector_watching == watching {
            return;
        }
        self.inspector_watching = watching;
        if !self.collecting() {
            self.clear_history();
        } else if watching {
            self.read_usage(now);
        }
    }

    /// Clears all collected frame/CPU history.
    pub fn clear_history(&mut self) {
        self.windows.clear();
        self.turns.clear();
        self.refresh_only.clear();
        self.refresh_frames.clear();
        self.posted_frames.clear();
        self.usage = Usage::default();
        self.panel_text.clear();
    }

    /// Shows or hides the panel. What was collected is dropped when both tools are off, so that it
    /// starts from nothing, as the first time.
    pub fn toggle(&mut self, now: f64) {
        self.enabled = !self.enabled;
        if !self.collecting() || self.enabled {
            self.clear_history();
        }
        self.next_refresh = now;
    }

    /// Returns a live performance snapshot for `window` to display in the Inspector's Performance tab,
    /// refreshing process CPU/memory usage first.
    pub fn snapshot(&mut self, window: u32, refresh_hz: f32, now: f64) -> PerfSnapshot {
        self.read_usage(now);

        self.snapshot_read_only(window, refresh_hz, now)
    }

    /// Computes a performance snapshot for `window` from already-collected history without mutating
    /// process usage state.
    pub(super) fn snapshot_read_only(
        &self,
        window: u32,
        refresh_hz: f32,
        now: f64,
    ) -> PerfSnapshot {
        let interval = 1000.0 / refresh_hz.max(1.0);
        let late_threshold_ms = interval * 1.5;
        let empty = History::default();
        let history = self.windows.get(&window).unwrap_or(&empty);
        let times: Vec<f32> = history.intervals.iter().copied().collect();
        let summary = summarize(&times, late_threshold_ms);
        let shown_fps = history.shown.iter().filter(|t| now - **t <= 1.0).count();
        let built_fps = history.built.iter().filter(|t| now - **t <= 1.0).count();
        let active_fps = recent_active_fps(&history.intervals).unwrap_or(0.0);
        let active = history.last_interval_at.is_some_and(|t| now - t <= 1.0);
        let sample_count = history.intervals.len();
        let last_ms = history.intervals.back().copied().unwrap_or(0.0);
        let timings = history.last;

        let stats_f32 = |all: &VecDeque<f32>| -> Option<(f32, f32, f32)> {
            if all.is_empty() {
                return None;
            }
            let last = all.back().copied().unwrap_or(0.0);
            let mean = all.iter().sum::<f32>() / all.len() as f32;
            let worst = all.iter().copied().fold(0.0_f32, f32::max);
            Some((last, mean, worst))
        };

        let behind_px = if history.behind.is_empty() {
            None
        } else {
            let last = history.behind.back().copied().unwrap_or(0);
            let mean = history.behind.iter().sum::<u32>() as f32 / history.behind.len() as f32;
            let worst = history.behind.iter().copied().max().unwrap_or(0);
            Some((last, mean, worst))
        };

        let ui_busy_pct = (self.turns.iter().map(|t| t.work).sum::<f64>() * 100.0) as f32;
        let ui_wait_pct = (self.turns.iter().map(|t| t.waited).sum::<f64>() * 100.0) as f32;

        let shown_bars = history.intervals.len().min(GRAPH_BARS);
        let first_bar = history.intervals.len() - shown_bars;
        let bars: Vec<f32> = history.intervals.iter().skip(first_bar).copied().collect();

        PerfSnapshot {
            shown_fps,
            built_fps,
            active_fps,
            active,
            sample_count,
            last_ms,
            refresh_hz,
            mean_ms: summary.mean_ms,
            median_ms: summary.median_ms,
            worst_ms: summary.worst_ms,
            low_1_fps: summary.low_1_fps,
            low_01_fps: summary.low_01_fps,
            jitter_ms: summary.jitter_ms,
            late_count: summary.late,
            late_threshold_ms,
            build_ms: history.build_ms,
            submit_ms: timings.submit_micros as f32 / 1000.0,
            present_ms: timings.present_micros as f32 / 1000.0,
            gpu_ms: (timings.gpu_micros > 0).then_some(timings.gpu_micros as f32 / 1000.0),
            ui_busy_pct,
            ui_wait_pct,
            held_ms: stats_f32(&history.held),
            latency_ms: stats_f32(&history.latencies),
            behind_px,
            cpu_pct: self.usage.cpu_percent,
            resident_bytes: self.usage.resident_bytes,
            adapter: self.adapter.clone(),
            bars,
        }
    }

    /// Drops all per-window tracking when a window, popup, or tool window closes.
    pub fn remove_window(&mut self, window: u32) {
        self.windows.remove(&window);
        self.refresh_only.remove(&window);
        self.refresh_frames.retain(|(of, _)| *of != window);
        self.posted_frames.retain(|(of, _), _| *of != window);
        self.panel_text.retain(|(of, _, _, _), _| *of != window);
    }

    pub fn set_adapter(&mut self, adapter: Option<String>) {
        self.adapter = adapter;
    }

    /// `window` is asked for a frame only to show new numbers.
    pub fn mark_refresh_only(&mut self, window: u32) {
        self.refresh_only.insert(window);
    }

    /// Whether the frame about to be built for `window` is one that was asked for only to show new
    /// numbers.
    pub fn take_refresh_only(&mut self, window: u32) -> bool {
        self.refresh_only.remove(&window)
    }

    /// Records that a frame was posted to the render thread.
    pub fn note_posted(&mut self, posted: PostedFrame) {
        if self.recording() && !posted.refresh_only {
            if self.posted_frames.len() > 256 {
                self.posted_frames.clear();
            }

            self.posted_frames.insert(
                (posted.window, posted.sequence),
                PostedMeta {
                    event_since: posted.event_since,
                    build_started: posted.build_started,
                    continuous: posted.continuous,
                    refresh_hz: posted.refresh_hz,
                },
            );
        }

        if !posted.refresh_only {
            return;
        }

        if self.refresh_frames.len() > 64 {
            self.refresh_frames.clear();
        }

        self.refresh_frames.insert((posted.window, posted.sequence));
    }

    /// An image of `window` was shown `pixels` behind the size the window had then (0 when it was its size).
    pub fn note_size_behind(&mut self, window: u32, pixels: u32) {
        if !self.collecting() {
            return;
        }

        let history = self.windows.entry(window).or_default();

        history.behind.push_back(pixels);

        while history.behind.len() > 240 {
            history.behind.pop_front();
        }
    }

    /// The UI thread went round its loop once: `work` seconds of work, and `waited` seconds for the
    /// frame it animates to be drawn.
    pub fn note_ui_turn(&mut self, work: f64, waited: f64, now: f64) {
        if !self.collecting() {
            return;
        }

        self.turns.push_back(UiTurn {
            at: now,
            work,
            waited,
        });

        while self.turns.front().is_some_and(|turn| now - turn.at > 1.0) {
            self.turns.pop_front();
        }
    }

    /// An image of `window` was shown, as the render thread says, for the frame `sequence`.
    pub fn note_shown(&mut self, window: u32, sequence: u64, timings: FrameTimings, now: f64) {
        if !self.recording() || timings.shown_at_micros == 0 {
            return;
        }

        // Collect metadata for this frame and any earlier frames of this window that it replaced.
        let later = self.posted_frames.split_off(&(window, sequence + 1));
        let mut oldest_event = f64::INFINITY;
        let mut earliest_work = f64::INFINITY;
        let mut continuous = false;
        let mut refresh_hz = None;
        let mut had_meta = false;

        for (_, meta) in self.posted_frames.range((window, 0)..=(window, sequence)) {
            had_meta = true;
            if let Some(since) = meta.event_since {
                oldest_event = oldest_event.min(since);
                earliest_work = earliest_work.min(since);
            }
            earliest_work = earliest_work.min(meta.build_started);
            continuous |= meta.continuous;
            refresh_hz = Some(meta.refresh_hz);
        }

        self.posted_frames.retain(|(of, _), _| *of != window);
        self.posted_frames.extend(later);

        let latency_ms = if oldest_event.is_finite() {
            let ms =
                (timings.shown_at_micros as f64 / 1000.0 - oldest_event * 1000.0).max(0.0) as f32;

            elg_core::profile::plot("event to present (microseconds)", (ms * 1000.0) as i64);

            Some(ms)
        } else {
            None
        };

        if !self.collecting() {
            self.refresh_frames.remove(&(window, sequence));
            return;
        }

        let history = self.windows.entry(window).or_default();

        if let Some(ms) = latency_ms {
            history.latencies.push_back(ms);

            while history.latencies.len() > 240 {
                history.latencies.pop_front();
            }
        }

        // A frame for the numbers is not the app's: the next one starts over, as after idleness. The
        // same image shown again is not another frame.
        if self.refresh_frames.remove(&(window, sequence)) {
            history.last_shown_micros = None;

            return;
        }

        if history
            .last_shown_micros
            .is_some_and(|before| timings.shown_at_micros <= before)
        {
            return;
        }

        if let Some(before) = history.last_shown_micros {
            let ms = timings.shown_at_micros.saturating_sub(before) as f32 / 1000.0;
            // For non-animating windows, skip gaps where the app sat idle waiting for input for
            // more than ~1.25 refreshes before work even started; continuous animations and
            // back-to-back interactions still record real stutters up to CONTINUOUS_GAP_MS.
            let active_gap = if had_meta {
                let idle_limit_ms = 1000.0 / refresh_hz.unwrap_or(60.0).max(1.0) * 1.25;
                let before_s = before as f64 / 1_000_000.0;
                let idle_before_ms = ((earliest_work - before_s) * 1000.0).max(0.0) as f32;

                (continuous || idle_before_ms <= idle_limit_ms) && ms < CONTINUOUS_GAP_MS
            } else {
                ms < IDLE_GAP_MS
            };

            if active_gap {
                history.intervals.push_back(ms);
                history.last_interval_at = Some(now);

                while history.intervals.len() > KEEP {
                    history.intervals.pop_front();
                }
            }
        }

        history.last_shown_micros = Some(timings.shown_at_micros);
        history.last = timings;
        history.shown.push_back(now);
        forget_older_than_a_second(&mut history.shown, now);
    }

    /// The frame `sequence` of `window` was answered as not shown (it was the same as the one before, or the window is
    /// hidden): the events that asked for it, and for the frames before it, changed nothing that was shown, so no
    /// image is charged with their time. What a frame that was replaced by a newer one asked for is not forgotten:
    /// the newer image shows it, and it is charged to that.
    pub fn note_not_shown(&mut self, window: u32, sequence: u64) {
        if !self.recording() {
            return;
        }

        let later = self.posted_frames.split_off(&(window, sequence + 1));

        self.posted_frames.retain(|(of, _), _| *of != window);
        self.posted_frames.extend(later);
        self.refresh_frames.remove(&(window, sequence));
    }

    /// A frame of `window` began to be built `seconds` after the oldest event that asked for it came.
    pub fn note_held(&mut self, window: u32, seconds: f64) {
        if !self.recording() {
            return;
        }

        let ms = (seconds * 1000.0).max(0.0) as f32;

        elg_core::profile::plot("held before the build (microseconds)", (ms * 1000.0) as i64);

        if !self.collecting() {
            return;
        }

        let history = self.windows.entry(window).or_default();

        history.held.push_back(ms);

        while history.held.len() > 240 {
            history.held.pop_front();
        }
    }

    /// A frame of `window` was built, in `seconds`.
    pub fn note_built(&mut self, window: u32, seconds: f64, now: f64) {
        if !self.collecting() {
            return;
        }

        let history = self.windows.entry(window).or_default();

        history.build_ms = (seconds * 1000.0) as f32;
        history.built.push_back(now);
        forget_older_than_a_second(&mut history.built, now);
    }

    /// Reads what the process uses, and says whether the windows are to be drawn again for it.
    pub fn tick(&mut self, now: f64) -> bool {
        if !self.enabled || now < self.next_refresh {
            return false;
        }

        self.next_refresh = now + REFRESH_EVERY;
        self.read_usage(now);
        // The numbers change only here, so the text is shaped again for the frames after this.
        self.panel_text.clear();

        true
    }

    /// When the loop is to wake for the panel.
    pub fn next_deadline(&self) -> Option<f64> {
        self.enabled.then_some(self.next_refresh)
    }

    fn read_usage(&mut self, now: f64) {
        let due = self
            .usage
            .last
            .is_none_or(|(before, _)| now - before >= USAGE_EVERY);

        if !due {
            return;
        }

        let Some(read) = process_usage() else {
            return;
        };

        if let Some((before, earlier)) = self.usage.last {
            let wall = now - before;

            if wall > 0.0 {
                self.usage.cpu_percent =
                    Some((((read.cpu_seconds - earlier.cpu_seconds) / wall) * 100.0) as f32);
            }
        }

        self.usage.resident_bytes = Some(read.resident_bytes);
        self.usage.last = Some((now, read));
    }
}

fn forget_older_than_a_second(times: &mut VecDeque<f64>, now: f64) {
    while times.front().is_some_and(|time| now - time > 1.0) {
        times.pop_front();
    }
}

/// Active FPS over the most recent ~1 second of active frame intervals, so short bursts report
/// their true pacing rate and sudden frame-rate drops show up immediately.
pub(super) fn recent_active_fps(intervals: &VecDeque<f32>) -> Option<f32> {
    let mut sum_ms = 0.0_f32;
    let mut count = 0_usize;

    for &ms in intervals.iter().rev() {
        if !ms.is_finite() || ms <= 0.0 {
            continue;
        }
        sum_ms += ms;
        count += 1;
        if sum_ms >= 1000.0 {
            break;
        }
    }

    (count > 0 && sum_ms > 0.0).then(|| 1000.0 * count as f32 / sum_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown_at(micros: u64) -> FrameTimings {
        FrameTimings {
            shown_at_micros: micros,
            ..FrameTimings::default()
        }
    }

    fn posted(
        window: u32,
        sequence: u64,
        refresh_only: bool,
        event_since: Option<f64>,
        build_started: f64,
        continuous: bool,
    ) -> PostedFrame {
        PostedFrame {
            window,
            sequence,
            refresh_only,
            event_since,
            build_started,
            continuous,
            refresh_hz: 75.0,
        }
    }

    #[test]
    fn what_comes_while_it_is_off_is_not_kept_and_the_gaps_of_an_idle_app_are_not_frames() {
        let mut overlay = PerfOverlay::default();

        overlay.note_shown(1, 1, shown_at(1_000), 0.0);

        assert!(overlay.windows.is_empty());

        overlay.toggle(0.0);

        for (index, at) in [10_000, 23_000, 36_000, 2_000_000, 2_013_000]
            .into_iter()
            .enumerate()
        {
            overlay.note_shown(1, index as u64, shown_at(at), index as f64 * 0.01);
        }

        // Three intervals of 13 ms, and the 2 s gap between them is not one.
        let intervals: Vec<f32> = overlay.windows[&1].intervals.iter().copied().collect();

        assert_eq!(intervals, vec![13.0, 13.0, 13.0]);
    }

    #[test]
    fn an_event_whose_frame_showed_nothing_is_not_charged_to_a_later_image() {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);

        // An event at 1.0 s, whose frame is answered as not shown; an event at 5.0 s, shown at 5.020 s.
        overlay.note_posted(posted(1, 1, false, Some(1.0), 1.001, false));
        overlay.note_not_shown(1, 1);
        overlay.note_posted(posted(1, 2, false, Some(5.0), 5.001, false));
        overlay.note_shown(1, 2, shown_at(5_020_000), 5.02);

        let latencies: Vec<f32> = overlay.windows[&1].latencies.iter().copied().collect();

        assert_eq!(latencies, vec![20.0]);
    }

    #[test]
    fn an_event_whose_frame_was_replaced_by_a_newer_one_is_charged_to_the_image_that_shows_its_change()
     {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);

        // Two frames posted for two events, the first replaced before it was drawn: the image shows both changes.
        overlay.note_posted(posted(1, 1, false, Some(1.0), 1.001, false));
        overlay.note_posted(posted(1, 2, false, Some(1.5), 1.501, false));
        overlay.note_shown(1, 2, shown_at(1_520_000), 1.52);

        let latencies: Vec<f32> = overlay.windows[&1].latencies.iter().copied().collect();

        assert_eq!(latencies, vec![520.0]);
    }

    #[test]
    fn what_a_frame_answered_as_not_shown_forgets_is_that_window_and_those_frames_only() {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);
        overlay.note_posted(posted(1, 1, false, Some(1.0), 1.001, false));
        overlay.note_posted(posted(1, 3, false, Some(3.0), 3.001, false));
        overlay.note_posted(posted(2, 1, false, Some(2.0), 2.001, false));
        overlay.note_not_shown(1, 2);

        let kept: Vec<(u32, u64)> = overlay.posted_frames.keys().copied().collect();

        assert_eq!(kept, vec![(1, 3), (2, 1)]);
    }

    #[test]
    fn the_time_a_frame_waited_to_be_built_is_kept_and_said_in_a_line() {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);
        overlay.note_held(1, 0.006);
        overlay.note_held(1, 0.012);

        let lines: Vec<String> = overlay
            .lines(1, 75.0, 1.0)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        let all = lines.join("\n");

        assert!(
            all.contains("held before the build 12.0 ms (avg 9.0, max 12.0)"),
            "{all}"
        );
    }

    #[test]
    fn how_far_behind_the_window_each_image_was_is_kept_only_while_the_panel_is_on_and_only_the_newest()
     {
        let mut overlay = PerfOverlay::default();

        overlay.note_size_behind(1, 5);

        assert!(overlay.windows.is_empty());

        overlay.toggle(0.0);

        for pixels in [0, 3, 12] {
            overlay.note_size_behind(1, pixels);
        }

        let behind: Vec<u32> = overlay.windows[&1].behind.iter().copied().collect();

        assert_eq!(behind, vec![0, 3, 12]);

        for _ in 0..300 {
            overlay.note_size_behind(1, 1);
        }

        assert_eq!(overlay.windows[&1].behind.len(), 240);
    }

    #[test]
    fn the_rates_count_the_frames_of_the_last_second_and_turning_it_off_forgets_them() {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);

        for step in 0..30 {
            let now = step as f64 * 0.05 + 0.02;

            overlay.note_built(1, 0.001, now);
            overlay.note_shown(1, step, shown_at(10_000 + step * 50_000), now);
        }

        // 30 frames over 1.45 s: the last second has 20.
        assert_eq!(overlay.windows[&1].built.len(), 20);
        assert_eq!(overlay.windows[&1].shown.len(), 20);

        overlay.toggle(2.0);

        assert!(overlay.windows.is_empty());
        assert!(!overlay.enabled());
    }

    #[test]
    fn the_panel_is_drawn_again_when_it_is_time_and_not_before() {
        let mut overlay = PerfOverlay::default();

        assert!(!overlay.tick(1.0), "off");

        overlay.toggle(1.0);

        assert!(overlay.tick(1.0));
        assert!(!overlay.tick(1.1));
        assert!(overlay.tick(1.3));
        assert_eq!(overlay.next_deadline(), Some(1.3 + REFRESH_EVERY));
    }

    #[test]
    fn frames_that_are_only_for_the_numbers_and_images_shown_twice_are_not_frame_times() {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);

        // An idle app, drawn again every 240 ms for the panel: no frame time is 240 ms.
        for (sequence, at) in [
            (1_u64, 10_000_u64),
            (2, 250_000),
            (3, 490_000),
            (4, 730_000),
        ] {
            let now = sequence as f64 * 0.24;
            overlay.note_posted(posted(1, sequence, true, None, now, false));
            overlay.note_shown(1, sequence, shown_at(at), now);
        }

        assert!(overlay.windows[&1].intervals.is_empty());

        // The frame of the app that comes next does not take its time from the last of the others, and
        // an image shown again with nothing new has the time of the one before: it is not a frame.
        overlay.note_shown(1, 6, shown_at(740_000), 1.01);
        overlay.note_shown(1, 7, shown_at(740_000), 1.015);
        overlay.note_shown(1, 8, shown_at(753_000), 1.02);

        let intervals: Vec<f32> = overlay.windows[&1].intervals.iter().copied().collect();

        assert_eq!(intervals, vec![13.0]);
    }

    #[test]
    fn the_ui_thread_is_busy_and_waiting_for_the_share_of_the_last_second_it_was() {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);

        for turn in 0..40 {
            // 10 ms of work and 5 ms waiting, in turns of 25 ms.
            overlay.note_ui_turn(0.010, 0.005, turn as f64 * 0.025);
        }

        let line = overlay.ui_line();

        assert!(line.contains("busy 40%"), "{line}");
        assert!(line.contains("waiting for render 20%"), "{line}");
    }

    #[test]
    fn the_time_from_an_event_to_the_image_is_from_the_oldest_event_that_no_image_showed_yet() {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);

        // Two frames are posted, the first for an event at 1.000 s, the second for one at 1.010 s: the
        // mailbox replaced the first, and the image of the second is shown at 1.040 s.
        overlay.note_posted(posted(1, 5, false, Some(1.000), 1.001, false));
        overlay.note_posted(posted(1, 6, false, Some(1.010), 1.011, false));
        overlay.note_shown(1, 6, shown_at(1_040_000), 1.04);

        let latencies: Vec<f32> = overlay.windows[&1].latencies.iter().copied().collect();

        assert_eq!(latencies.len(), 1);
        assert!((latencies[0] - 40.0).abs() < 0.5, "{latencies:?}");
        assert!(overlay.posted_frames.is_empty());

        // A frame posted after is not touched by an image of an earlier one.
        overlay.note_posted(posted(1, 8, false, Some(2.0), 2.001, false));
        overlay.note_shown(1, 7, shown_at(2_005_000), 2.005);

        assert_eq!(overlay.windows[&1].latencies.len(), 1);
        assert_eq!(overlay.posted_frames.len(), 1);
    }

    #[test]
    fn sporadic_idle_gaps_between_events_are_not_recorded_as_slow_frame_intervals() {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);

        // Four sporadic clicks spaced 120 ms apart on a 75 Hz screen, each taking 1 ms to present.
        for i in 0..4_u64 {
            let event_s = 1.0 + i as f64 * 0.120;
            let shown_us = ((event_s + 0.001) * 1_000_000.0) as u64;

            overlay.note_posted(posted(
                1,
                i + 1,
                false,
                Some(event_s),
                event_s + 0.0002,
                false,
            ));
            overlay.note_shown(1, i + 1, shown_at(shown_us), event_s + 0.001);
        }

        let snap = overlay.snapshot(1, 75.0, 1.40);

        assert_eq!(snap.sample_count, 0, "idle gaps must not pollute intervals");
        assert!(!snap.active);
        assert_eq!(snap.late_count, 0);
        assert!(snap.bars.is_empty());
        // Event-to-present latency is still measured accurately (~1 ms).
        let (last_lat, _, worst_lat) = snap.latency_ms.expect("latency recorded");
        assert!(last_lat < 2.0 && worst_lat < 2.0, "{last_lat}, {worst_lat}");
    }

    #[test]
    fn continuous_animations_and_active_drags_still_record_real_stutters() {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);

        // Continuous animation: steady 13.3 ms frames with one genuine 120 ms hitch.
        overlay.note_posted(posted(1, 1, false, None, 1.000, false));
        overlay.note_shown(1, 1, shown_at(1_013_000), 1.013);

        overlay.note_posted(posted(1, 2, false, None, 1.014, true));
        overlay.note_shown(1, 2, shown_at(1_026_000), 1.026);

        // Stutter: 120 ms gap while animating must be captured.
        overlay.note_posted(posted(1, 3, false, None, 1.135, true));
        overlay.note_shown(1, 3, shown_at(1_146_000), 1.146);

        // Active non-animating drag: event arrives 4 ms after previous frame, then stalls 80 ms.
        overlay.note_posted(posted(1, 4, false, Some(1.150), 1.220, false));
        overlay.note_shown(1, 4, shown_at(1_226_000), 1.226);

        let intervals: Vec<f32> = overlay.windows[&1].intervals.iter().copied().collect();

        assert_eq!(intervals, vec![13.0, 120.0, 80.0]);

        let snap = overlay.snapshot(1, 75.0, 1.23);

        assert_eq!(snap.sample_count, 3);
        assert!(snap.active);
        assert_eq!(snap.late_count, 2);
        assert_eq!(snap.worst_ms, 120.0);
    }

    #[test]
    fn recent_active_fps_reports_true_burst_rate_and_tracks_recent_slowdowns() {
        // Short 0.2 s burst of 15 frames at 75 Hz should report ~75 fps, not 15 fps.
        let burst: VecDeque<f32> = std::iter::repeat_n(1000.0 / 75.0, 15).collect();
        let fps = recent_active_fps(&burst).expect("has samples");

        assert!((fps - 75.0).abs() < 0.5, "{fps}");

        // 200 fast frames followed by 35 slow 33.3 ms frames (~1.16 s): recent window reports ~30 fps.
        let mut mixed: VecDeque<f32> = std::iter::repeat_n(1000.0 / 75.0, 200).collect();
        mixed.extend(std::iter::repeat_n(1000.0 / 30.0, 35));
        let fps = recent_active_fps(&mixed).expect("has samples");

        assert!((fps - 30.0).abs() < 0.5, "{fps}");
    }
}
