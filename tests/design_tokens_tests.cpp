// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Reading design tokens (ELGSPEC-0047.R3): by name, in the color scheme of an environment, with what the sets above
// replaced, and what fails. The sets are laid by hand here, as the modifier lays them.

#include "reactive/runtime.h"
#include "view/tokens.h"

#include <elg/elegance.h>

#include <catch2/catch_approx.hpp>
#include <catch2/catch_test_macros.hpp>

#include <cmath>
#include <optional>
#include <thread>

using namespace elg;
using Catch::Approx;

namespace {

EnvironmentValues environment_in(ColorScheme scheme, const detail::TokenLayers& layers = nullptr) {
    EnvironmentValues environment;
    environment.set<ColorSchemeKey>(scheme);
    environment.set<detail::TokensKey>(layers);
    return environment;
}

// `set` laid over what `above` has.
detail::TokenLayers over(const detail::TokenLayers& above, const TokenSet& set) {
    return detail::layer_tokens(above, set);
}

bool same(Color a, Color b) {
    return a.r == Approx(b.r).margin(1e-6) && a.g == Approx(b.g).margin(1e-6) && a.b == Approx(b.b).margin(1e-6) &&
           a.a == Approx(b.a).margin(1e-6);
}

// Sets the UI thread as App::run does, and clears it when the test ends, also when a REQUIRE ended it.
struct UiThread {
    UiThread() { detail::set_ui_thread(std::this_thread::get_id()); }
    ~UiThread() { detail::set_ui_thread(std::nullopt); }
    UiThread(const UiThread&) = delete;
    UiThread& operator=(const UiThread&) = delete;
    UiThread(UiThread&&) = delete;
    UiThread& operator=(UiThread&&) = delete;
};

} // namespace

TEST_CASE("a token is read by name in the color scheme of the environment", "[tokens][read]") {
    const DesignTokens light(environment_in(ColorScheme::light));
    const DesignTokens dark(environment_in(ColorScheme::dark));
    CHECK(same(light.color("color.accent"), Color::rgb(0x00, 0x66, 0xFF)));
    CHECK(same(dark.color("color.accent"), Color::rgb(0x22, 0x79, 0xFB)));
    CHECK(light.number("spacing.8") == 8);
    CHECK(dark.number("spacing.8") == 8); // one value for both
    CHECK(light.number("opacity.inactive_content") == Approx(0.8));
    CHECK(light.number("font.size.body") == 12);
    CHECK(light.font_weight("font.weight.semibold") == 600);
    CHECK(light.number("radius.pill") == 9999);
    const TokenShadow card = dark.shadow("shadow.card");
    CHECK(card.x == 3);
    CHECK(card.y == 3);
    CHECK(card.blur == 10);
    CHECK(card.opacity == Approx(0.08));
    CHECK(same(card.color, Color::black));
}

TEST_CASE("a fill reads as the one color that its layers make", "[tokens][read]") {
    // One layer: its color, at its opacity.
    const DesignTokens light(environment_in(ColorScheme::light));
    CHECK(same(light.color("color.text_secondary"), Color{0, 0, 0, 0.6f}));

    // Two layers (the default token has them in the light scheme): a blue at 0.023 under a black at 0.04, by hand.
    const float top = 0.04f;
    const float bottom = 0.023f;
    const float alpha = top + bottom * (1 - top);
    const Color made = light.color("fill.section");
    CHECK(made.a == Approx(alpha).margin(1e-6));
    CHECK(made.r == Approx(0).margin(1e-6));
    CHECK(made.g == Approx((0.4f * bottom * (1 - top)) / alpha).margin(1e-5));
    CHECK(made.b == Approx((1.f * bottom * (1 - top)) / alpha).margin(1e-5));

    // The layers of an app's fill, with a color of its own alpha: red at 0.5 under blue at 0.5 is 1/3 red, 2/3 blue
    // at an alpha of 0.75.
    TokenSet set;
    set.fill("app.fill", {{Color{1, 0, 0, 1}, 0.5f}, {Color{0, 0, 1, 1}, 0.5f}});
    set.fill("app.ghost", {{Color{1, 1, 1, 1}, 0}});
    const DesignTokens app(environment_in(ColorScheme::light, over(nullptr, set)));
    CHECK(same(app.color("app.fill"), Color{1.f / 3, 0, 2.f / 3, 0.75f}));
    // Nothing shows of a fill with no alpha: transparent black.
    CHECK(same(app.color("app.ghost"), Color{0, 0, 0, 0}));
}

