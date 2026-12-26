//! Performance tab: live F7 telemetry for the inspected window — frame-time bar chart with
//! refresh-rate budget line, pacing/jitter/1% lows, stage timings (UI build, held, submit, GPU,
//! present, event-to-present latency), scene cost, and process CPU/RAM with Pause and Clear.

use super::super::model::Model;
use elg_geometry::{Alignment, CornerRadii, HorizontalAlignment, Rect, VerticalAlignment};
use elg_paint::Color;
use elg_reactive::Binding;
use elg_ui::{
    Button, Checkbox, DecorationExt, Font, HStack, IntoView, ScrollView, Shape, Spacer, Text,
    ThemeColor, VStack, View, ViewExt, Weight, canvas,
};
use std::rc::Rc;

const BAR_OK: Color = Color::new(0.24, 0.78, 0.46, 0.92);
const BAR_WARN: Color = Color::new(0.95, 0.72, 0.18, 0.94);
const BAR_LATE: Color = Color::new(0.94, 0.32, 0.32, 0.96);
const BUDGET_LINE: Color = Color::new(0.45, 0.72, 1.0, 0.70);
const GRAPH_BG: Color = Color::new(0.08, 0.09, 0.12, 0.85);

pub(super) fn performance_tab(model: &Rc<Model>) -> View {
    let pause_btn = {
        let shown = model.clone();
        let act = model.clone();
        Button::new(
            Text::new(move || {
                if shown.perf_paused.get() {
                    "Resume".to_owned()
                } else {
                    "Pause".to_owned()
                }
            }),
            move || act.toggle_perf_paused(),
        )
    };
    let clear_btn = {
        let act = model.clone();
        Button::new("Clear", move || act.request_clear_perf())
    };
    let damage_toggle = {
        let m_get = model.clone();
        let m_set = model.clone();
        let binding = Binding::new(
            move || m_get.overlay_opts.get().damage_flash,
            move |value| m_set.update_overlay(|opts| opts.damage_flash = value),
        );
        Checkbox::new("Damage tracking", binding)
    };
    let adapter_line = {
        let model = model.clone();
        Text::new(move || {
            model
                .perf
                .with(|p| p.adapter.clone().unwrap_or_else(|| "GPU: —".to_owned()))
        })
        .font(Font::platform(11.0, Weight::Regular))
        .foreground_style(ThemeColor::Secondary)
        .line_limit(1)
    };
    let sys_line = {
        let model = model.clone();
        Text::new(move || {
            model.perf.with(|p| {
                let cpu = p
                    .cpu_pct
                    .map_or_else(|| "CPU —".to_owned(), |c| format!("CPU {c:.1}%"));
                let ram = p.resident_bytes.map_or_else(
                    || "RAM —".to_owned(),
                    |b| format!("RAM {:.1} MB", b as f64 / (1024.0 * 1024.0)),
                );
                format!("{cpu}  ·  {ram}")
            })
        })
        .font(Font::platform(11.0, Weight::Semibold))
    };

    let toolbar = HStack::new()
        .spacing(8)
        .child(pause_btn)
        .child(clear_btn)
        .child(damage_toggle)
        .child(adapter_line)
        .child(Spacer::new())
        .child(sys_line);

    let graph_header = {
        let model = model.clone();
        HStack::new()
            .spacing(8)
            .child(
                Text::new("Frame Intervals")
                    .font(Font::platform(11.0, Weight::Semibold))
                    .foreground_style(ThemeColor::Secondary),
            )
            .child(Spacer::new())
            .child(
                Text::new(move || {
                    model.perf.with(|p| {
                        let budget = 1000.0 / p.refresh_hz.max(1.0);
                        if p.active && p.active_fps > 0.0 {
                            format!(
                                "{:.0} fps · {} shown/s · {} built/s · target {:.1} ms ({:.0} Hz)",
                                p.active_fps, p.shown_fps, p.built_fps, budget, p.refresh_hz
                            )
                        } else if p.shown_fps == 0 && p.built_fps == 0 {
                            format!("idle · target {:.1} ms ({:.0} Hz)", budget, p.refresh_hz)
                        } else {
                            format!(
                                "idle ({} shown/s · {} built/s) · target {:.1} ms ({:.0} Hz)",
                                p.shown_fps, p.built_fps, budget, p.refresh_hz
                            )
                        }
                    })
                })
                .font(Font::platform(11.0, Weight::Regular))
                .foreground_style(ThemeColor::Secondary),
            )
    };

    let graph = frame_time_graph(model);

    let cards = HStack::new()
        .alignment(VerticalAlignment::Top)
        .spacing(8)
        .child(pacing_card(model))
        .child(stages_card(model))
        .child(scene_card(model));

    let body = VStack::new()
        .spacing(10)
        .child(toolbar)
        .child(
            VStack::new()
                .spacing(6)
                .child(graph_header)
                .child(graph)
                .into_view()
                .padding(10)
                .background_in(ThemeColor::Surface, Shape::rounded_rectangle(8.0)),
        )
        .child(cards)
        .child(Spacer::new())
        .into_view()
        .padding(4);

    ScrollView::new(body)
        .into_view()
        .frame_with(|o| o.max_width(f32::INFINITY).max_height(f32::INFINITY))
}

