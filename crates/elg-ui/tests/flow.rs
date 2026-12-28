//! Wrapping flow layouts (`HFlow` and `VFlow`): row/column breaks, spacing, alignment, and
//! non-finite edge cases.

mod common;

use common::Window;
use elg_geometry::{HorizontalAlignment, Point, ProposedSize, Size, VerticalAlignment};
use elg_paint::Color;
use elg_ui::{
    EnvironmentValues, HFlow, IntoView, LayoutExt, Mount, Rectangle, ShapeExt, TreeRef, VFlow, View,
};

fn box_view(width: f32, height: f32) -> View {
    Rectangle.fill(Color::BLACK).frame(width, height)
}

fn measure(view: impl IntoView, proposal: ProposedSize) -> Size {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view.into_view(), EnvironmentValues::new());
    tree.place_settled(mount.root(), Point::default(), proposal);
    tree.frame(mount.root()).expect("placed").size()
}

#[test]
fn hflow_wraps_children_onto_new_rows_when_width_is_exceeded() {
    let flow = HFlow::new()
        .spacing(10.0)
        .line_spacing(6.0)
        .child(box_view(40.0, 20.0))
        .child(box_view(40.0, 20.0))
        .child(box_view(40.0, 20.0))
        .child(box_view(30.0, 15.0));

    // Width 100 fits two 40pt items (40 + 10 + 40 = 90 <= 100), then wraps items 3 and 4 onto row 2
    // (40 + 10 + 30 = 80). Total height = 20 + 6 + 20 = 46.
    let window = Window::sized(flow, 100.0, 200.0);
    let children = window.tree.children(window.root);
    assert_eq!(children.len(), 4);

    let frames: Vec<_> = children
        .iter()
        .map(|id| window.tree.frame(*id).expect("child frame"))
        .collect();

    assert_eq!(frames[0].x, 0.0);
    assert_eq!(frames[0].y, 0.0);
    assert_eq!(frames[1].x, 50.0);
    assert_eq!(frames[1].y, 0.0);

    // Second row starts at y = 20 + 6 = 26.
    assert_eq!(frames[2].x, 0.0);
    assert_eq!(frames[2].y, 26.0);
    assert_eq!(frames[3].x, 50.0);
    // Default VerticalAlignment::Center centers the 15pt item in the 20pt row (+2.5).
    assert!((frames[3].y - 28.5).abs() < 0.01, "{}", frames[3].y);

    let measured = measure(
        HFlow::new()
            .spacing(10.0)
            .line_spacing(6.0)
            .child(box_view(40.0, 20.0))
            .child(box_view(40.0, 20.0))
            .child(box_view(40.0, 20.0))
            .child(box_view(30.0, 15.0)),
        ProposedSize {
            width: Some(100.0),
            height: None,
        },
    );
    assert_eq!(measured, Size::new(90.0, 46.0));
}

#[test]
fn hflow_aligns_rows_and_shorter_items_within_rows() {
    let flow = HFlow::new()
        .spacing(10.0)
        .line_spacing(4.0)
        .alignment(VerticalAlignment::Bottom)
        .line_alignment(HorizontalAlignment::Center)
        .child(box_view(30.0, 20.0))
        .child(box_view(30.0, 10.0))
        .child(box_view(40.0, 16.0));

    // Width 100: row 1 has items 0 & 1 (30 + 10 + 30 = 70), row 2 has item 2 (40).
    // HFlow sizes tightly to its widest row (70pt), so row 1 starts at x = 0 and row 2 centers
    // inside 70pt at x = 15.
    let window = Window::sized(flow, 100.0, 100.0);
    let children = window.tree.children(window.root);
    let f0 = window.tree.frame(children[0]).expect("f0");
    let f1 = window.tree.frame(children[1]).expect("f1");
    let f2 = window.tree.frame(children[2]).expect("f2");

    assert!((f0.x - 0.0).abs() < 0.01, "{f0:?}");
    assert!((f0.y - 0.0).abs() < 0.01, "{f0:?}");
    assert!((f1.x - 40.0).abs() < 0.01, "{f1:?}");
    assert!((f1.y - 10.0).abs() < 0.01, "{f1:?}");
    assert!((f2.x - 15.0).abs() < 0.01, "{f2:?}");
    assert!((f2.y - 24.0).abs() < 0.01, "{f2:?}");
}

#[test]
fn vflow_wraps_children_into_columns_when_height_is_exceeded() {
    let flow = VFlow::new()
        .spacing(10.0)
        .line_spacing(8.0)
        .child(box_view(20.0, 40.0))
        .child(box_view(30.0, 40.0))
        .child(box_view(25.0, 40.0));

    // Height 100 fits two 40pt items (40 + 10 + 40 = 90) in column 1 (width 30), wrapping item 2
    // into column 2 at x = 30 + 8 = 38.
    let window = Window::sized(flow, 200.0, 100.0);
    let children = window.tree.children(window.root);
    let f0 = window.tree.frame(children[0]).expect("f0");
    let f1 = window.tree.frame(children[1]).expect("f1");
    let f2 = window.tree.frame(children[2]).expect("f2");

    // Default HorizontalAlignment::Center centers 20pt item inside 30pt column -> x = 5.
    assert!((f0.x - 5.0).abs() < 0.01, "{f0:?}");
    assert_eq!(f0.y, 0.0);
    assert_eq!(f1.x, 0.0);
    assert_eq!(f1.y, 50.0);
    assert_eq!(f2.x, 38.0);
    assert_eq!(f2.y, 0.0);
}

#[test]
fn flow_handles_oversized_child_and_non_finite_spacing_without_panicking() {
    let size = measure(
        HFlow::new()
            .spacing(f32::NAN)
            .line_spacing(f32::INFINITY)
            .child(box_view(120.0, 20.0))
            .child(box_view(30.0, 10.0)),
        ProposedSize {
            width: Some(50.0),
            height: None,
        },
    );

    assert_eq!(size, Size::new(120.0, 30.0));
}
