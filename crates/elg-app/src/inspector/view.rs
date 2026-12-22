//! What the inspector window is made of: a bar with the title and Refresh, the tree of the window,
//! and what is known of the element that is selected.

use super::model::{Model, details_of, visible_rows};
use elg_geometry::EdgeInsets;
use elg_reactive::Computed;
use elg_ui::{
    Button, DecorationExt, EffectsExt, EventExt, Font, FontExt, ForEach, HStack, InspectRow,
    IntoView, LazyVStack, Rectangle, ScrollView, Shape, Spacer, Text, ThemeColor, VStack, View,
    ViewExt, Weight,
};
use std::rc::Rc;

/// The font of the inspector: small, as it is a tool.
fn small() -> Font {
    Font::platform(12.0, Weight::Regular)
}

pub(crate) fn view(model: &Rc<Model>) -> View {
    let model = model.clone();

    // Defer building the view (and its `Computed` nodes) until `Mount` lowers it inside a `Scope`,
    // so closing the inspector window disposes them and releases `Rc<Model>`.
    View::component(move || build_view(&model))
}

fn build_view(model: &Rc<Model>) -> View {
    let refresh = {
        let model = model.clone();

        Button::new("Refresh", move || model.refresh())
    };
    let pick = {
        let shown = model.clone();
        let model = model.clone();

        Button::new(
            Text::new(move || {
                if shown.picking.get() {
                    "Picking…".to_owned()
                } else {
                    "Pick".to_owned()
                }
            }),
            move || model.set_picking(!model.picking.peek()),
        )
    };
    let bar = HStack::new()
        .spacing(8)
        .child(
            Text::new(model.title.clone())
                .font(Font::platform(12.0, Weight::Semibold))
                .line_limit(1),
        )
        .child(Spacer::new())
        .child(pick)
        .child(refresh);
    let costs = {
        let model = model.clone();

        Text::new(move || {
            let stats = model.stats.get();

            format!(
                "{:.2} ms · {} views · {} cmds · {} glyphs · {} paths",
                stats.build_ms, stats.elements, stats.commands, stats.glyphs, stats.paths
            )
        })
        .foreground_style(ThemeColor::Secondary)
    };
    let passes = {
        let model = model.clone();

        Text::new(move || match model.stats.get().layers {
            0 => String::new(),
            1 => "1 offscreen pass".to_owned(),
            layers => format!("{layers} offscreen passes"),
        })
        .foreground_style(ThemeColor::Warning)
    };
    let shown = {
        let model = model.clone();

        Computed::new(move || {
            model.rows.with(|rows| {
                model
                    .collapsed
                    .with(|collapsed| visible_rows(rows, collapsed))
            })
        })
    };
    let tree = {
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
        .spacing(8)
        .child(bar)
        .child(costs)
        .child(passes)
        .child(
            tree.into_view()
                .padding(4)
                .background_in(ThemeColor::Surface, Shape::rounded_rectangle(8.0)),
        )
        .child(details(model))
        .into_view()
        .padding(12)
        .font(small())
}

/// A row of the tree: a mark that folds it, what it is, what it says, and its size.
fn tree_row(model: &Rc<Model>, row: &InspectRow) -> View {
    let id = row.id;
    let fold = {
        if row.children > 0 {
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
        }
    };
    let size = row.frame.map_or_else(String::new, |frame| {
        format!("{:.0} × {:.0}", frame.width, frame.height)
    });
    let content = HStack::new()
        .spacing(6)
        .child(fold.frame(12, 14))
        .child(Text::new(row.info.name.clone()).font(Font::platform(12.0, Weight::Semibold)))
        .child(
            Text::new(row.info.detail.clone())
                .line_limit(1)
                .foreground_style(ThemeColor::Secondary),
        )
        .child(Spacer::new())
        .child(Text::new(size).foreground_style(ThemeColor::Tertiary))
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
                    0.25
                } else {
                    0.0
                }
            })
    };
    let select = {
        let model = model.clone();

        move |_: &elg_ui::ClickEvent| model.select(Some(id))
    };

    // The mark is behind the padded row, as high as the row and as wide as the window.
    content
        .background_view(marked)
        .content_shape(Rectangle)
        .on_click(select)
}

