//! The modifiers take what the bindings' take: a tooltip is text, a popover needs only its binding and
//! its content, and options are set by a closure or by named arguments.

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

#[component]
fn Hint() -> impl IntoView {
    elg! { Text("a component") }
}

#[test]
fn a_tooltip_is_text_and_a_popover_takes_a_component_as_its_content() {
    let shown = State::new(false);
    let view = elg! {
        Rectangle()
            .frame(30, 30)
            .tooltip("Settings")
            .tooltip("again", delay: 0.2)
            .popover(shown, || Hint, edge: .trailing, overflow: .flip, width: .hug, max_width: 320)
    };

    assert_eq!(size_of(view.into_view()), (30.0, 30.0));
}

#[test]
fn a_popover_without_options_takes_a_block_of_the_dsl_as_its_content() {
    let shown = State::new(false);
    let view = elg! { Rectangle().frame(30, 30).popover(shown, || elg! { Hint() }) };

    assert_eq!(size_of(view.into_view()), (30.0, 30.0));
}

#[test]
fn a_gradient_masks_and_so_does_a_view() {
    let fade = LinearGradient::colors([Color::BLACK, Color::CLEAR]);
    let view = elg! {
        Rectangle()
            .frame(40, 20)
            .mask(fade)
            .mask(Circle())
    };

    assert_eq!(size_of(view.into_view()), (40.0, 20.0));
}

#[test]
fn a_backdrop_blur_takes_its_adjustments_as_a_closure_or_named_arguments() {
    let view = elg! {
        Rectangle()
            .frame(40, 20)
            .backdrop_blur(10, saturation: 1.8)
            .backdrop_blur_in(8, RoundedRectangle(6), |o| o.saturation(1.8).noise(0.02))
    };

    assert_eq!(size_of(view.into_view()), (40.0, 20.0));
}

#[test]
fn an_animation_is_given_by_value_and_a_fixed_size_takes_no_arguments() {
    let turned = State::new(false);

    with_animation(Animation::smooth(0.4), || turned.set(true));

    assert!(turned.get());

    let fixed = elg! { Rectangle().frame(30, 10).frame(.ideal, .ideal) };

    assert_eq!(size_of(fixed.into_view()), (30.0, 10.0));
}

/// A modifier given a plain name declares what the name may complete to, and the same modifier inside it
/// declares it too: the two do not meet.
#[test]
fn a_modifier_takes_a_variable_inside_and_outside_the_same_one() {
    let amount = 1.0_f32;
    let view = elg! {
        VStack {
            Rectangle().frame(30, 30).tracking(amount).opacity(amount)
        }
        .tracking(amount)
        .opacity(amount)
    };

    assert_eq!(size_of(view.into_view()), (30.0, 30.0));
}
