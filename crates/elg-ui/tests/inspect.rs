//! What a tool that shows a tree reads of it: the rows, where they are, and what is at a point.

mod common;

use common::Window;
use elg_geometry::Point;
use elg_paint::Color;
use elg_ui::{
    Button, DecorationExt, EffectsExt, InspectedTree, IntoView, Rectangle, ShapeExt, Spacer, Text,
    VStack, ViewExt,
};

fn tree_of(window: &Window) -> InspectedTree {
    InspectedTree::new(&window.tree, window.root)
}

#[test]
fn the_rows_are_read_an_element_before_what_is_in_it_with_their_depth_and_the_names_of_their_views()
{
    let window = Window::fill(
        VStack::new()
            .child(Text::new("Hello"))
            .child(VStack::new().child(Text::new("Inner"))),
    );
    let rows = tree_of(&window).rows();
    let described: Vec<(usize, usize, &str, &str)> = rows
        .iter()
        .map(|row| {
            (
                row.depth,
                row.children,
                row.info.name.as_str(),
                row.info.detail.as_str(),
            )
        })
        .collect();

    assert_eq!(
        described,
        [
            (0, 2, "VStack", ""),
            (1, 0, "Text", "Hello"),
            (1, 1, "VStack", ""),
            (2, 0, "Text", "Inner"),
        ]
    );

    // Each has a number that is its own, and a frame, and what its layout was asked.
    let keys: std::collections::HashSet<u64> = rows.iter().map(|row| row.key).collect();

    assert_eq!(keys.len(), rows.len());
    assert!(rows.iter().all(|row| row.frame.is_some()));
    assert!(rows[0].proposal.is_some());
}

#[test]
fn a_text_that_is_long_or_has_more_lines_has_a_detail_of_one_short_line() {
    let long = "ü".repeat(200);
    let window = Window::fill(
        VStack::new()
            .child(Text::new(long))
            .child(Text::new("one\ntwo")),
    );
    let rows = tree_of(&window).rows();

    assert_eq!(rows[1].info.detail.chars().count(), 49);
    assert!(rows[1].info.detail.ends_with('…'));
    assert_eq!(rows[2].info.detail, "one two");
}

#[test]
fn the_innermost_element_at_a_point_is_picked_and_what_is_only_a_gap_is_not() {
    let window = Window::fill(
        VStack::new()
            .child(Button::new("Press", || {}))
            .child(Spacer::new()),
    );
    let inspected = tree_of(&window);
    let rows = inspected.rows();
    let button = rows
        .iter()
        .find(|row| row.info.name == "Button")
        .expect("a button");
    let frame = inspected.window_frame(button.id).expect("placed");
    let inside = Point::new(frame.x + frame.width / 2.0, frame.y + frame.height / 2.0);
    let picked = inspected.pick(inside).expect("a pick");

    // What is picked is the button, or something inside it.
    assert!(picked == button.id || inspected.ancestors(picked).contains(&button.id));
    assert!(inspected.pick(Point::new(-50.0, -50.0)).is_none());
}

#[test]
fn the_elements_above_one_are_given_the_root_first_and_a_tree_that_is_gone_is_empty() {
    let window = Window::fill(VStack::new().child(VStack::new().child(Text::new("Deep"))));
    let inspected = tree_of(&window);
    let rows = inspected.rows();
    let text = rows.iter().find(|row| row.info.name == "Text").unwrap().id;

    assert_eq!(
        inspected.ancestors(text),
        [rows[0].id, rows[1].id],
        "the root, then its child"
    );
    assert!(inspected.alive());
    assert_eq!(inspected.len(), rows.len());

    drop(window);

    assert!(!inspected.alive());
    assert!(inspected.rows().is_empty());
    assert!(inspected.pick(Point::new(1.0, 1.0)).is_none());
}

#[test]
fn a_view_made_of_modifiers_is_inspected_like_any_other() {
    let window = Window::fill(Text::new("Padded").into_view().padding(8));
    let names: Vec<String> = tree_of(&window)
        .rows()
        .into_iter()
        .map(|row| row.info.name)
        .collect();

    assert!(names.contains(&"Text".to_owned()), "{names:?}");
    assert!(names.len() >= 2, "{names:?}");
}

fn find<'a>(rows: &'a [elg_ui::InspectRow], name: &str) -> &'a elg_ui::InspectRow {
    rows.iter()
        .find(|row| row.info.name == name)
        .unwrap_or_else(|| {
            panic!(
                "no {name} in {:?}",
                rows.iter().map(|r| &r.info.name).collect::<Vec<_>>()
            )
        })
}

#[test]
fn padding_decorations_shapes_and_effects_say_what_they_do() {
    let window = Window::fill(
        Rectangle
            .fill(Color::BLACK)
            .into_view()
            .overlay(Text::new("On top"))
            .background(Color::WHITE)
            .padding(8)
            .opacity(0.5)
            .blur(4.0),
    );
    let rows = tree_of(&window).rows();
    // Each modifier of effects is an element of its own: what one of them says is looked for in all.
    let property = |element: &str, name: &str| {
        rows.iter()
            .filter(|row| row.info.name == element)
            .find_map(|row| {
                row.info
                    .properties
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.clone())
            })
    };

    assert!(property("Padding", "insets").unwrap().contains("top 8"));
    assert_eq!(property("Effect", "opacity").as_deref(), Some("0.5"));
    assert_eq!(property("Effect", "blur").as_deref(), Some("4"));
    assert_eq!(
        property("Effect", "cost").as_deref(),
        Some("offscreen layer")
    );

    let details: Vec<&str> = rows
        .iter()
        .filter(|row| row.info.name == "Decoration")
        .map(|row| row.info.detail.as_str())
        .collect();

    assert!(
        details.contains(&"Overlay") && details.contains(&"Background"),
        "{details:?}"
    );
    assert!(!find(&rows, "Shape").info.detail.is_empty());
    assert!(property("Shape", "fill").is_some());
}

#[test]
fn a_modifier_of_layout_is_named_for_its_type_and_not_as_a_modifier() {
    let window = Window::fill(Text::new("Sized").into_view().frame(40, 20));
    let names: Vec<String> = tree_of(&window)
        .rows()
        .into_iter()
        .map(|row| row.info.name)
        .collect();

    // `frame` is a layout modifier named `FrameModifier`: the row is "Frame", and not
    // "LayoutModifier", which is what every modifier of layout would be called without a name of its own.
    assert_eq!(names, ["Frame", "Text"]);
}
