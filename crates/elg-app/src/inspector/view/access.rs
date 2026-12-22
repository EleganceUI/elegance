//! Accessibility tab: live AccessKit snapshot tree of the inspected window showing node roles,
//! labels, values, focus state, and click-to-highlight bounds in the inspected window.

use super::super::model::{AccessRow, Model};
use elg_geometry::{Alignment, EdgeInsets};
use elg_paint::Color;
use elg_ui::{
    DecorationExt, EffectsExt, EventExt, Font, ForEach, HStack, IntoView, LazyVStack, Rectangle,
    ScrollView, Shape, Spacer, Text, ThemeColor, VStack, View, ViewExt, Weight,
};
use std::rc::Rc;

const ROLE_COLOR: Color = Color::new(0.20, 0.78, 0.50, 1.0);
const FOCUS_COLOR: Color = Color::new(0.32, 0.64, 1.0, 1.0);

pub(super) fn accessibility_tab(model: &Rc<Model>) -> View {
    let summary = {
        let model = model.clone();
        Text::new(move || {
            model.access_rows.with(|rows| {
                format!(
                    "{} accessibility nodes (click a node to highlight in window)",
                    rows.len()
                )
            })
        })
        .font(Font::platform(11.0, Weight::Regular))
        .foreground_style(ThemeColor::Secondary)
    };

    let list = {
        let scroll = model.access_scroll.clone();
        let rows = model.access_rows;
        let model = model.clone();

        ScrollView::new(
            LazyVStack::new(ForEach::new(
                rows,
                |row: &AccessRow| row.id as i64,
                move |row: &AccessRow| access_row(&model, row),
            ))
            .spacing(0),
        )
        .position(scroll)
    };

    let detail = {
        let model = model.clone();
        Text::new(move || {
            let Some(sel) = model.selected_access.get() else {
                return "Select an accessibility node to inspect its bounds and flags.".to_owned();
            };
            model.access_rows.with(|rows| {
                let Some(row) = rows.iter().find(|r| r.id == sel) else {
                    return String::new();
                };
                let mut flags = Vec::new();
                if row.focusable {
                    flags.push("focusable");
                }
                if row.focused {
                    flags.push("focused");
                }
                if row.disabled {
                    flags.push("disabled");
                }
                let flag_text = if flags.is_empty() {
                    "none".to_owned()
                } else {
                    flags.join(", ")
                };
                format!(
                    "{}  ·  bounds {:.1}, {:.1}  {:.1} × {:.1}  ·  flags: {}",
                    row.role,
                    row.bounds.x,
                    row.bounds.y,
                    row.bounds.width,
                    row.bounds.height,
                    flag_text
                )
            })
        })
        .font(Font::platform(11.0, Weight::Regular))
        .foreground_style(ThemeColor::Secondary)
        .line_limit(1)
        .into_view()
        .padding_with(|p| p.horizontal(8).vertical(5))
        .frame_with(|o| o.max_width(f32::INFINITY).alignment(Alignment::LEADING))
        .background_in(ThemeColor::Surface, Shape::rounded_rectangle(6.0))
    };

    VStack::new()
        .spacing(6)
        .child(summary)
        .child(
            list.into_view()
                .padding(4)
                .background_in(ThemeColor::Surface, Shape::rounded_rectangle(8.0))
                .frame_with(|o| o.max_width(f32::INFINITY).max_height(f32::INFINITY)),
        )
        .child(detail)
        .into_view()
        .frame_with(|o| o.max_width(f32::INFINITY).max_height(f32::INFINITY))
}

fn access_row(model: &Rc<Model>, row: &AccessRow) -> View {
    let id = row.id;
    let mut line = HStack::new().spacing(6).child(
        Text::new(row.role.clone())
            .font(Font::platform(10.0, Weight::Semibold))
            .foreground_style(ROLE_COLOR)
            .into_view()
            .padding_with(|p| p.horizontal(5).vertical(1))
            .background_in(ROLE_COLOR.with_opacity(0.14), Shape::rounded_rectangle(3.0)),
    );

    if !row.label.is_empty() {
        line = line.child(Text::new(row.label.clone()).line_limit(1));
    }

    if !row.value.is_empty() {
        line = line.child(
            Text::new(format!("= {}", row.value))
                .foreground_style(ThemeColor::Secondary)
                .line_limit(1),
        );
    }

    if row.focused {
        line = line.child(
            Text::new("focused")
                .font(Font::platform(10.0, Weight::Medium))
                .foreground_style(FOCUS_COLOR)
                .into_view()
                .padding_with(|p| p.horizontal(4).vertical(1))
                .background_in(
                    FOCUS_COLOR.with_opacity(0.18),
                    Shape::rounded_rectangle(3.0),
                ),
        );
    }

    let size = format!("{:.0} × {:.0}", row.bounds.width, row.bounds.height);
    let content = line
        .child(Spacer::new())
        .child(
            Text::new(size)
                .font(Font::platform(11.0, Weight::Regular))
                .foreground_style(ThemeColor::Tertiary),
        )
        .into_view()
        .padding_insets(EdgeInsets {
            top: 3.0,
            leading: 6.0 + 14.0 * row.depth as f32,
            bottom: 3.0,
            trailing: 6.0,
        });

    let marked = {
        let model = model.clone();
        Shape::rounded_rectangle(4.0)
            .fill(ROLE_COLOR)
            .opacity(move || {
                if model.selected_access.get() == Some(id) {
                    0.24
                } else {
                    0.0
                }
            })
    };

    let click = {
        let model = model.clone();
        move |_: &elg_ui::ClickEvent| model.select_access(Some(id))
    };

    content
        .background_view(marked)
        .content_shape(Rectangle)
        .on_click(click)
}
