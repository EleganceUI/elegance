//! Design tokens: the set that is shipped, reading them for the colour scheme of the environment,
//! and replacing them below a view.

use elg_core::{Error, ErrorKind};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::{State, flush_effects};
use elg_ui::{
    ColorScheme, ColorSchemeKey, EnvironmentExt, EnvironmentValues, IntoView, Mount, Rectangle,
    ShapeExt, TokenKind, TokenSet, TokenValue, Tokens, TreeRef, View,
};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn colour_near(a: Color, b: Color) -> bool {
    near(a.r, b.r) && near(a.g, b.g) && near(a.b, b.b) && near(a.a, b.a)
}

fn hex(rgba: u32) -> Color {
    let byte = |shift: u32| ((rgba >> shift) & 0xFF) as f32 / 255.0;

    Color::new(byte(24), byte(16), byte(8), byte(0))
}

/// The message of the usage error that `work` raises.
fn usage_error(work: impl FnOnce()) -> String {
    let payload = catch_unwind(AssertUnwindSafe(work)).expect_err("a usage error");
    let error = payload.downcast_ref::<Error>().expect("an error");

    assert_eq!(error.kind(), ErrorKind::Usage);

    error.message().to_owned()
}

#[test]
fn the_shipped_set_has_every_token_of_the_design_set_and_the_classic_ones_it_lacks() {
    let tokens = Tokens::shipped();

    // 60 of the design set, 307 of the classic file, and 3 names that both have.
    assert_eq!(tokens.names().len(), 60 + 307 - 3);

    // Of the three that both have, the design's values.
    assert!(colour_near(
        tokens.colour("color.accent", ColorScheme::Light),
        hex(0x0066FFFF)
    ));
    assert!(colour_near(
        tokens.colour("color.accent", ColorScheme::Dark),
        hex(0x2279FBFF)
    ));
    assert!(colour_near(
        tokens.colour("color.text", ColorScheme::Dark),
        hex(0xFFFFFFFF)
    ));
}

#[test]
fn tokens_of_each_kind_are_read_for_each_colour_scheme() {
    let tokens = Tokens::shipped();
    let (light, dark) = (ColorScheme::Light, ColorScheme::Dark);

    // A colour with two values.
    assert!(colour_near(
        tokens.colour("classic.color.surface_raised", light),
        hex(0xECECEFFF)
    ));
    assert!(colour_near(
        tokens.colour("classic.color.surface_raised", dark),
        hex(0x3A3A3CFF)
    ));
    // A colour with an alpha.
    assert!(colour_near(
        tokens.colour("classic.color.glass_regular", light),
        hex(0xF7F7FA8C)
    ));
    // Lengths, sizes and weights are the same in both.
    assert_eq!(tokens.length("classic.radius.button", light), 8.0);
    assert_eq!(tokens.length("classic.padding.button.x", dark), 14.0);
    assert_eq!(tokens.length("classic.padding.button.y", dark), 7.0);
    assert_eq!(tokens.length("classic.focus_ring.gap", light), 3.0);
    assert_eq!(tokens.font_size("font.size.body", light), 12.0);
    assert_eq!(
        tokens.font_weight("classic.font.button.label.weight", dark),
        600
    );
    assert_eq!(
        tokens.opacity("classic.opacity.pressed.button.plain", light),
        0.6
    );
    // A radius of the design that is larger than any shape.
    assert_eq!(tokens.length("radius.pill", light), 9999.0);

    let shadow = tokens.shadow("shadow.card", dark);

    assert_eq!(
        (shadow.x, shadow.y, shadow.blur, shadow.opacity),
        (3.0, 3.0, 10.0, 0.08)
    );
    assert_eq!(shadow.color, hex(0x000000FF));
}

#[test]
fn a_fill_is_read_as_the_one_colour_its_layers_make() {
    let tokens = Tokens::shipped();

    // One layer: the colour with the alpha of its opacity.
    assert!(colour_near(
        tokens.colour("classic.fill.pressed.button.prominent", ColorScheme::Light),
        Color::new(0.0, 0.0, 0.0, 0.2)
    ));

    // Two layers, drawn one over the other: black at 4% over the accent at 2.3%.
    let section = tokens.colour("fill.section", ColorScheme::Light);
    let alpha = 0.04 + 0.023 * 0.96;
    let share = 0.023 * 0.96 / alpha;

    assert!(near(section.a, alpha), "{section:?}");
    assert!(near(section.r, 0.0));
    assert!(near(section.g, 0.4 * share));
    assert!(near(section.b, 1.0 * share));
}

