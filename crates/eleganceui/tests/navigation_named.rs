//! The navigation views take their options as named arguments, as the bindings' do.

use eleganceui::prelude::*;
use elg_geometry::{Point, ProposedSize};
use elg_ui::{EnvironmentValues, Mount, TreeRef};

fn size_of(view: View, width: f32, height: f32) -> (f32, f32) {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(width),
        height: Some(height),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let frame = tree.frame(mount.root()).expect("it is placed");

    (frame.width, frame.height)
}

/// The widest frame among the elements of a view that has this height: the columns are fixed.
fn widths_of_columns(view: View, width: f32, height: f32) -> Vec<f32> {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(width),
        height: Some(height),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let mut widths = Vec::new();
    let mut stack = vec![mount.root()];

    while let Some(id) = stack.pop() {
        if let Some(frame) = tree.frame(id)
            && (frame.height - height).abs() < 0.5
        {
            widths.push(frame.width);
        }

        stack.extend(tree.children(id));
    }

    widths.sort_by(f32::total_cmp);

    widths
}

#[test]
fn a_split_view_has_panes_of_the_widths_that_their_frames_say() {
    let shown = State::new(true);
    let view = elg! {
        HSplitView(dividers: |o| o.thickness(0)) {
            Rectangle()
                .frame(min_width: 100, ideal_width: 150, max_width: 200)
                .pane_visible(shown)
            Rectangle().layout_priority(1)
        }
    };

    let widths = widths_of_columns(view.into_view(), 500.0, 100.0);

    // The sidebar is at its ideal, and the detail has the rest of the 500 points.
    assert!(widths.contains(&150.0), "{widths:?}");
    assert!(widths.contains(&350.0), "{widths:?}");
}

#[test]
fn split_views_take_panes_and_divider_options() {
    let split = HSplitView::new()
        .pane(Rectangle().frame(10, 10))
        .pane(Rectangle().frame(10, 10))
        .dividers(|o| o.divider(Color::CLEAR).thickness(2).active_thickness(4));

    assert!(size_of(split.into_view(), 200.0, 100.0).0 >= 22.0);
}

#[test]
fn a_navigation_stack_takes_its_path_and_its_pages_by_name() {
    let path = State::new(vec!["a".to_string()]);
    let view = elg! {
        NavigationStack(
            path,
            destination: |route: &String| elg! { Text(route.clone()) },
            root_title: "Home",
            transition: .fade,
            back_gestures: false,
        ) {
            Rectangle().frame(40, 30)
        }
    };

    assert!(size_of(view.into_view(), 200.0, 100.0).0 > 0.0);
}

#[test]
fn a_navigation_stack_without_a_destination_is_a_usage_error() {
    let result = std::panic::catch_unwind(|| {
        let path = State::new(Vec::<String>::new());
        let _ = elg! { NavigationStack(path) { Rectangle() } }.into_view();
    });

    assert!(result.is_err());
}
