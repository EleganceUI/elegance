//! Layout sub-tab of the Inspector detail pane: Firefox-DevTools-inspired visual Box Model
//! diagram, layout negotiation (`Proposed → Chosen`), transform readouts, and live overlay guide
//! checkboxes.

use super::super::model::Model;
use elg_geometry::{Alignment, CornerRadii, EdgeInsets, Rect};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{Binding, Computed};
use elg_ui::{
    Checkbox, Font, HStack, InspectRow, IntoView, LayoutExt, ScrollView, Separator, Spacer, Text,
    ThemeColor, VStack, View, Weight, ZStack, canvas,
};
use std::rc::Rc;

const PADDING_BG: Color = Color::new(0.46, 0.36, 0.72, 0.42);
const PADDING_STROKE: Color = Color::new(0.62, 0.50, 0.92, 0.90);
const BORDER_BG: Color = Color::new(0.28, 0.30, 0.35, 0.55);
const BORDER_STROKE: Color = Color::new(0.50, 0.54, 0.62, 0.85);
const CONTENT_BG: Color = Color::new(0.20, 0.52, 0.84, 0.52);
const CONTENT_STROKE: Color = Color::new(0.38, 0.70, 1.0, 0.95);

pub(super) fn layout_panel(model: &Rc<Model>) -> View {
    let selected = {
        let model = model.clone();
        Computed::new(move || model.selected_row())
    };

    let empty_hint = Text::new(move || {
        if selected.get().is_none() {
            "Select a view in the tree.".to_owned()
        } else {
            String::new()
        }
    })
    .foreground_style(ThemeColor::Secondary);

    let header = Text::new(move || match selected.get() {
        Some(row) if !row.info.detail.is_empty() => {
            format!("{} — {}", row.info.name, row.info.detail)
        }
        Some(row) => row.info.name,
        None => "Box Model".to_owned(),
    })
    .font(Font::platform(12.0, Weight::Semibold))
    .line_limit(1);

    let body = VStack::new()
        .spacing(10)
        .child(header)
        .child(empty_hint)
        .child(box_model_diagram(selected))
        .child(Separator::horizontal())
        .child(layout_metrics_section(selected))
        .child(Separator::horizontal())
        .child(overlay_toggles_section(model))
        .child(Spacer::new())
        .into_view()
        .padding(10);

    ScrollView::new(body)
        .into_view()
        .frame_with(|o| o.max_width(f32::INFINITY).max_height(f32::INFINITY))
}

/// Visual Box Model diagram modeled after Firefox DevTools: border rim, purple padding band with
/// edge values, and blue inner content box showing exact width × height.
fn box_model_diagram(selected: Computed<Option<InspectRow>>) -> View {
    let bg_canvas = canvas(move |ctx| {
        let size = ctx.size();
        let outer = Rect::new(0.0, 0.0, size.width, size.height);
        ctx.draw_rect(
            outer,
            CornerRadii::all(4.0),
            ShapeStyle::Color(BORDER_BG),
            BORDER_STROKE,
            1.0,
        );

        let pad_rect = Rect::new(
            14.0,
            16.0,
            (size.width - 28.0).max(0.0),
            (size.height - 32.0).max(0.0),
        );
        ctx.draw_rect(
            pad_rect,
            CornerRadii::all(3.0),
            ShapeStyle::Color(PADDING_BG),
            PADDING_STROKE,
            1.0,
        );

        let content_rect = Rect::new(
            48.0,
            40.0,
            (size.width - 96.0).max(0.0),
            (size.height - 80.0).max(0.0),
        );
        ctx.draw_rect(
            content_rect,
            CornerRadii::all(2.0),
            ShapeStyle::Color(CONTENT_BG),
            CONTENT_STROKE,
            1.0,
        );
    })
    .frame_with(|o| o.width(248).height(126));

    let border_label = Text::new(move || {
        let bw = selected
            .get()
            .and_then(|r| r.info.metrics.border_width)
            .unwrap_or(0.0);
        format!("border {:.0}", bw)
    })
    .font(Font::platform(10.0, Weight::Regular))
    .foreground_style(ThemeColor::Secondary);

    let pad_top = Text::new(move || format_edge(padding_of(&selected).top))
        .font(Font::platform(10.0, Weight::Medium));
    let pad_bottom = Text::new(move || format_edge(padding_of(&selected).bottom))
        .font(Font::platform(10.0, Weight::Medium));
    let pad_leading = Text::new(move || format_edge(padding_of(&selected).leading))
        .font(Font::platform(10.0, Weight::Medium));
    let pad_trailing = Text::new(move || format_edge(padding_of(&selected).trailing))
        .font(Font::platform(10.0, Weight::Medium));

    let content_size = Text::new(move || match selected.get().and_then(|r| r.frame) {
        Some(frame) => {
            let p = padding_of(&selected);
            let w = (frame.width - p.leading - p.trailing).max(0.0);
            let h = (frame.height - p.top - p.bottom).max(0.0);
            format!("{:.1} × {:.1}", w, h)
        }
        None => "— × —".to_owned(),
    })
    .font(Font::platform(11.0, Weight::Semibold));

    let labels = VStack::new()
        .spacing(0)
        .child(
            HStack::new()
                .child(border_label)
                .child(Spacer::new())
                .child(
                    Text::new("padding")
                        .font(Font::platform(10.0, Weight::Regular))
                        .foreground_style(ThemeColor::Secondary),
                )
                .into_view()
                .padding_with(|p| p.horizontal(8).top(1)),
        )
        .child(pad_top.into_view().frame_with(|o| o.height(20)))
        .child(
            HStack::new()
                .child(pad_leading.into_view().frame_with(|o| o.width(48)))
                .child(
                    content_size
                        .into_view()
                        .frame_with(|o| o.max_width(f32::INFINITY).height(44)),
                )
                .child(pad_trailing.into_view().frame_with(|o| o.width(48))),
        )
        .child(pad_bottom.into_view().frame_with(|o| o.height(20)))
        .child(Spacer::new())
        .into_view()
        .frame_with(|o| o.width(248).height(126));

    ZStack::new()
        .child(bg_canvas)
        .child(labels)
        .into_view()
        .frame_with(|o| o.max_width(f32::INFINITY).alignment(Alignment::CENTER))
}