#[test]
fn a_fill_of_layers_with_alpha_is_composited_in_straight_alpha() {
    let set = TokenSet::new().token(
        "app.glass",
        TokenValue::Fill(vec![
            (Color::new(1.0, 0.0, 0.0, 1.0), 0.5),
            (Color::new(0.0, 0.0, 1.0, 0.5), 0.5),
        ]),
    );
    let tokens = Tokens::shipped().replaced_by(&set);
    let glass = tokens.colour("app.glass", ColorScheme::Light);

    // Red at 0.5, then blue at 0.25 over it: alpha 0.25 + 0.5 * 0.75 = 0.625.
    assert!(near(glass.a, 0.625));
    assert!(near(glass.r, 0.5 * 0.75 / 0.625));
    assert!(near(glass.b, 0.25 / 0.625));
}

#[test]
fn reading_what_is_not_there_or_as_what_it_is_not_is_a_usage_error() {
    let tokens = Tokens::shipped();

    assert!(
        usage_error(|| {
            tokens.length("no.such.token", ColorScheme::Light);
        })
        .contains("no.such.token")
    );
    assert!(
        usage_error(|| {
            tokens.length("color.accent", ColorScheme::Light);
        })
        .contains("color.accent")
    );
    assert!(
        usage_error(|| {
            tokens.colour("radius.small", ColorScheme::Light);
        })
        .contains("radius.small")
    );
    assert!(
        usage_error(|| {
            tokens.font_weight("font.size.body", ColorScheme::Light);
        })
        .contains("font.size.body")
    );
}

#[test]
fn a_token_set_refuses_names_that_are_not_names_values_of_two_kinds_and_a_name_given_twice() {
    for bad in [
        "",
        "Color.Accent",
        "color..accent",
        "color-accent",
        ".color",
        "color.",
    ] {
        assert!(
            usage_error(|| {
                TokenSet::new().length(bad, 1.0);
            })
            .contains("token name"),
            "{bad:?}"
        );
    }

    assert!(
        usage_error(|| {
            TokenSet::new().length("app.a", 1.0).length("app.a", 2.0);
        })
        .contains("twice")
    );
    assert!(
        usage_error(|| {
            TokenSet::new().token_schemes(
                "app.a",
                TokenValue::Length(1.0),
                TokenValue::Opacity(1.0),
            );
        })
        .contains("two kinds")
    );

    // Good names are taken, with digits and underscores.
    let set = TokenSet::new().length("app.a_1.b2", 1.0);

    assert_eq!(set.len(), 1);
    assert_eq!(
        set.get("app.a_1.b2").map(|t| t.kind()),
        Some(TokenKind::Length)
    );
}

#[test]
fn replacing_gives_the_new_value_and_leaves_the_others_and_the_nearest_replacement_applies() {
    let outer = Tokens::shipped().replaced_by(
        &TokenSet::new()
            .length("classic.radius.button", 20.0)
            .length("classic.padding.button.x", 30.0),
    );
    let inner = outer.replaced_by(&TokenSet::new().length("classic.radius.button", 2.0));
    let light = ColorScheme::Light;

    assert_eq!(
        Tokens::shipped().length("classic.radius.button", light),
        8.0
    );
    assert_eq!(outer.length("classic.radius.button", light), 20.0);
    assert_eq!(inner.length("classic.radius.button", light), 2.0);
    assert_eq!(inner.length("classic.padding.button.x", light), 30.0);
    assert_eq!(inner.length("classic.padding.button.y", light), 7.0);
    assert_eq!(inner.names().len(), Tokens::shipped().names().len());
}

