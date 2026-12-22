//! The panel: a translucent plate in the top left corner of the window, a graph of the last frame
//! times, and lines of numbers.

use super::{GRAPH_BARS, PanelText, PerfOverlay, summarize};
use elg_geometry::{CornerRadii, Point, Rect};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Command, GlyphRun, RectCommand};
use elg_text::{FieldKind, LayoutOptions, TextAlignment};
use elg_ui::{Font, Fonts, Weight};

/// Points between the window's edge and the panel.
const MARGIN: f32 = 8.0;
const PADDING: f32 = 8.0;
const WIDTH: f32 = 330.0;
const GRAPH_HEIGHT: f32 = 48.0;
/// The frame time that fills the graph: longer ones are cut off at the top.
const GRAPH_TOP_MS: f32 = 50.0;
const TEXT_SIZE: f32 = 11.0;
const LINE: f32 = 14.0;

const TEXT: Color = Color::new(1.0, 1.0, 1.0, 0.92);
const DIM: Color = Color::new(1.0, 1.0, 1.0, 0.62);
const GOOD: Color = Color::new(0.36, 0.85, 0.48, 0.95);
const SLOW: Color = Color::new(1.0, 0.78, 0.25, 0.95);
const BAD: Color = Color::new(1.0, 0.36, 0.34, 0.95);

impl PerfOverlay {
    /// The commands that draw the panel for `window` at `scale`, on a screen that refreshes `refresh_hz`
    /// times a second. The text is left out where there are no `fonts`.
    pub fn commands(
        &mut self,
        window: u32,
        fonts: Option<&Fonts>,
        scale: f32,
        refresh_hz: f32,
        now: f64,
    ) -> Vec<Command> {
        if !self.enabled {
            return Vec::new();
        }

        let interval = 1000.0 / refresh_hz.max(1.0);
        let key = (
            window,
            scale.to_bits(),
            refresh_hz.to_bits(),
            fonts.is_some(),
        );

        if !self.panel_text.contains_key(&key) {
            let text = self.shaped_panel(window, fonts, scale, refresh_hz, now);

            self.panel_text.insert(key, text);
        }

        let text = &self.panel_text[&key];
        let height = PADDING * 2.0 + GRAPH_HEIGHT + 6.0 + LINE * text.lines as f32;
        let mut commands = vec![rect(
            Rect::new(MARGIN, MARGIN, WIDTH, height),
            CornerRadii::all(8.0),
            Color::new(0.04, 0.05, 0.07, 0.9),
        )];

        commands.extend(self.graph(window, interval));
        commands.extend(text.commands.iter().cloned());

        commands
    }

    /// The lines of numbers shaped where the panel's text is drawn, as the panel is at this moment.
    fn shaped_panel(
        &self,
        window: u32,
        fonts: Option<&Fonts>,
        scale: f32,
        refresh_hz: f32,
        now: f64,
    ) -> PanelText {
        let lines = self.lines(window, refresh_hz, now);
        let left = MARGIN + PADDING;
        let mut top = MARGIN + PADDING + GRAPH_HEIGHT + 6.0;
        let mut commands = Vec::new();

        for (text, color) in &lines {
            if let Some(fonts) = fonts {
                commands.extend(text_commands(
                    fonts,
                    text,
                    *color,
                    Point::new(left, top),
                    scale,
                ));
            }

            top += LINE;
        }

        PanelText {
            lines: lines.len(),
            commands,
        }
    }

    /// The bars of the last frame times and the line of one refresh.
    fn graph(&self, window: u32, interval: f32) -> Vec<Command> {
        let left = MARGIN + PADDING;
        let bottom = MARGIN + PADDING + GRAPH_HEIGHT;
        let bar = (WIDTH - PADDING * 2.0) / GRAPH_BARS as f32;
        let mut commands = Vec::new();

        if let Some(history) = self.windows.get(&window) {
            let shown = history.intervals.len().min(GRAPH_BARS);
            let first = history.intervals.len() - shown;

            for (index, ms) in history.intervals.iter().skip(first).enumerate() {
                let height = (ms.min(GRAPH_TOP_MS) / GRAPH_TOP_MS * GRAPH_HEIGHT).max(1.0);
                let color = if *ms <= interval * 1.2 {
                    GOOD
                } else if *ms <= interval * 2.2 {
                    SLOW
                } else {
                    BAD
                };
                let x = left + (GRAPH_BARS - shown + index) as f32 * bar;

                commands.push(rect(
                    Rect::new(x, bottom - height, (bar - 0.4).max(0.5), height),
                    CornerRadii::all(0.0),
                    color,
                ));
            }
        }

        // One refresh of the screen: a frame that is on this line or under it is on time.
        let y = bottom - interval.min(GRAPH_TOP_MS) / GRAPH_TOP_MS * GRAPH_HEIGHT;

        commands.push(rect(
            Rect::new(left, y, WIDTH - PADDING * 2.0, 1.0),
            CornerRadii::all(0.0),
            Color::new(1.0, 1.0, 1.0, 0.35),
        ));

        commands
    }

