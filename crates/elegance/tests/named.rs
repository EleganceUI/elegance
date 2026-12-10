//! Modifiers with named arguments: each form that the DSL has compiles, which is what makes a
//! missing `_with` method or a setter of an option fail here and not in an app.

use elegance::prelude::*;
use elg_geometry::{Point, ProposedSize};
use elg_ui::{EnvironmentValues, LongPressGesture, Mount, TreeRef};
use std::collections::BTreeSet;

fn laid_out(view: View) -> elg_geometry::Rect {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(200.0),
        height: Some(200.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    tree.frame(mount.root()).expect("it is placed")
}

#[test]
fn modifiers_take_their_options_by_name_and_the_options_take_effect() {
    let view = elg! {
        Rectangle()
            .fill(.accent)
            .frame(width: 50, height: 20, alignment: .leading)
            .on_click(move |_| {}, count: 2)
            .recognize(LongPressGesture::new(|| {}), simultaneous: true)
    };

    let frame = laid_out(view.into_view());

    assert_eq!((frame.width, frame.height), (50.0, 20.0));
}

#[test]
fn a_selection_takes_what_to_do_on_activation_by_name() {
    let chosen = State::new(None::<i32>);
    let view = elg! {
        VStack {
            ForEach(vec![1, 2, 3], id: |item| *item) { _item in
                Text("row")
            }
        }
        .selection(chosen, on_activate: move |_key: &i32| {})
    };

    let _ = view.into_view();
    let _: BTreeSet<i32> = BTreeSet::new();
}

#[test]
fn tooltips_popovers_and_floating_content_take_their_options_by_name() {
    use elg_ui::{FloatingBoundary, FloatingEdge};

    let shown = State::new(false);
    let view = elg! {
        VStack {
            Text("hover").tooltip_text("a hint", delay: 0.2, edge: FloatingEdge::Top, spacing: 8.0)
            Text("open").popover(shown, move || elg! { Text("in a popover") }.into_view(), padded: false)
            Text("float").floating(
                shown,
                move || elg! { Text("floating") }.into_view(),
                boundary: FloatingBoundary::Window,
                offset: Point::new(4.0, 2.0)
            )
        }
    };

    let _ = view.into_view();
}