#[test]
fn a_token_of_your_own_starts_with_app_and_other_new_or_mistyped_tokens_are_refused() {
    let tokens = Tokens::shipped();
    let own = tokens.replaced_by(
        &TokenSet::new()
            .colour("app.brand", Color::new(1.0, 0.0, 0.5, 1.0))
            .length("app.gap", 4.0),
    );

    assert_eq!(own.names().len(), tokens.names().len() + 2);
    assert_eq!(own.length("app.gap", ColorScheme::Dark), 4.0);

    assert!(
        usage_error(|| {
            tokens.replaced_by(&TokenSet::new().length("brand.gap", 1.0));
        })
        .contains("app.")
    );
    // The part is `app`, and not a name that begins with those letters.
    assert!(
        usage_error(|| {
            tokens.replaced_by(&TokenSet::new().length("apple.gap", 1.0));
        })
        .contains("app.")
    );
    assert!(
        usage_error(|| {
            tokens.replaced_by(&TokenSet::new().colour("classic.radius.button", Color::BLACK));
        })
        .contains("cannot be replaced")
    );
    // What the tokens of a view already have of your own can be replaced again below.
    assert_eq!(
        own.replaced_by(&TokenSet::new().length("app.gap", 5.0))
            .length("app.gap", ColorScheme::Light),
        5.0
    );
}

#[test]
fn views_below_a_replacement_read_it_and_those_beside_it_do_not() {
    let own = TokenSet::new().length("app.gap", 4.0);
    let beside = Tokens::shipped();

    assert!(
        usage_error(|| {
            beside.length("app.gap", ColorScheme::Light);
        })
        .contains("app.gap")
    );

    let seen = Rc::new(RefCell::new(None));
    let reading = {
        let seen = seen.clone();

        Rectangle
            .fill(elg_ui::Prop::from_environment(move |environment| {
                *seen.borrow_mut() = Some(environment.token_length("app.gap"));

                ShapeStyle::Color(Color::BLACK)
            }))
            .tokens(own)
    };
    let tree = TreeRef::new();
    let _mounted = Mount::new(&tree, &reading, EnvironmentValues::new());

    assert_eq!(*seen.borrow(), Some(4.0));
}

#[test]
fn a_token_that_follows_state_is_read_again_when_it_changes_and_with_the_colour_scheme() {
    let gap = State::new(4.0_f32);
    let read = Rc::new(RefCell::new(Vec::new()));
    let scheme = State::new(ColorScheme::Light);
    let view = {
        let (read, gap, scheme) = (read.clone(), gap, scheme);

        Rectangle
            .fill(elg_ui::Prop::from_environment(move |environment| {
                read.borrow_mut().push((
                    environment.token_length("app.gap"),
                    environment.token_colour("color.accent"),
                ));

                ShapeStyle::Color(Color::BLACK)
            }))
            .tokens(move || TokenSet::new().length("app.gap", gap.get()))
            .environment_scheme(scheme)
    };
    let tree = TreeRef::new();
    let _mounted = Mount::new(&tree, &view, EnvironmentValues::new());

    gap.set(9.0);
    flush_effects();
    scheme.set(ColorScheme::Dark);
    flush_effects();

    let read = read.borrow();

    assert_eq!(read.first().map(|r| r.0), Some(4.0));
    assert_eq!(
        read.iter().map(|r| r.0).collect::<Vec<_>>().last(),
        Some(&9.0)
    );
    assert!(colour_near(
        read.first().expect("a read").1,
        hex(0x0066FFFF)
    ));
    assert!(colour_near(read.last().expect("a read").1, hex(0x2279FBFF)));
}

#[test]
fn what_is_wrong_with_a_replacement_is_said_where_the_view_is_built() {
    let wrong = Rectangle
        .fill(Color::BLACK)
        .tokens(TokenSet::new().length("nowhere.at.all", 1.0));
    let tree = TreeRef::new();
    let message = usage_error(|| {
        let _ = Mount::new(&tree, &wrong, EnvironmentValues::new());
    });

    assert!(message.contains("nowhere.at.all"));
    assert!(tree.is_empty(), "nothing is left of the failed build");
}

trait SchemeExt: IntoView + Sized {
    fn environment_scheme(self, scheme: State<ColorScheme>) -> View {
        use elg_ui::EnvironmentExt;

        self.into_view()
            .environment::<ColorSchemeKey>(elg_ui::Prop::from_fn(move || scheme.get()))
    }
}

