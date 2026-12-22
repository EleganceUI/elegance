//! Left pane of the Inspector tab: live search field, category filter pills, virtualized element
//! tree with inline badges and bidirectional hover highlights, and bottom breadcrumb bar.

use super::super::model::{Model, TreeFilter, filtered_visible_rows};
use elg_geometry::{Alignment, EdgeInsets};
use elg_paint::Color;
use elg_reactive::Computed;
use elg_ui::{
    DecorationExt, EffectsExt, EventExt, Font, ForEach, HStack, InspectBadges, InspectRow,
    IntoView, LazyVStack, Rectangle, ScrollView, Shape, Spacer, Text, TextField, ThemeColor,
    VStack, View, ViewExt, Weight,
};
use std::rc::Rc;

/// Builds the element tree pane: search + filter bar, virtualized tree list, and breadcrumb bar.
pub(super) fn tree_pane(model: &Rc<Model>) -> View {
    let search_bar = {
        let m = model.clone();
        HStack::new()
            .spacing(6)
            .child(
                TextField::new("Search views, text, properties…", model.search)
                    .into_view()
                    .frame_with(|o| o.max_width(f32::INFINITY)),
            )
            .child(
                Text::new(move || {
                    if m.search.get().is_empty() {
                        String::new()
                    } else {
                        "✕".to_owned()
                    }
                })
                .foreground_style(ThemeColor::Secondary)
                .into_view()
                .padding_with(|p| p.horizontal(4).vertical(2))
                .content_shape(Rectangle)
                .on_click({
                    let m = model.clone();
                    move |_| m.search.set(String::new())
                }),
            )
    };

    let mut pills = HStack::new().spacing(4);
    for filter in TreeFilter::ALL {
        pills = pills.child(filter_pill(model, filter));
    }
    pills = pills.child(Spacer::new());

    let shown = {
        let model = model.clone();

        Computed::new(move || {
            let query = model.search.get();
            let filter = model.filter.get();
            model.rows.with(|rows| {
                model
                    .collapsed
                    .with(|collapsed| filtered_visible_rows(rows, collapsed, &query, filter))
            })
        })
    };

    let list = {
        let scroll = model.scroll.clone();
        let model = model.clone();

        ScrollView::new(
            LazyVStack::new(ForEach::new(
                shown,
                |row: &InspectRow| row.key,
                move |row: &InspectRow| tree_row(&model, row),
            ))
            .spacing(0),
        )
        .position(scroll)
    };

    VStack::new()
        .spacing(6)
        .child(search_bar)
        .child(pills)
        .child(
            list.into_view()
                .padding(4)
                .background_in(ThemeColor::Surface, Shape::rounded_rectangle(8.0))
                .frame_with(|o| o.max_width(f32::INFINITY).max_height(f32::INFINITY)),
        )
        .child(breadcrumbs_bar(model))
        .into_view()
        .frame_with(|o| {
            o.min_width(220)
                .ideal_width(480)
                .max_width(f32::INFINITY)
                .max_height(f32::INFINITY)
        })
}

fn filter_pill(model: &Rc<Model>, filter: TreeFilter) -> View {
    let active_bg = {
        let model = model.clone();
        Shape::rounded_rectangle(4.0)
            .fill(ThemeColor::Accent)
            .opacity(move || {
                if model.filter.get() == filter {
                    0.26
                } else {
                    0.07
                }
            })
    };
    let select = {
        let model = model.clone();
        move |_: &elg_ui::ClickEvent| model.set_filter(filter)
    };

    Text::new(filter.label())
        .font(Font::platform(11.0, Weight::Medium))
        .into_view()
        .padding_with(|p| p.horizontal(6).vertical(2))
        .background_view(active_bg)
        .content_shape(Rectangle)
        .on_click(select)
}

