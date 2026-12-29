//! The elements are also plain functions, so one can be an argument in plain Rust and in the DSL alike.

use eleganceui::prelude::*;
use elg_geometry::{Point, ProposedSize};
use elg_ui::{EnvironmentValues, Mount, TreeRef};

fn size_of(view: View) -> (f32, f32) {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(200.0),
        height: Some(300.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let frame = tree.frame(mount.root()).expect("it is placed");

    (frame.width, frame.height)
}

#[test]
fn a_shape_called_as_a_function_is_the_shape_of_the_dsl() {
    let called = Rectangle().frame(30, 20);
    let written = elg! { Rectangle().frame(30, 20) };

    assert_eq!(size_of(called.into_view()), (30.0, 20.0));
    assert_eq!(size_of(written.into_view()), (30.0, 20.0));
}

#[test]
fn an_element_called_as_a_function_is_the_argument_of_a_modifier() {
    let view = elg! {
        Rectangle()
            .frame(40, 10)
            .overlay(Text("new"))
            .background_in(.surface, RoundedRectangle(8))
    };

    // The overlay and the background take the size of what they are on.
    assert_eq!(size_of(view.into_view()), (40.0, 10.0));
}

#[test]
fn rounded_rectangles_take_a_number_or_the_corners() {
    let number = RoundedRectangle(8).frame(10, 10);
    let corners = RoundedRectangle(CornerRadii {
        top_left: 1.0,
        top_right: 2.0,
        bottom_right: 3.0,
        bottom_left: 4.0,
    })
    .frame(10, 10);
    let written = elg! { RoundedRectangle(8).frame(10, 10) };

    assert_eq!(size_of(number.into_view()), (10.0, 10.0));
    assert_eq!(size_of(corners.into_view()), (10.0, 10.0));
    assert_eq!(size_of(written.into_view()), (10.0, 10.0));
}

#[test]
fn an_image_is_made_from_an_icon_name_or_an_asset() {
    let icon = Image("star");
    let picture = Image(asset!("test-pixel.png"));
    let labelled = Label("Starred", "star");

    // The picture is 3 by 2 pixels, shown at its size when it is offered more.
    assert_eq!(
        size_of(icon.into_view()),
        size_of(elg_ui::Image::system("star").into_view())
    );
    assert_eq!(size_of(picture.into_view()), (3.0, 2.0));
    assert!(size_of(labelled.into_view()).0 > 0.0);
}

#[test]
fn an_icon_takes_a_name_that_follows_state() {
    let open = State::new(false);
    let named = State::new("star".to_owned());
    let written = elg! {
        HStack(spacing: 0) {
            Image(move || if open.get() { "caret-down" } else { "caret-right" })
            Image(named)
        }
    };
    let plain = elg! {
        HStack(spacing: 0) {
            Image("caret-right")
            Image("star")
        }
    };

    assert_eq!(size_of(written.into_view()), size_of(plain.into_view()));
}

#[test]
fn an_empty_view_and_a_spacer_are_called_without_arguments() {
    let view = elg! {
        HStack(spacing: 0) {
            Rectangle().frame(10, 10)
            Spacer()
            EmptyView()
        }
    };

    // The spacer fills the width that is offered, which the rectangle alone does not.
    assert_eq!(size_of(view.into_view()).0, 200.0);
    assert_eq!(
        size_of(elg! { HStack(spacing: 0) { Rectangle().frame(10, 10) } }.into_view()).0,
        10.0
    );
    assert_eq!(size_of(EmptyView().into_view()), (0.0, 0.0));
}

#[test]
fn a_spacer_called_as_a_function_fills_what_it_is_offered() {
    let spacer = Spacer();

    assert_eq!(size_of(spacer.into_view()), (200.0, 300.0));
}

#[test]
fn if_is_a_function_with_an_else_and_a_head_of_the_dsl_with_or_without_one() {
    let shown = State::new(true);
    let called = If(shown, Rectangle().frame(30, 10), ());
    let with_else = If(false, Rectangle().frame(30, 10), Rectangle().frame(5, 5));
    let written = elg! { If(shown, Rectangle().frame(30, 10)) };
    let both = elg! { If(false, Rectangle().frame(30, 10), Rectangle().frame(5, 5)) };

    assert_eq!(size_of(called), (30.0, 10.0));
    assert_eq!(size_of(with_else), (5.0, 5.0));
    assert_eq!(size_of(written.into_view()), (30.0, 10.0));
    assert_eq!(size_of(both.into_view()), (5.0, 5.0));
}

#[test]
fn computed_is_a_function_of_the_reactive_layer() {
    let count = State::new(2);
    let doubled = computed(move || count.get() * 2);

    assert_eq!(doubled.get(), 4);

    count.set(5);

    assert_eq!(doubled.get(), 10);
}
