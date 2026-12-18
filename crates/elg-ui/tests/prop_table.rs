//! What a view takes as a value: the numbers, the text and the colours of an app, and a closure that
//! returns one, are all read as the value of the type that the view asks for.

use elg_geometry::{EdgeInsets, Size};
use elg_paint::{Color, LinearGradient, ShapeStyle};
use elg_reactive::{Binding, Computed, State};
use elg_ui::{
    ColorScheme, ColorSchemeKey, EnvironmentValues, IntoBinding, IntoProp, Prop, ThemeColor,
};
use std::borrow::Cow;

fn value<T: Clone + 'static>(prop: Prop<T>) -> T {
    prop.get(&EnvironmentValues::new())
}

#[test]
fn a_closure_that_returns_a_str_or_a_string_is_text() {
    let on = State::new(true);
    let text: Prop<String> = (move || if on.get() { "on" } else { "off" }).into_prop();
    let owned: Prop<String> = (move || format!("{}", on.get())).into_prop();

    assert_eq!(value(text.clone()), "on");
    assert_eq!(value(owned), "true");

    on.set(false);

    assert_eq!(value(text), "off", "it is read again each time");
}

#[test]
fn text_comes_from_a_str_a_string_by_reference_and_a_cow() {
    let owned = String::from("a");

    assert_eq!(value::<String>("a".into_prop()), "a");
    assert_eq!(value::<String>((&owned).into_prop()), "a");
    assert_eq!(value::<String>(Cow::Borrowed("a").into_prop()), "a");
}

#[test]
fn a_closure_that_returns_a_theme_colour_is_read_in_the_environment_where_it_is_used() {
    let accent = State::new(true);
    let colour: Prop<Color> = (move || {
        if accent.get() {
            ThemeColor::Accent
        } else {
            ThemeColor::Primary
        }
    })
    .into_prop();
    let mut dark = EnvironmentValues::new();

    dark.set::<ColorSchemeKey>(ColorScheme::Dark);

    let light = EnvironmentValues::new();

    // The same prop, two environments: the colour is the theme's in each.
    assert_eq!(colour.get(&light), light.color(ThemeColor::Accent));
    assert_eq!(colour.get(&dark), dark.color(ThemeColor::Accent));

    accent.set(false);

    assert_eq!(colour.get(&light), light.color(ThemeColor::Primary));
}

#[test]
fn a_style_is_a_colour_a_theme_colour_a_gradient_or_a_closure_that_returns_one() {
    let gradient = LinearGradient::colors([Color::BLACK, Color::WHITE]);
    let from_gradient: Prop<ShapeStyle> = gradient.clone().into_prop();
    let from_colour: Prop<ShapeStyle> = Color::WHITE.into_prop();
    let from_closure: Prop<ShapeStyle> = (move || gradient.clone()).into_prop();

    assert!(matches!(value(from_gradient), ShapeStyle::Linear(_)));
    assert_eq!(value(from_colour), ShapeStyle::Color(Color::WHITE));
    assert!(matches!(value(from_closure), ShapeStyle::Linear(_)));
}

#[test]
fn numbers_of_every_type_are_lengths_and_the_bounds_of_number_inputs() {
    assert_eq!(value::<f32>(7_u8.into_prop()), 7.0);
    assert_eq!(value::<f32>((-3_i16).into_prop()), -3.0);
    assert_eq!(value::<f32>(9_u64.into_prop()), 9.0);
    assert_eq!(value::<f32>(2.5_f64.into_prop()), 2.5);
    assert_eq!(value::<f64>(1.5_f32.into_prop()), 1.5);
    assert_eq!(value::<f64>(4_i64.into_prop()), 4.0);
    assert_eq!(value::<Option<f32>>(0.4_f32.into_prop()), Some(0.4));
    assert_eq!(
        value::<EdgeInsets>(6.0_f32.into_prop()),
        EdgeInsets::all(6.0)
    );
}

#[test]
fn a_closure_can_return_a_size_an_option_or_a_scheme() {
    let wide = State::new(false);
    let size: Prop<Size> =
        (move || Size::new(if wide.get() { 10.0 } else { 5.0 }, 1.0)).into_prop();
    let fraction: Prop<Option<f32>> = (move || None).into_prop();
    let scheme: Prop<ColorScheme> = (|| ColorScheme::Dark).into_prop();

    assert_eq!(value(size), Size::new(5.0, 1.0));
    assert_eq!(value(fraction), None);
    assert_eq!(value(scheme), ColorScheme::Dark);
}

#[test]
fn a_computed_value_and_a_closure_are_bindings_that_ignore_writes() {
    let count = State::new(3);
    let doubled = Computed::new(move || count.get() * 2);
    let from_computed: Binding<i32> = doubled.into_binding();
    let from_closure: Binding<i32> = (move || count.get() + 1).into_binding();

    from_computed.set(100);
    from_closure.set(100);

    assert_eq!(from_computed.get(), 6);
    assert_eq!(from_closure.get(), 4);
}
