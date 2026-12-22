//! The typed helpers that `elg!` asks a receiver for, per method and parameter: what completion and the
//! lookup of a leading-dot name go by. A bare `.name` converts through `Into` where a method
//! has none, so these check the helper itself, which is what makes `.name` a field of the type
//! the parameter has.

use eleganceui::dot::{DotTarget, ResolveDotValues};
use eleganceui::prelude::*;

fn target_is<T: ?Sized>(_: DotTarget<T>) {}

#[test]
fn the_helpers_of_the_modifiers_say_the_type_of_each_parameter() {
    let view = Rectangle().into_view();

    target_is::<Edges>(view.__elg_dot_padding_edges_0());
    target_is::<Prop<f32>>(view.__elg_dot_padding_edges_1());
    target_is::<f32>(view.__elg_dot_frame_0());
    target_is::<f32>(view.__elg_dot_frame_1());
    target_is::<Prop<ShapeStyle>>(view.__elg_dot_background_0());
    target_is::<Prop<Weight>>(view.__elg_dot_font_weight_0());
    target_is::<Prop<Font>>(view.__elg_dot_font_0());
    target_is::<Prop<ColorScheme>>(view.__elg_dot_color_scheme_0());
    target_is::<ContentMode>(view.__elg_dot_aspect_ratio_1());
}

#[test]
fn the_helpers_of_builders_say_the_alignment_of_their_own_axis() {
    let list = || ForEach::new(State::new(vec![1_i32]), |n| *n, |n| Text(n.to_string()));
    let (rows, columns) = (list(), list());

    target_is::<HorizontalAlignment>(VStack::new().__elg_dot_alignment_0());
    target_is::<VerticalAlignment>(HStack::new().__elg_dot_alignment_0());
    target_is::<Alignment>(ZStack::new().__elg_dot_alignment_0());
    target_is::<HorizontalAlignment>(LazyVStack::new(rows).__elg_dot_alignment_0());
    target_is::<VerticalAlignment>(LazyHStack::new(columns).__elg_dot_alignment_0());
    target_is::<HorizontalAlignment>(
        <LazyVStack as eleganceui::__private::ElgNew<()>>::elg_new(()).__elg_dot_alignment_0(),
    );
    target_is::<VerticalAlignment>(
        <LazyHStack as eleganceui::__private::ElgNew<()>>::elg_new(()).__elg_dot_alignment_0(),
    );
    target_is::<Alignment>(FrameOptions::default().__elg_dot_alignment_0());
    target_is::<f32>(FrameOptions::default().__elg_dot_max_width_0());
}

#[test]
fn one_method_name_has_the_type_of_its_receiver() {
    // `background` is a fill of a view and a colour of a run of text.
    target_is::<Prop<ShapeStyle>>(Rectangle().into_view().__elg_dot_background_0());
    target_is::<Color>(RunStyle::new().__elg_dot_background_0());
}

#[test]
fn what_cannot_be_named_has_no_namespace_and_not_that_of_a_trait() {
    let view = Rectangle().into_view();

    target_is::<elg_core::dot::NoDotValues>(view.__elg_dot_on_click_0());
}

#[test]
fn the_values_of_a_helper_are_those_of_its_type() {
    let view = Rectangle().into_view();
    let edges: Edges = view
        .__elg_dot_padding_edges_0()
        .resolve_dot_values()
        .horizontal;
    let style: Prop<ShapeStyle> = view
        .__elg_dot_background_0()
        .resolve_dot_values()
        .accent
        .into_prop();

    assert_eq!(edges, Edges::HORIZONTAL);
    let _ = style;
}