    /// How busy the UI thread was in the last second, and how long it waited for the renderer.
    pub(super) fn ui_line(&self) -> String {
        let work: f64 = self.turns.iter().map(|turn| turn.work).sum();
        let waited: f64 = self.turns.iter().map(|turn| turn.waited).sum();

        format!(
            "ui thread busy {:.0}% · waiting for render {:.0}%",
            work * 100.0,
            waited * 100.0
        )
    }

    /// The lines of numbers, each with its colour.
    pub(super) fn lines(&self, window: u32, refresh_hz: f32, now: f64) -> Vec<(String, Color)> {
        let interval = 1000.0 / refresh_hz.max(1.0);
        let empty = super::History::default();
        let history = self.windows.get(&window).unwrap_or(&empty);
        let times: Vec<f32> = history.intervals.iter().copied().collect();
        let summary = summarize(&times, interval * 1.5);
        let shown_now = history.shown.iter().filter(|t| now - **t <= 1.0).count();
        let built_now = history.built.iter().filter(|t| now - **t <= 1.0).count();
        let last = history.intervals.back().copied().unwrap_or(0.0);
        let recent_fps = super::recent_active_fps(&history.intervals);
        let active = history.last_interval_at.is_some_and(|t| now - t <= 1.0);
        let (headline, head) = match (active, recent_fps) {
            (true, Some(fps)) => {
                let color = if fps >= refresh_hz * 0.9 {
                    GOOD
                } else if fps >= refresh_hz * 0.5 {
                    SLOW
                } else {
                    BAD
                };
                (
                    format!("{fps:.0} fps · last {last:.1} ms · screen {refresh_hz:.0} Hz"),
                    color,
                )
            }
            _ if shown_now > 0 => (
                format!("idle ({shown_now} shown/s) · screen {refresh_hz:.0} Hz"),
                DIM,
            ),
            _ => (format!("idle · screen {refresh_hz:.0} Hz"), DIM),
        };
        let (avg_line, low_line, jitter_line) = if history.intervals.is_empty() {
            (
                "avg n/a · med n/a · worst n/a".to_owned(),
                "1% low n/a · 0.1% low n/a".to_owned(),
                format!("jitter n/a · late 0 (>{:.0} ms)", interval * 1.5),
            )
        } else {
            (
                format!(
                    "avg {:.1} · med {:.1} · worst {:.1} ms",
                    summary.mean_ms, summary.median_ms, summary.worst_ms
                ),
                format!(
                    "1% low {:.0} fps · 0.1% low {:.0} fps",
                    summary.low_1_fps, summary.low_01_fps
                ),
                format!(
                    "jitter {:.1} ms · late {} (>{:.0} ms)",
                    summary.jitter_ms,
                    summary.late,
                    interval * 1.5
                ),
            )
        };
        let timings = history.last;
        let latency = if history.latencies.is_empty() {
            "event to present n/a".to_owned()
        } else {
            let all = &history.latencies;
            let mean = all.iter().sum::<f32>() / all.len() as f32;
            let worst = all.iter().copied().fold(0.0_f32, f32::max);

            format!(
                "event to present {:.0} ms (avg {mean:.0}, max {worst:.0})",
                all.back().copied().unwrap_or(0.0)
            )
        };
        let held = if history.held.is_empty() {
            "held before the build n/a".to_owned()
        } else {
            let all = &history.held;
            let mean = all.iter().sum::<f32>() / all.len() as f32;
            let worst = all.iter().copied().fold(0.0_f32, f32::max);

            format!(
                "held before the build {:.1} ms (avg {mean:.1}, max {worst:.1})",
                all.back().copied().unwrap_or(0.0)
            )
        };
        let behind = if history.behind.is_empty() {
            "frame size behind window n/a".to_owned()
        } else {
            let all = &history.behind;
            let mean = all.iter().sum::<u32>() as f32 / all.len() as f32;
            let worst = all.iter().copied().max().unwrap_or(0);

            format!(
                "frame size behind window {} px (avg {mean:.1}, max {worst})",
                all.back().copied().unwrap_or(0)
            )
        };
        let gpu = match timings.gpu_micros {
            // The device has no timestamps (WebGL, some drivers), or none has been read yet.
            0 => "gpu draw n/a".to_owned(),
            micros => format!("gpu draw {:.2} ms", micros as f32 / 1000.0),
        };
        let usage = match (self.usage.cpu_percent, self.usage.resident_bytes) {
            (Some(cpu), Some(bytes)) => {
                format!("cpu {cpu:.0}% · mem {:.0} MB", bytes as f64 / 1_048_576.0)
            }
            (None, Some(bytes)) => format!("mem {:.0} MB", bytes as f64 / 1_048_576.0),
            _ => "cpu, mem: the system does not say".to_owned(),
        };

        let mut lines = vec![
            (headline, head),
            (avg_line, TEXT),
            (low_line, TEXT),
            (jitter_line, TEXT),
            (format!("built {built_now}/s · shown {shown_now}/s"), TEXT),
            (
                format!(
                    "ui build {:.2} ms · submit {:.2} · present {:.1}",
                    history.build_ms,
                    timings.submit_micros as f32 / 1000.0,
                    timings.present_micros as f32 / 1000.0
                ),
                TEXT,
            ),
            (self.ui_line(), TEXT),
            (held, TEXT),
            (latency, TEXT),
            (behind, TEXT),
            (gpu, TEXT),
            (usage, TEXT),
        ];

        if let Some(adapter) = &self.adapter {
            lines.push((adapter.clone(), DIM));
        }

        lines
    }
}

