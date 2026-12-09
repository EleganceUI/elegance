//! Theme colours and blurs, ported from the C++ tests of the same cases.

use elg_paint::{Color, ShapeStyle};
use elg_reactive::{Scope, State, effect, flush_effects};
use elg_ui::{
    ColorScheme, ColorSchemeKey, EnvironmentValues, ForegroundKey, IntoProp, Prop, Theme,
    ThemeBlur, ThemeColor, ThemeKey, TintKey,
};
use std::cell::RefCell;
use std::rc::Rc;

/// An environment with the classic theme, whose colours are those of the C++ library.
fn classic() -> EnvironmentValues {
    let mut environment = EnvironmentValues::new();

    environment.set::<ThemeKey>(Theme::classic());

    environment
}

fn dark() -> EnvironmentValues {
    let mut environment = classic();

    environment.set::<ColorSchemeKey>(ColorScheme::Dark);

    environment
}

#[test]
fn theme_colours_follow_the_colour_scheme() {
    let mut environment = classic();
    let theme = Theme::classic();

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

    assert_eq!(secondary.get(&environment), Theme::classic().dark.secondary);

    // It works for any type a colour converts to.
    let fill: Prop<ShapeStyle> = ThemeColor::Accent.into_prop();

    assert!(fill.needs_environment());
    assert_eq!(
        fill.get(&environment),
        ShapeStyle::Color(Theme::classic().dark.accent)
    );
}

#[test]
fn glass_tints_follow_the_colour_scheme() {
    let light = classic();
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

    let mut theme = Theme::classic();

    theme.blur.xl = 30.0;
    environment.set::<ThemeKey>(theme);

    assert_eq!(radius.get(&environment), 30.0);
}

#[test]
fn a_scheme_set_from_state_is_reactive() {
    let scope = Scope::new();
    let scheme = State::new(ColorScheme::Light);
    let mut environment = classic();

    environment.set::<ColorSchemeKey>(scheme.clone());

    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();

    scope.run(|| {
        effect(move || log.borrow_mut().push(environment.get::<ForegroundKey>()));
    });

    scheme.set(ColorScheme::Dark);
    flush_effects();

    let theme = Theme::classic();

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
        Theme::classic().dark.secondary
    );
}

#[test]
fn the_classic_theme_has_the_colours_of_the_c_plus_plus_one() {
    let theme = Theme::classic();

    assert_eq!(theme.light.background, Color::hex(0xF5F5F7));
    assert_eq!(theme.dark.background, Color::hex(0x1C1C1E));
    assert_eq!(theme.light.accent, theme.dark.accent);
    assert_eq!(theme.light.on_accent, Color::WHITE);
    assert_eq!(theme.dark.danger, Color::hex(0xFF453A));
    assert_eq!(theme.blur.xs, 4.0);
    assert_eq!(theme.blur.xxxl, 64.0);
}

#[test]
fn without_a_theme_the_roles_are_made_of_the_tokens_of_the_environment() {
    let light = EnvironmentValues::new();
    let dark = {
        let mut environment = EnvironmentValues::new();

        environment.set::<ColorSchemeKey>(ColorScheme::Dark);

        environment
    };
    let hex = |rgba: u32| {
        let byte = |shift: u32| ((rgba >> shift) & 0xFF) as f32 / 255.0;

        Color::new(byte(24), byte(16), byte(8), byte(0))
    };

    // The accent, the text on it and the primary and secondary text are those of the design.
    assert_eq!(light.color(ThemeColor::Accent), hex(0x0066FFFF));
    assert_eq!(dark.color(ThemeColor::Accent), hex(0x2279FBFF));
    assert_eq!(light.color(ThemeColor::OnAccent), hex(0xFFFFFFFF));
    assert_eq!(light.color(ThemeColor::Primary), hex(0x000000FF));
    assert_eq!(dark.color(ThemeColor::Primary), hex(0xFFFFFFFF));
    assert_eq!(
        light.color(ThemeColor::Secondary),
        Color::new(0.0, 0.0, 0.0, 0.6)
    );
    assert_eq!(
        dark.color(ThemeColor::Secondary),
        Color::new(1.0, 1.0, 1.0, 0.6)
    );

    // The others are those of the classic file.
    assert_eq!(light.color(ThemeColor::Background), hex(0xF5F5F7FF));
    assert_eq!(dark.color(ThemeColor::SurfaceRaised), hex(0x3A3A3CFF));
    assert_eq!(dark.color(ThemeColor::Danger), hex(0xFF453AFF));
    assert_eq!(light.color(ThemeColor::GlassThick), hex(0xF7F7FAB8));
    assert_eq!(light.blur(ThemeBlur::Xxl), 40.0);

    // The tint and the foreground follow the roles.
    assert_eq!(light.get::<TintKey>(), hex(0x0066FFFF));
    assert_eq!(dark.get::<ForegroundKey>(), hex(0xFFFFFFFF));
}

#[test]
fn replacing_a_token_changes_the_role_that_is_made_of_it_and_a_theme_the_app_sets_wins() {
    use elg_ui::{TokenSet, Tokens};

    let tokens = Tokens::shipped().replaced_by(
        &TokenSet::new()
            .colour("color.accent", Color::new(1.0, 0.0, 0.0, 1.0))
            .length("classic.blur.xs", 5.0),
    );
    let mut environment = EnvironmentValues::new();

    environment.set::<elg_ui::TokensKey>(tokens);

    assert_eq!(
        environment.color(ThemeColor::Accent),
        Color::new(1.0, 0.0, 0.0, 1.0)
    );
    assert_eq!(environment.blur(ThemeBlur::Xs), 5.0);

    // The roles that the token does not make are as they were.
    assert_eq!(environment.color(ThemeColor::Danger), Color::hex(0xFF3B30));

    environment.set::<ThemeKey>(Theme::classic());

    assert_eq!(environment.color(ThemeColor::Accent), Color::hex(0x0A84FF));
}

#[test]
fn the_classic_theme_has_the_colours_of_the_c_plus_plus_one_and_the_tokens_make_the_same_others() {
    let from_tokens = Theme::from_tokens(&elg_ui::Tokens::shipped());
    let classic = Theme::classic();

    // Every role that is not the accent, its text, and the primary and secondary text.
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let (made, kept) = (from_tokens.colors(scheme), classic.colors(scheme));

        assert_eq!(made.background, kept.background);
        assert_eq!(made.surface, kept.surface);
        assert_eq!(made.surface_raised, kept.surface_raised);
        assert_eq!(made.outline, kept.outline);
        assert_eq!(made.tertiary, kept.tertiary);
        assert_eq!(made.on_accent, kept.on_accent);
        assert_eq!(made.danger, kept.danger);
        assert_eq!(made.success, kept.success);
        assert_eq!(made.warning, kept.warning);
    }

    assert_eq!(from_tokens.blur, classic.blur);
}