/// A single row in the element tree: disclosure arrow, view name, detail snippet, inline badges,
/// and rendered dimensions. Hovering highlights the element in the inspected window.
fn tree_row(model: &Rc<Model>, row: &InspectRow) -> View {
    let id = row.id;
    let fold = if row.children > 0 {
        let shown = model.clone();
        let model = model.clone();

        Text::new(move || {
            if shown.is_collapsed(id) {
                "▸".to_owned()
            } else {
                "▾".to_owned()
            }
        })
        .into_view()
        .on_click(move |_| model.toggle(id))
    } else {
        Text::new(" ").into_view()
    };

    let size = row.frame.map_or_else(String::new, |frame| {
        format!("{:.0} × {:.0}", frame.width, frame.height)
    });

    let mut line = HStack::new()
        .spacing(5)
        .child(fold.frame(12, 14))
        .child(Text::new(row.info.name.clone()).font(Font::platform(12.0, Weight::Semibold)));

    if !row.info.detail.is_empty() {
        line = line.child(
            Text::new(row.info.detail.clone())
                .line_limit(1)
                .foreground_style(ThemeColor::Secondary),
        );
    }

    for (label, color) in badge_tags(row.info.badges) {
        line = line.child(badge_chip(label, color));
    }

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
            leading: 6.0 + 12.0 * row.depth as f32,
            bottom: 3.0,
            trailing: 6.0,
        });

    let marked = {
        let model = model.clone();

        Shape::rounded_rectangle(4.0)
            .fill(ThemeColor::Accent)
            .opacity(move || {
                if model.selected.get() == Some(id) {
                    0.28
                } else if model.hovered.get() == Some(id) {
                    0.12
                } else {
                    0.0
                }
            })
    };

    let select = {
        let model = model.clone();
        move |_: &elg_ui::ClickEvent| model.select(Some(id))
    };
    let hover = {
        let model = model.clone();
        move |inside: bool| {
            if inside {
                model.hover(Some(id));
            } else if model.hovered.peek() == Some(id) {
                model.hover(None);
            }
        }
    };

    content
        .background_view(marked)
        .content_shape(Rectangle)
        .on_hover_change(hover)
        .on_click(select)
}

fn badge_tags(b: InspectBadges) -> Vec<(&'static str, Color)> {
    let mut tags = Vec::new();
    if b.stack {
        tags.push(("stack", Color::new(0.86, 0.36, 0.62, 1.0)));
    }
    if b.grid {
        tags.push(("grid", Color::new(0.62, 0.42, 0.96, 1.0)));
    }
    if b.scroll {
        tags.push(("scroll", Color::new(0.16, 0.72, 0.82, 1.0)));
    }
    if b.clip && !b.scroll {
        tags.push(("clip", Color::new(0.20, 0.68, 0.72, 1.0)));
    }
    if b.layer {
        tags.push(("layer", Color::new(0.92, 0.64, 0.18, 1.0)));
    }
    if b.interactive {
        tags.push(("event", Color::new(0.32, 0.62, 0.98, 1.0)));
    }
    if b.animating {
        tags.push(("anim", Color::new(0.24, 0.78, 0.48, 1.0)));
    }
    if b.leaving {
        tags.push(("leaving", Color::new(0.92, 0.34, 0.34, 1.0)));
    }
    tags
}

fn badge_chip(label: &'static str, color: Color) -> View {
    Text::new(label)
        .font(Font::platform(10.0, Weight::Medium))
        .foreground_style(color)
        .into_view()
        .padding_with(|p| p.horizontal(4).vertical(1))
        .background_in(color.with_opacity(0.16), Shape::rounded_rectangle(3.0))
}

/// Clickable ancestor breadcrumb trail at the bottom of the tree pane (`VStack › HStack › Text`).
fn breadcrumbs_bar(model: &Rc<Model>) -> View {
    let crumbs = {
        let model = model.clone();
        Computed::new(move || {
            model
                .breadcrumbs()
                .into_iter()
                .enumerate()
                .collect::<Vec<_>>()
        })
    };

    let items = {
        let model = model.clone();
        HStack::new()
            .spacing(4)
            .child(ForEach::new(
                crumbs,
                |(idx, _): &(usize, (elg_ui::ElementId, String))| *idx as i64,
                move |(idx, (id, name)): &(usize, (elg_ui::ElementId, String))| {
                    let id = *id;
                    let click = {
                        let model = model.clone();
                        move |_: &elg_ui::ClickEvent| {
                            model.reveal(id);
                            model.select(Some(id));
                        }
                    };
                    let mut row = HStack::new().spacing(4);
                    if *idx > 0 {
                        row = row.child(Text::new("›").foreground_style(ThemeColor::Tertiary));
                    }
                    row.child(
                        Text::new(name.clone())
                            .font(Font::platform(11.0, Weight::Medium))
                            .foreground_style(ThemeColor::Secondary)
                            .into_view()
                            .padding_with(|p| p.horizontal(3).vertical(1))
                            .content_shape(Rectangle)
                            .on_click(click),
                    )
                },
            ))
            .child(Spacer::new())
    };

    items
        .into_view()
        .padding_with(|p| p.horizontal(8).vertical(4))
        .frame_with(|o| o.min_height(22).alignment(Alignment::LEADING))
        .background_in(ThemeColor::Surface, Shape::rounded_rectangle(6.0))
}