/// What is known of the element that is selected, or what to do to select one.
fn details(model: &Rc<Model>) -> View {
    let lines = {
        let model = model.clone();

        Computed::new(move || {
            model
                .selected_row()
                .map(|row| {
                    details_of(&row)
                        .into_iter()
                        .enumerate()
                        .map(|(at, (name, value))| (at, name, value))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };
    let none = {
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

    VStack::new()
        .spacing(2)
        .child(none)
        .child(ForEach::new(
            lines,
            // By place: a name and a value that are the same as another's are not another key.
            |line: &(usize, String, String)| line.0 as i64,
            |line: &(usize, String, String)| {
                HStack::new()
                    .spacing(8)
                    .child(
                        Text::new(line.1.clone())
                            .foreground_style(ThemeColor::Secondary)
                            .into_view()
                            .frame(70, 14),
                    )
                    .child(Text::new(line.2.clone()))
            },
        ))
        .into_view()
        .padding(8)
        .background_in(ThemeColor::Surface, Shape::rounded_rectangle(8.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_geometry::{Point, ProposedSize, Size};
    use elg_reactive::flush_effects;
    use elg_ui::{
        AccessRole, EnvironmentValues, InspectedTree, Mount, TreeRef, build_accessibility_tree,
    };

    /// The texts and buttons that a screen reader reads in the window.
    fn labels(tree: &TreeRef, root: elg_ui::ElementId) -> Vec<String> {
        build_accessibility_tree(tree, root, "Inspector", Size::new(480.0, 720.0), None)
            .nodes
            .into_iter()
            .filter(|node| matches!(node.info.role, AccessRole::Label | AccessRole::Button))
            .map(|node| node.info.label)
            .collect()
    }

    fn lay_out(tree: &TreeRef, root: elg_ui::ElementId) {
        tree.place_settled(
            root,
            Point::default(),
            ProposedSize {
                width: Some(480.0),
                height: Some(720.0),
            },
        );
    }

    #[test]
    fn the_window_shows_the_rows_and_what_is_known_of_the_one_that_is_selected_and_folding_hides() {
        // The window that is inspected: a stack of two texts.
        let target = TreeRef::new();
        let shown = VStack::new()
            .child(Text::new("Hello"))
            .child(Text::new("World"))
            .into_view();
        let target_mount = Mount::new(&target, &shown, EnvironmentValues::new());

        lay_out(&target, target_mount.root());

        let model = Model::new("Notes", InspectedTree::new(&target, target_mount.root()));

        // The inspector window.
        let tool = TreeRef::new();
        let content = view(&model);
        let mount = Mount::new(&tool, &content, EnvironmentValues::new());

        lay_out(&tool, mount.root());

        let first = labels(&tool, mount.root());

        assert!(first.contains(&"Notes".to_owned()), "{first:?}");
        assert!(first.contains(&"Refresh".to_owned()), "{first:?}");
        assert!(first.contains(&"VStack".to_owned()), "{first:?}");
        assert!(first.contains(&"Hello".to_owned()), "{first:?}");
        assert!(first.contains(&"World".to_owned()), "{first:?}");
        assert!(
            first.contains(&"Select a view in the tree.".to_owned()),
            "{first:?}"
        );

        // Selecting a row tells of it.
        let rows = model.rows.get();

        model.select(Some(rows[1].id));
        flush_effects();
        lay_out(&tool, mount.root());

        let selected = labels(&tool, mount.root());

        assert!(selected.contains(&"frame".to_owned()), "{selected:?}");
        assert!(selected.contains(&"children".to_owned()), "{selected:?}");
        assert!(
            !selected.contains(&"Select a view in the tree.".to_owned()),
            "{selected:?}"
        );

        // Folding the stack hides what is inside it.
        model.toggle(rows[0].id);
        flush_effects();
        lay_out(&tool, mount.root());

        let folded = labels(&tool, mount.root());

        assert!(!folded.contains(&"World".to_owned()), "{folded:?}");
        assert!(folded.contains(&"VStack".to_owned()), "{folded:?}");
    }

    #[test]
    fn the_mark_of_the_selected_row_is_as_high_as_the_row_and_as_wide_as_the_tree() {
        let target = TreeRef::new();
        let shown = VStack::new()
            .child(Text::new("Hello"))
            .child(Text::new("World"))
            .into_view();
        let target_mount = Mount::new(&target, &shown, EnvironmentValues::new());

        lay_out(&target, target_mount.root());

        let model = Model::new("Notes", InspectedTree::new(&target, target_mount.root()));
        let tool = TreeRef::new();
        let content = view(&model);
        let mount = Mount::new(&tool, &content, EnvironmentValues::new());

        lay_out(&tool, mount.root());

        let rows = model.rows.get();

        model.select(Some(rows[1].id));
        flush_effects();
        lay_out(&tool, mount.root());

        // A row is a line of text and 3 points above and below it, whatever the font's line is; the
        // rows are in the scroll view.
        fn rects(commands: &[elg_render::display::Command], out: &mut Vec<elg_geometry::Rect>) {
            for command in commands {
                match command {
                    elg_render::display::Command::Rect(rect) => out.push(rect.rect),
                    elg_render::display::Command::Scroll(scroll) => rects(&scroll.children, out),
                    _ => {}
                }
            }
        }

        let mut found = Vec::new();

        rects(&tool.paint(mount.root(), 1.0).commands, &mut found);

        let marks: Vec<_> = found
            .into_iter()
            .filter(|rect| rect.width > 300.0 && rect.height < 100.0)
            .collect();

        assert!(
            marks.iter().any(|rect| rect.height >= 14.0),
            "no mark as high as a row: {marks:?}"
        );
    }

    #[test]
    fn every_row_is_there_again_after_the_window_was_made_small_and_large_quickly() {
        let target = TreeRef::new();
        let mut stack = VStack::new();

        for n in 0..40 {
            stack = stack.child(Text::new(format!("row {n}")));
        }

        let shown = stack.into_view();
        let target_mount = Mount::new(&target, &shown, EnvironmentValues::new());

        lay_out(&target, target_mount.root());

        let model = Model::new("Notes", InspectedTree::new(&target, target_mount.root()));
        let tool = TreeRef::new();
        let content = view(&model);
        let mount = Mount::new(&tool, &content, EnvironmentValues::new());

        // A frame as the app builds it: measured, placed and painted, with the effects of the turn.
        let frame_at = |width: f32, height: f32| {
            flush_effects();

            let _ = elg_ui::build_frame(
                &tool,
                mount.root(),
                Size::new(width, height),
                1.0,
                elg_paint::Color::WHITE,
            );

            flush_effects();
        };

        frame_at(480.0, 720.0);

        let at_first = labels(&tool, mount.root()).len();

        // A hand on the edge: down to a few rows and up again, many times, at sizes in between.
        for round in 0..60 {
            for step in 0..8 {
                let height = if step < 4 {
                    720.0 - step as f32 * 150.0
                } else {
                    120.0 + (step - 4) as f32 * 150.0
                };

                frame_at(480.0, height + (round % 5) as f32);
            }
        }

        frame_at(480.0, 720.0);

        let at_last = labels(&tool, mount.root()).len();

        assert_eq!(at_first, at_last, "rows went and did not come back");
    }

    #[test]
    fn at_any_size_the_rows_made_are_those_a_new_window_of_that_size_makes() {
        let target = TreeRef::new();
        let mut stack = VStack::new();

        for n in 0..30 {
            stack = stack.child(Text::new(format!("row {n}")));
        }

        let shown = stack.into_view();
        let target_mount = Mount::new(&target, &shown, EnvironmentValues::new());

        lay_out(&target, target_mount.root());

        let model = Model::new("Notes", InspectedTree::new(&target, target_mount.root()));
        let tool = TreeRef::new();
        let content = view(&model);
        let mount = Mount::new(&tool, &content, EnvironmentValues::new());

        let frame = |tree: &TreeRef, root: elg_ui::ElementId, height: f32| {
            flush_effects();

            let _ = elg_ui::build_frame(
                tree,
                root,
                Size::new(480.0, height),
                1.0,
                elg_paint::Color::WHITE,
            );

            flush_effects();
        };
        let rows_at = |height: f32| {
            let fresh_tree = TreeRef::new();
            let fresh_content = view(&model);
            let fresh = Mount::new(&fresh_tree, &fresh_content, EnvironmentValues::new());

            frame(&fresh_tree, fresh.root(), height);

            labels(&fresh_tree, fresh.root()).len()
        };

        // A sequence of sizes that a hand makes, which is not a pattern: a small generator.
        let mut seed = 12345_u64;
        let mut worst = None;

        for step in 0..400 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);

            let height = 100.0 + ((seed >> 33) % 700) as f32;

            frame(&tool, mount.root(), height);

            let made = labels(&tool, mount.root()).len();
            let expected = rows_at(height);

            // More are kept after a shrink, on purpose; fewer than a new window makes is rows that are missing.
            if made < expected && worst.is_none() {
                worst = Some((step, height, made, expected));
            }
        }

        assert_eq!(
            worst, None,
            "(step, height, rows made, rows a new window makes): rows are missing"
        );
    }
}