fn frame_time_graph(model: &Rc<Model>) -> View {
    let model = model.clone();
    canvas(move |ctx| {
        let size = ctx.size();
        ctx.fill_rounded_rect(
            Rect::new(0.0, 0.0, size.width, size.height),
            CornerRadii::all(6.0),
            GRAPH_BG,
        );

        let (bars, refresh_hz, late_ms) = model.perf.with(|p| {
            (
                p.bars.clone(),
                p.refresh_hz.max(1.0),
                p.late_threshold_ms.max(1.0),
            )
        });
        let budget_ms = 1000.0 / refresh_hz;
        let peak_ms = bars
            .iter()
            .copied()
            .fold(budget_ms * 2.2, f32::max)
            .clamp(budget_ms * 2.0, 120.0);

        // Draw horizontal target frame-budget line.
        let budget_y =
            size.height - (budget_ms / peak_ms).clamp(0.0, 1.0) * (size.height - 8.0) - 4.0;
        ctx.fill_rect(
            Rect::new(4.0, budget_y, (size.width - 8.0).max(0.0), 1.0),
            BUDGET_LINE,
        );

        if bars.is_empty() {
            return;
        }

        let inner_w = (size.width - 8.0).max(1.0);
        let inner_h = (size.height - 8.0).max(1.0);
        let slots = bars.len().max(60) as f32;
        let step = inner_w / slots;
        let bar_w = (step - 1.0).max(1.0);
        let start_x = 4.0 + (slots - bars.len() as f32) * step;

        for (i, &ms) in bars.iter().enumerate() {
            let h = ((ms / peak_ms).clamp(0.02, 1.0) * inner_h).max(2.0);
            let x = start_x + i as f32 * step;
            let y = size.height - 4.0 - h;
            let color = match crate::perf_overlay::classify_frame(ms, budget_ms, late_ms) {
                crate::perf_overlay::FrameSeverity::Late => BAR_LATE,
                crate::perf_overlay::FrameSeverity::Warn => BAR_WARN,
                crate::perf_overlay::FrameSeverity::Good => BAR_OK,
            };
            ctx.fill_rect(Rect::new(x, y, bar_w, h), color);
        }
    })
    .frame_with(|o| o.max_width(f32::INFINITY).height(110))
}

fn pacing_card(model: &Rc<Model>) -> View {
    card(
        "Frame Pacing",
        vec![
            metric_row("active fps", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| {
                        if p.sample_count == 0 {
                            "—".to_owned()
                        } else {
                            format!("{:.0} fps", p.active_fps)
                        }
                    })
                })
            }),
            metric_row("last", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| {
                        if p.sample_count == 0 {
                            "—".to_owned()
                        } else {
                            format!("{:.2} ms", p.last_ms)
                        }
                    })
                })
            }),
            metric_row("avg / med", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| {
                        if p.sample_count == 0 {
                            "—".to_owned()
                        } else {
                            format!("{:.2} / {:.2} ms", p.mean_ms, p.median_ms)
                        }
                    })
                })
            }),
            metric_row("worst", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| {
                        if p.sample_count == 0 {
                            "—".to_owned()
                        } else {
                            format!("{:.2} ms", p.worst_ms)
                        }
                    })
                })
            }),
            metric_row("1% / 0.1% low", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| {
                        if p.sample_count == 0 {
                            "—".to_owned()
                        } else {
                            format!("{:.0} / {:.0} fps", p.low_1_fps, p.low_01_fps)
                        }
                    })
                })
            }),
            metric_row("jitter", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| {
                        if p.sample_count == 0 {
                            "—".to_owned()
                        } else {
                            format!("±{:.2} ms", p.jitter_ms)
                        }
                    })
                })
            }),
            metric_row("late frames", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| {
                        if p.sample_count == 0 {
                            "—".to_owned()
                        } else {
                            format!("{} (>{:.1} ms)", p.late_count, p.late_threshold_ms)
                        }
                    })
                })
            }),
        ],
    )
}