TEST_CASE("a token that is not there, or is of another kind, is a usage error", "[tokens][read]") {
    const DesignTokens tokens(environment_in(ColorScheme::light));
    CHECK_THROWS_AS(tokens.color("color.nothing"), UsageError);
    CHECK_THROWS_AS(tokens.color("app.mine"), UsageError);
    CHECK_THROWS_AS(tokens.number("color.accent"), UsageError);          // a colour
    CHECK_THROWS_AS(tokens.color("spacing.8"), UsageError);              // a length
    CHECK_THROWS_AS(tokens.font_weight("font.size.body"), UsageError);   // a font size
    CHECK_THROWS_AS(tokens.number("font.weight.bold"), UsageError);      // a font weight
    CHECK_THROWS_AS(tokens.shadow("fill.button"), UsageError);           // a fill
    CHECK_THROWS_AS(tokens.number(""), UsageError);
    CHECK_THROWS_AS(tokens.number("spacing..8"), UsageError);
    // The readers of a kind take every kind that has their value: a number reads opacity, length and font size.
    CHECK_NOTHROW(tokens.number("opacity.inactive_content"));
    CHECK_NOTHROW(tokens.number("spacing.8"));
    CHECK_NOTHROW(tokens.number("font.size.body"));
    CHECK_NOTHROW(tokens.color("fill.button"));
}

TEST_CASE("a token that an app replaced has its value below, and the others keep theirs", "[tokens][read]") {
    TokenSet outer;
    outer.length("spacing.8", 100);
    outer.color("app.color", Color{1, 0, 0, 1});
    outer.color("color.accent", Color{0, 1, 0, 1}, Color{0, 0, 1, 1});
    TokenSet inner;
    inner.length("spacing.8", 200);
    inner.color("app.color", Color{0, 1, 1, 1});

    const detail::TokenLayers above = over(nullptr, outer);
    const detail::TokenLayers below = over(above, inner);

    const DesignTokens none(environment_in(ColorScheme::light));
    const DesignTokens first(environment_in(ColorScheme::light, above));
    const DesignTokens second(environment_in(ColorScheme::light, below));
    const DesignTokens second_dark(environment_in(ColorScheme::dark, below));

    CHECK(none.number("spacing.8") == 8);
    CHECK(first.number("spacing.8") == 100);
    CHECK(second.number("spacing.8") == 200); // the nearest set wins
    CHECK(second.number("spacing.12") == 12); // a token of neither: the default
    CHECK(same(second.color("app.color"), Color{0, 1, 1, 1}));
    CHECK(same(first.color("app.color"), Color{1, 0, 0, 1}));
    CHECK_THROWS_AS(none.color("app.color"), UsageError); // outside the subtree that replaced it
    // A token of the outer set that the inner doesn't have keeps the outer's value, in each scheme.
    CHECK(same(second.color("color.accent"), Color{0, 1, 0, 1}));
    CHECK(same(second_dark.color("color.accent"), Color{0, 0, 1, 1}));
    // The scheme of the environment decides which value of a token with two is read.
    CHECK(same(DesignTokens(environment_in(ColorScheme::dark)).color("color.text"), Color::white));
}

TEST_CASE("a token of an app can't change its kind below the set that added it", "[tokens][read]") {
    TokenSet outer;
    outer.length("app.size", 1);
    TokenSet inner;
    inner.color("app.size", Color::black);
    TokenSet same_kind;
    same_kind.length("app.size", 2);
    TokenSet apart;
    apart.color("app.other", Color::black);

    const detail::TokenLayers above = over(nullptr, outer);
    CHECK_THROWS_AS(over(above, inner), UsageError);
    CHECK_NOTHROW(over(above, same_kind));
    CHECK_NOTHROW(over(above, apart));
    CHECK_NOTHROW(over(nullptr, inner)); // nothing above has it
}

TEST_CASE("DesignTokens needs views to be built, and the UI thread of a running App", "[tokens][read]") {
    CHECK_THROWS_AS(DesignTokens(), UsageError); // no views are being built

    // Another thread while an App runs: in every build, for a token of a plain environment, whose read has no
    // reactive value to catch it.
    const UiThread ui_thread;
    const EnvironmentValues environment = environment_in(ColorScheme::light);
    const DesignTokens tokens(environment);
    bool made_threw = false;
    bool read_threw = false;
    std::thread other([&] {
        try {
            const DesignTokens made(environment);
        } catch (const UsageError&) {
            made_threw = true;
        }
        try {
            (void)tokens.number("spacing.8");
        } catch (const UsageError&) {
            read_threw = true;
        }
    });
    other.join();
    CHECK(made_threw);
    CHECK(read_threw);
    CHECK(tokens.number("spacing.8") == 8); // on the UI thread
}