impl<V: IntoView> SchemeExt for V {}

#[test]
fn a_replacement_inside_another_follows_what_the_one_around_it_does() {
    let outer = State::new(5.0_f32);
    let read = Rc::new(RefCell::new(Vec::new()));
    let inner = {
        let read = read.clone();

        Rectangle
            .fill(elg_ui::Prop::from_environment(move |environment| {
                read.borrow_mut().push((
                    environment.token_length("app.a"),
                    environment.token_length("app.b"),
                ));

                ShapeStyle::Color(Color::BLACK)
            }))
            .tokens(TokenSet::new().length("app.b", 2.0))
    };
    let view = inner.tokens(move || TokenSet::new().length("app.a", outer.get()));
    let tree = TreeRef::new();
    let _mounted = Mount::new(&tree, &view, EnvironmentValues::new());

    outer.set(7.0);
    flush_effects();

    let read = read.borrow();

    assert_eq!(read.first(), Some(&(5.0, 2.0)));
    assert_eq!(read.last(), Some(&(7.0, 2.0)));
}

#[test]
fn values_that_are_not_in_the_range_of_their_kind_are_refused() {
    for (value, what) in [
        (TokenValue::Opacity(1.5), "opacity"),
        (TokenValue::Opacity(-0.1), "opacity"),
        (TokenValue::Opacity(f32::NAN), "opacity"),
        (TokenValue::Length(f32::NAN), "length"),
        (TokenValue::FontSize(f32::INFINITY), "font size"),
        (TokenValue::FontWeight(50), "font weight"),
        (TokenValue::FontWeight(950), "font weight"),
        (TokenValue::Fill(vec![(Color::BLACK, 2.0)]), "opacity"),
    ] {
        assert!(
            usage_error(|| {
                TokenSet::new().token("app.x", value.clone());
            })
            .contains(what),
            "{value:?}"
        );
    }

    // The ends are in range.
    let _ = TokenSet::new()
        .opacity("app.a", 0.0)
        .opacity("app.b", 1.0)
        .font_weight("app.c", 100)
        .font_weight("app.d", 900);
}

#[test]
fn a_fill_and_a_shadow_are_added_by_their_own_builders_for_both_schemes_or_each() {
    let dark_shadow = elg_ui::ShadowToken {
        x: 0.0,
        y: 2.0,
        blur: 8.0,
        color: Color::new(0.0, 0.0, 0.0, 1.0),
        opacity: 0.5,
    };
    let light_shadow = elg_ui::ShadowToken {
        opacity: 0.2,
        ..dark_shadow
    };
    let set = TokenSet::new()
        .fill(
            "app.glass",
            &[elg_ui::FillLayer::new(Color::new(1.0, 0.0, 0.0, 1.0), 0.5)],
        )
        .fill_schemes(
            "app.tint",
            &[elg_ui::FillLayer::new(Color::new(1.0, 1.0, 1.0, 1.0), 1.0)],
            &[elg_ui::FillLayer::new(Color::new(0.0, 0.0, 0.0, 1.0), 1.0)],
        )
        .shadow_schemes("app.lift", light_shadow, dark_shadow);
    let tokens = Tokens::shipped().replaced_by(&set);

    assert!(near(tokens.colour("app.glass", ColorScheme::Light).a, 0.5));
    assert!(near(tokens.colour("app.tint", ColorScheme::Light).r, 1.0));
    assert!(near(tokens.colour("app.tint", ColorScheme::Dark).r, 0.0));
    assert_eq!(tokens.shadow("app.lift", ColorScheme::Light), light_shadow);
    assert_eq!(tokens.shadow("app.lift", ColorScheme::Dark), dark_shadow);
}

#[test]
fn a_fill_with_no_layer_or_a_layer_out_of_range_is_a_usage_error() {
    assert!(
        usage_error(|| {
            TokenSet::new().fill("app.empty", &[]);
        })
        .contains("no layer")
    );
    assert!(
        usage_error(|| {
            TokenSet::new().fill(
                "app.loud",
                &[elg_ui::FillLayer::new(Color::new(1.0, 0.0, 0.0, 1.0), 2.0)],
            );
        })
        .contains("opacity")
    );
}