fn stages_card(model: &Rc<Model>) -> View {
    card(
        "Frame Stages",
        vec![
            metric_row("UI build", {
                let m = model.clone();
                Box::new(move || m.perf.with(|p| format!("{:.2} ms", p.build_ms)))
            }),
            metric_row("submit", {
                let m = model.clone();
                Box::new(move || m.perf.with(|p| format!("{:.2} ms", p.submit_ms)))
            }),
            metric_row("GPU draw", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| {
                        p.gpu_ms
                            .map_or_else(|| "n/a".to_owned(), |ms| format!("{ms:.2} ms"))
                    })
                })
            }),
            metric_row("present", {
                let m = model.clone();
                Box::new(move || m.perf.with(|p| format!("{:.2} ms", p.present_ms)))
            }),
            metric_row("UI busy / wait", {
                let m = model.clone();
                Box::new(move || {
                    m.perf
                        .with(|p| format!("{:.0}% / {:.0}%", p.ui_busy_pct, p.ui_wait_pct))
                })
            }),
            metric_row("event → show", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| match p.latency_ms {
                        Some((last, avg, worst)) => format!("{last:.1} / {avg:.1} / {worst:.1} ms"),
                        None => "—".to_owned(),
                    })
                })
            }),
            metric_row("held", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| match p.held_ms {
                        Some((last, avg, worst)) => format!("{last:.1} / {avg:.1} / {worst:.1} ms"),
                        None => "—".to_owned(),
                    })
                })
            }),
            metric_row("resize lag", {
                let m = model.clone();
                Box::new(move || {
                    m.perf.with(|p| match p.behind_px {
                        Some((last, avg, worst)) => format!("{last} / {avg:.1} / {worst} px"),
                        None => "—".to_owned(),
                    })
                })
            }),
        ],
    )
}

fn scene_card(model: &Rc<Model>) -> View {
    card(
        "Scene Cost",
        vec![
            metric_row("views", {
                let m = model.clone();
                Box::new(move || m.stats.get().elements.to_string())
            }),
            metric_row("commands", {
                let m = model.clone();
                Box::new(move || m.stats.get().commands.to_string())
            }),
            metric_row("glyphs", {
                let m = model.clone();
                Box::new(move || m.stats.get().glyphs.to_string())
            }),
            metric_row("paths", {
                let m = model.clone();
                Box::new(move || m.stats.get().paths.to_string())
            }),
            metric_row("offscreen", {
                let m = model.clone();
                Box::new(move || {
                    let layers = m.stats.get().layers;
                    if layers == 0 {
                        "0 passes".to_owned()
                    } else if layers == 1 {
                        "1 pass".to_owned()
                    } else {
                        format!("{layers} passes")
                    }
                })
            }),
            metric_row("damage", {
                let m = model.clone();
                Box::new(move || {
                    if !m.overlay_opts.get().damage_flash {
                        return "off".to_owned();
                    }
                    let summary = m.damage_summary.get();
                    if summary.rects == 0 {
                        "idle".to_owned()
                    } else if summary.full {
                        "full (100%)".to_owned()
                    } else if summary.rects == 1 {
                        format!("1 rect ({:.1}%)", summary.area_pct)
                    } else {
                        format!("{} rects ({:.1}%)", summary.rects, summary.area_pct)
                    }
                })
            }),
        ],
    )
}

fn card(title: &'static str, rows: Vec<View>) -> View {
    let mut stack = VStack::new()
        .alignment(HorizontalAlignment::Leading)
        .spacing(5)
        .child(
            Text::new(title)
                .font(Font::platform(11.0, Weight::Semibold))
                .foreground_style(ThemeColor::Secondary),
        );
    for row in rows {
        stack = stack.child(row);
    }
    stack
        .child(Spacer::new())
        .into_view()
        .padding(10)
        .frame_with(|o| o.max_width(f32::INFINITY).alignment(Alignment::TOP_LEADING))
        .background_in(ThemeColor::Surface, Shape::rounded_rectangle(8.0))
}

fn metric_row(label: &'static str, value: Box<dyn Fn() -> String + 'static>) -> View {
    HStack::new()
        .spacing(6)
        .child(
            Text::new(label)
                .font(Font::platform(11.0, Weight::Regular))
                .foreground_style(ThemeColor::Secondary)
                .into_view()
                .frame_with(|o| o.width(86).alignment(Alignment::LEADING)),
        )
        .child(
            Text::new(value)
                .font(Font::platform(11.0, Weight::Medium))
                .line_limit(1),
        )
        .child(Spacer::new())
        .into_view()
}