fn rect(rect: Rect, radii: CornerRadii, color: Color) -> Command {
    Command::Rect(RectCommand {
        rect,
        radii,
        fill: ShapeStyle::Color(color),
        border: Color::CLEAR,
        border_width: 0.0,
    })
}

/// One line of text in the monospace font at `origin`.
fn text_commands(
    fonts: &Fonts,
    text: &str,
    color: Color,
    origin: Point,
    scale: f32,
) -> Vec<Command> {
    let Some(font) = fonts.resolve(&Font::mono(TEXT_SIZE, Weight::Regular)) else {
        return Vec::new();
    };
    let library = fonts.library();
    let mut options = LayoutOptions::new(font, TEXT_SIZE);

    options.line_limit = Some(1);

    // Overlay numbers change every refresh, so skip the shared shaping memo to avoid accumulating
    // one-off strings across the lifetime of the app.
    let Some(layout) = library.layout_uncached(text, &options) else {
        return Vec::new();
    };

    GlyphRun::from_layout(
        library,
        &layout,
        FieldKind::Multi,
        TEXT_SIZE,
        color,
        origin,
        WIDTH,
        TextAlignment::Leading,
        scale,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_render::FrameTimings;

    fn overlay_with_frames(interval_micros: u64, count: u64) -> PerfOverlay {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);
        overlay.set_adapter(Some("Test GPU (Vulkan)".into()));

        for index in 0..count {
            let timings = FrameTimings {
                shown_at_micros: 10_000 + index * interval_micros,
                submit_micros: 150,
                present_micros: 4_200,
                gpu_micros: 0,
            };

            overlay.note_built(1, 0.0004, index as f64 * 0.0133);
            overlay.note_shown(1, index, timings, index as f64 * 0.0133);
        }

        overlay
    }

    #[test]
    fn the_lines_tell_the_rate_the_pacing_the_stages_and_what_is_not_known() {
        let overlay = overlay_with_frames(13_333, 100);
        let lines: Vec<String> = overlay
            .lines(1, 75.0, 99.0 * 0.0133)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        let all = lines.join("\n");

        assert!(all.contains("fps"), "{all}");
        assert!(all.contains("1% low 75 fps"), "{all}");
        assert!(all.contains("late 0"), "{all}");
        assert!(all.contains("ui build 0.40 ms"), "{all}");
        assert!(all.contains("present 4.2"), "{all}");
        assert!(all.contains("gpu draw n/a"), "{all}");
        assert!(all.contains("Test GPU (Vulkan)"), "{all}");
    }

    #[test]
    fn the_panel_is_a_plate_and_a_bar_for_each_frame_and_nothing_when_it_is_off() {
        let mut overlay = overlay_with_frames(13_333, 100);
        let commands = overlay.commands(1, None, 1.0, 75.0, 99.0 * 0.0133);
        // The plate, 99 bars, and the line of one refresh.
        let rects = commands
            .iter()
            .filter(|command| matches!(command, Command::Rect(_)))
            .count();

        assert_eq!(rects, 1 + 99 + 1);

        let mut off = overlay_with_frames(13_333, 10);

        off.toggle(1.0);

        assert!(off.commands(1, None, 1.0, 75.0, 1.0).is_empty());
    }

    #[test]
    fn the_text_of_the_panel_is_shaped_once_for_each_refresh_and_not_for_each_frame() {
        let mut overlay = overlay_with_frames(13_333, 10);

        overlay.commands(1, None, 1.0, 75.0, 0.1);

        assert_eq!(overlay.panel_text.len(), 1, "shaped for the first frame");

        overlay.commands(1, None, 1.0, 75.0, 0.11);

        assert_eq!(overlay.panel_text.len(), 1, "the next frame takes it");

        assert!(overlay.tick(1.0));

        assert!(overlay.panel_text.is_empty(), "a refresh shapes it again");
    }

    #[test]
    fn an_idle_window_with_no_active_intervals_reports_idle_and_na_instead_of_zero_fps() {
        let mut overlay = PerfOverlay::default();

        overlay.toggle(0.0);

        let lines: Vec<String> = overlay
            .lines(1, 75.0, 1.0)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        let all = lines.join("\n");

        assert!(all.contains("idle · screen 75 Hz"), "{all}");
        assert!(all.contains("avg n/a · med n/a · worst n/a"), "{all}");
        assert!(all.contains("1% low n/a · 0.1% low n/a"), "{all}");
    }
}
