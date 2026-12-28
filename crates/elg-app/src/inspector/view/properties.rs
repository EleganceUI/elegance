//! Properties sub-tab of the Inspector detail pane: structured key/value properties with inline
//! colour swatches for fills, strokes, text colours, and shadows.

use super::super::model::{Model, details_of};
use elg_geometry::Alignment;
use elg_paint::Color;
use elg_reactive::Computed;
use elg_ui::{
    Font, ForEach, HStack, IntoView, LayoutExt, ScrollView, Shape, Spacer, Text, ThemeColor,
    VStack, View, Weight,
};
use std::rc::Rc;

#[derive(Clone, PartialEq)]
struct PropertyLine {
    index: usize,
    name: String,
    value: String,
    swatch: Option<Color>,
}

pub(super) fn properties_panel(model: &Rc<Model>) -> View {
    let lines = {
        let model = model.clone();

        Computed::new(move || {
            model
                .selected_row()
                .map(|row| {
                    details_of(&row)
                        .into_iter()
                        .enumerate()
                        .map(|(index, (name, value))| {
                            let swatch = row
                                .info
                                .swatches
                                .iter()
                                .find(|(s_name, _)| *s_name == name)
                                .map(|(_, color)| *color);
                            PropertyLine {
                                index,
                                name,
                                value,
                                swatch,
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };

    let empty = {
        let model = model.clone();

        Text::new(move || {
            if model.selected_row().is_none() {
                "Select a view in the tree.".to_owned()
            } else {
                String::new()
            }
        })
        .foreground_style(ThemeColor::Secondary)
    };

    let body = VStack::new()
        .spacing(4)
        .child(empty)
        .child(ForEach::new(
            lines,
            |line: &PropertyLine| line.index as i64,
            |line: &PropertyLine| {
                let mut row = HStack::new().spacing(8).child(
                    Text::new(line.name.clone())
                        .foreground_style(ThemeColor::Secondary)
                        .into_view()
                        .frame_with(|o| o.width(88).alignment(Alignment::LEADING)),
                );

                if let Some(color) = line.swatch {
                    row = row.child(
                        Shape::rounded_rectangle(3.0)
                            .fill(color)
                            .stroke(ThemeColor::Outline, 1.0)
                            .into_view()
                            .frame(12, 12),
                    );
                }

                row.child(
                    Text::new(line.value.clone())
                        .font(Font::platform(12.0, Weight::Regular))
                        .line_limit(2),
                )
                .child(Spacer::new())
            },
        ))
        .child(Spacer::new())
        .into_view()
        .padding(10);

    ScrollView::new(body)
        .into_view()
        .frame_with(|o| o.max_width(f32::INFINITY).max_height(f32::INFINITY))
}
