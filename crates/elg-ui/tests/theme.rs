//! Theme colours and blurs, ported from the C++ tests of the same cases.

use elg_paint::{Color, ShapeStyle};
use elg_reactive::{Scope, State, effect, flush_effects};
use elg_ui::{
    ColorScheme, ColorSchemeKey, EnvironmentValues, ForegroundKey, IntoProp, Prop, Theme,
    ThemeBlur, ThemeColor, ThemeKey, TintKey,
};
use std::cell::RefCell;
use std::rc::Rc;

fn dark() -> EnvironmentValues {
    let mut environment = EnvironmentValues::new();

    environment.set::<ColorSchemeKey>(ColorScheme::Dark);

    environment
}

#[test]
fn theme_colours_follow_the_colour_scheme() {
    let mut environment = EnvironmentValues::new();
    let theme = Theme::standard();

    assert_eq!(environment.get::<ForegroundKey>(), theme.light.primary);

    environment.set::<ColorSchemeKey>(ColorScheme::Dark);

    assert_eq!(environment.get::<ForegroundKey>(), theme.dark.primary);
    assert_eq!(environment.get::<TintKey>(), theme.dark.accent);
}

#[test]
fn a_theme_colour_prop_resolves_against_the_environment_it_is_used_in() {
    let secondary: Prop<Color> = ThemeColor::Secondary.into_prop();

    assert!(secondary.needs_environment());
    assert_eq!(secondary.try_get(), None);

    let environment = dark();

    assert_eq!(
        secondary.get(&environment),
        Theme::standard().dark.secondary
    );

    // It works for any type a colour converts to.
    let fill: Prop<ShapeStyle> = ThemeColor::Accent.into_prop();

    assert!(fill.needs_environment());
    assert_eq!(
        fill.get(&environment),
        ShapeStyle::Color(Theme::standard().dark.accent)
    );
}

#[test]
fn glass_tints_follow_the_colour_scheme() {
    let light = EnvironmentValues::new();
    let dark = dark();

    assert_eq!(
        light.color(ThemeColor::GlassRegular),
        Color::new(0.97, 0.97, 0.98, 0.55)
    );
    assert_eq!(
        dark.color(ThemeColor::GlassRegular),
        Color::new(0.11, 0.11, 0.12, 0.6)
    );
    assert_eq!(
        dark.color(ThemeColor::GlassUltraThick),
        Color::new(0.11, 0.11, 0.12, 0.86)
    );
}

#[test]
fn a_theme_blur_prop_resolves_against_the_theme_of_the_environment() {
    let radius: Prop<f32> = ThemeBlur::Xl.into_prop();

    assert!(radius.needs_environment());

    let mut environment = EnvironmentValues::new();

    assert_eq!(radius.get(&environment), 24.0);

    let mut theme = Theme::standard();

    theme.blur.xl = 30.0;
    environment.set::<ThemeKey>(theme);

    assert_eq!(radius.get(&environment), 30.0);
}

#[test]
fn a_scheme_set_from_state_is_reactive() {
    let scope = Scope::new();
    let scheme = State::new(ColorScheme::Light);
    let mut environment = EnvironmentValues::new();

    environment.set::<ColorSchemeKey>(scheme.clone());

    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();

    scope.run(|| {
        effect(move || log.borrow_mut().push(environment.get::<ForegroundKey>()));
    });

    scheme.set(ColorScheme::Dark);
    flush_effects();

    let theme = Theme::standard();

    assert_eq!(
        *seen.borrow(),
        vec![theme.light.primary, theme.dark.primary]
    );
}

#[test]
fn a_theme_colour_set_as_an_environment_value_resolves_where_it_was_set() {
    let mut environment = dark();

    environment.set::<ForegroundKey>(ThemeColor::Secondary);

    // An inner override of the scheme does not resolve it again.
    environment.set::<ColorSchemeKey>(ColorScheme::Light);

    assert_eq!(
        environment.get::<ForegroundKey>(),
        Theme::standard().dark.secondary
    );
}

#[test]
fn the_standard_theme_has_the_colours_of_the_c_plus_plus_one() {
    let theme = Theme::standard();

    assert_eq!(theme.light.background, Color::hex(0xF5F5F7));
    assert_eq!(theme.dark.background, Color::hex(0x1C1C1E));
    assert_eq!(theme.light.accent, theme.dark.accent);
    assert_eq!(theme.light.on_accent, Color::WHITE);
    assert_eq!(theme.dark.danger, Color::hex(0xFF453A));
    assert_eq!(theme.blur.xs, 4.0);
    assert_eq!(theme.blur.xxxl, 64.0);
}