fn padding_of(selected: &Computed<Option<InspectRow>>) -> EdgeInsets {
    selected
        .get()
        .and_then(|row| row.info.metrics.padding)
        .unwrap_or_default()
}

fn format_edge(value: f32) -> String {
    if value.abs() < 0.05 {
        "0".to_owned()
    } else if (value - value.round()).abs() < 0.05 {
        format!("{:.0}", value)
    } else {
        format!("{:.1}", value)
    }
}

/// Structured layout negotiation & transform metrics for the selected element.
fn layout_metrics_section(selected: Computed<Option<InspectRow>>) -> View {
    fn kv(key: &'static str, value: impl Fn() -> String + 'static) -> View {
        HStack::new()
            .spacing(8)
            .child(
                Text::new(key)
                    .foreground_style(ThemeColor::Secondary)
                    .into_view()
                    .frame_with(|o| o.width(74).alignment(Alignment::LEADING)),
            )
            .child(Text::new(value).line_limit(1))
            .child(Spacer::new())
            .into_view()
    }

    let frame_row = kv("frame", move || match selected.get() {
        Some(row) => row.frame.map_or_else(
            || "not placed".to_owned(),
            |f| format!("{:.1}, {:.1}  {:.1} × {:.1}", f.x, f.y, f.width, f.height),
        ),
        None => "—".to_owned(),
    });

    let target_row = kv("target", move || match selected.get() {
        Some(row) => match (row.frame, row.target_frame) {
            (Some(f), Some(t))
                if (f.x - t.x).abs() > 0.5
                    || (f.y - t.y).abs() > 0.5
                    || (f.width - t.width).abs() > 0.5
                    || (f.height - t.height).abs() > 0.5 =>
            {
                format!("{:.1}, {:.1}  {:.1} × {:.1}", t.x, t.y, t.width, t.height)
            }
            (_, Some(_)) => "settled".to_owned(),
            _ => "—".to_owned(),
        },
        None => "—".to_owned(),
    });

    let proposed_row = kv("proposed", move || {
        match selected.get().and_then(|r| r.proposal) {
            Some(p) => {
                let side =
                    |v: Option<f32>| v.map_or_else(|| "none".to_owned(), |v| format!("{v:.1}"));
                format!("{} × {}", side(p.width), side(p.height))
            }
            None => "—".to_owned(),
        }
    });

    let children_row = kv("children", move || match selected.get() {
        Some(row) => row.children.to_string(),
        None => "—".to_owned(),
    });

    let transform_row = kv("transform", move || {
        let Some(row) = selected.get() else {
            return "—".to_owned();
        };
        let m = row.info.metrics;
        let mut parts = Vec::new();
        if let Some(off) = m.offset {
            parts.push(format!("offset ({:.1}, {:.1})", off.x, off.y));
        }
        if let Some((sx, sy)) = m.scale {
            parts.push(format!("scale ({sx:.2}, {sy:.2})"));
        }
        if let Some(deg) = m.rotation_deg {
            parts.push(format!("rot {deg:.1}°"));
        }
        if let Some(op) = m.opacity {
            parts.push(format!("opacity {op:.2}"));
        }
        if parts.is_empty() {
            "identity".to_owned()
        } else {
            parts.join(" · ")
        }
    });

    VStack::new()
        .spacing(4)
        .child(
            Text::new("Layout Negotiation")
                .font(Font::platform(11.0, Weight::Semibold))
                .foreground_style(ThemeColor::Secondary),
        )
        .child(frame_row)
        .child(target_row)
        .child(proposed_row)
        .child(children_row)
        .child(transform_row)
        .into_view()
}

/// Overlay Display Settings checkboxes drawn live over the inspected window.
fn overlay_toggles_section(model: &Rc<Model>) -> View {
    let toggle = |label: &'static str,
                  get: fn(super::super::model::OverlayOptions) -> bool,
                  set: fn(&mut super::super::model::OverlayOptions, bool)| {
        let m_get = model.clone();
        let m_set = model.clone();
        let binding = Binding::new(
            move || get(m_get.overlay_opts.get()),
            move |value| m_set.update_overlay(|opts| set(opts, value)),
        );
        Checkbox::new(label, binding)
    };

    VStack::new()
        .spacing(6)
        .child(
            Text::new("Overlay Guides")
                .font(Font::platform(11.0, Weight::Semibold))
                .foreground_style(ThemeColor::Secondary),
        )
        .child(toggle(
            "Box model highlight",
            |o| o.box_model,
            |o, v| o.box_model = v,
        ))
        .child(toggle(
            "Stack spacing guides",
            |o| o.stack_guides,
            |o, v| o.stack_guides = v,
        ))
        .child(toggle(
            "Grid track outlines",
            |o| o.grid_guides,
            |o, v| o.grid_guides = v,
        ))
        .child(toggle(
            "Clip & scroll bounds",
            |o| o.clip_bounds,
            |o, v| o.clip_bounds = v,
        ))
        .child(toggle(
            "Show damage tracking",
            |o| o.damage_flash,
            |o, v| o.damage_flash = v,
        ))
        .into_view()
}
