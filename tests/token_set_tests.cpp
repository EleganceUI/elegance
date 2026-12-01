// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Building a token set (ELGSPEC-0047.R4, R5): which names and values it takes, and what the default token set is made
// of (ELGSPEC-0047.R2). The values of the default tokens are compared with the token file in design_token_file_tests.

#include "view/tokens.h"

#include <elg/error.h>
#include <elg/tokens.h>

#include <catch2/catch_test_macros.hpp>

#include <algorithm>
#include <cmath>
#include <limits>
#include <string>
#include <utility>

using namespace elg;

namespace {

constexpr float kNaN = std::numeric_limits<float>::quiet_NaN();

} // namespace

TEST_CASE("the default token set has the tokens of the file, with valid names", "[tokens]") {
    const detail::TokenSetData& defaults = detail::default_tokens();
    CHECK(defaults.entries.size() == 60);
    CHECK(std::ranges::is_sorted(defaults.entries, {}, &detail::TokenEntry::name));
    for (const detail::TokenEntry& entry : defaults.entries) {
        INFO(entry.name);
        CHECK(detail::valid_token_name(entry.name));
        CHECK(entry.name.substr(0, entry.name.find('.')) != "app"); // that part is for the tokens of an app
        CHECK(detail::find_token(defaults, entry.name) == &entry);
    }
    CHECK(detail::find_token(defaults, "color.accent") != nullptr);
    CHECK(detail::find_token(defaults, "color.nothing") == nullptr);
    CHECK(detail::find_token(defaults, "radius.pill") != nullptr);
}

TEST_CASE("a token name is lowercase letters, digits, _ and ., in parts that aren't empty", "[tokens]") {
    CHECK(detail::valid_token_name("color.accent"));
    CHECK(detail::valid_token_name("color.tag.1"));
    CHECK(detail::valid_token_name("app"));
    CHECK(detail::valid_token_name("app.my_color_2"));
    CHECK_FALSE(detail::valid_token_name(""));
    CHECK_FALSE(detail::valid_token_name("."));
    CHECK_FALSE(detail::valid_token_name(".app"));
    CHECK_FALSE(detail::valid_token_name("app."));
    CHECK_FALSE(detail::valid_token_name("app..x"));
    CHECK_FALSE(detail::valid_token_name("App.x"));
    CHECK_FALSE(detail::valid_token_name("app.x-y"));
    CHECK_FALSE(detail::valid_token_name("app x"));
    CHECK_FALSE(detail::valid_token_name("app.é"));
}

TEST_CASE("a set takes tokens of every kind, with one value or a value for each color scheme", "[tokens]") {
    TokenSet set;
    CHECK_NOTHROW(set.color("app.a", Color::black).color("app.b", Color::black, Color::white));
    CHECK_NOTHROW(set.fill("app.c", {{Color::black, 0.5f}}).fill("app.d", {{Color::black, 0.5f}}, {{Color::white, 1}}));
    CHECK_NOTHROW(set.opacity("app.e", 0.5f).opacity("app.f", 0, 1));
    CHECK_NOTHROW(set.length("app.g", -4).length("app.h", 1, 2));
    CHECK_NOTHROW(set.font_size("app.i", 13).font_size("app.j", 13, 14));
    CHECK_NOTHROW(set.font_weight("app.k", 450).font_weight("app.l", 100, 900));
    CHECK_NOTHROW(set.shadow("app.m", TokenShadow{}).shadow("app.n", TokenShadow{1, 2, 3}, TokenShadow{4, 5, 6}));
    // A token of the default set, with a value of its kind, and a token whose first part is app alone.
    CHECK_NOTHROW(set.color("color.accent", Color::black));
    CHECK_NOTHROW(set.length("app", 1));
}

TEST_CASE("a token that is not a default token needs a name that starts with app", "[tokens]") {
    TokenSet set;
    CHECK_THROWS_AS(set.color("color.mine", Color::black), UsageError);
    CHECK_THROWS_AS(set.length("applause.size", 1), UsageError); // app is the whole first part
    CHECK_THROWS_AS(set.length("mine", 1), UsageError);
    CHECK_NOTHROW(set.length("app.size", 1));
}

TEST_CASE("a token of a default name can't change its kind", "[tokens]") {
    TokenSet set;
    CHECK_THROWS_AS(set.length("color.accent", 1), UsageError);       // a colour
    CHECK_THROWS_AS(set.color("spacing.4", Color::black), UsageError); // a length
    CHECK_THROWS_AS(set.opacity("fill.button", 0.5f), UsageError);    // a fill
    CHECK_THROWS_AS(set.fill("color.text", {{Color::black, 1}}), UsageError);
    CHECK_THROWS_AS(set.font_size("font.weight.bold", 12), UsageError);
    CHECK_THROWS_AS(set.shadow("radius.pill", TokenShadow{}), UsageError);
    CHECK_NOTHROW(set.fill("color.text_secondary", {{Color::black, 0.5f}})); // a fill, replaced by a fill
}

TEST_CASE("a malformed name is a usage error", "[tokens]") {
    TokenSet set;
    for (const char* name : {"", ".", "app.", "app..x", "App.x", "app.a b", "app.é"}) {
        INFO(name);
        CHECK_THROWS_AS(set.length(name, 1), UsageError);
    }
}

TEST_CASE("a name twice in one set is a usage error, and the set stays as it was", "[tokens]") {
    TokenSet set;
    set.length("app.a", 1);
    CHECK_THROWS_AS(set.length("app.a", 2), UsageError);
    CHECK_THROWS_AS(set.color("app.a", Color::black), UsageError); // of another kind: still the same name
    CHECK_NOTHROW(set.length("app.b", 2));
}

TEST_CASE("a value that can't be read back is a usage error", "[tokens]") {
    TokenSet set;
    CHECK_THROWS_AS(set.opacity("app.o", 1.5f), UsageError);
    CHECK_THROWS_AS(set.opacity("app.o", -0.1f), UsageError);
    CHECK_THROWS_AS(set.opacity("app.o", kNaN), UsageError);
    CHECK_THROWS_AS(set.opacity("app.o", 0.5f, 2), UsageError); // the dark value too
    CHECK_THROWS_AS(set.color("app.c", Color{1.2f, 0, 0, 1}), UsageError);
    CHECK_THROWS_AS(set.color("app.c", Color{0, 0, 0, kNaN}), UsageError);
    CHECK_THROWS_AS(set.length("app.l", kNaN), UsageError);
    CHECK_THROWS_AS(set.length("app.l", std::numeric_limits<float>::infinity()), UsageError);
    CHECK_THROWS_AS(set.font_size("app.s", kNaN), UsageError);
    CHECK_THROWS_AS(set.font_weight("app.w", 99), UsageError);
    CHECK_THROWS_AS(set.font_weight("app.w", 901), UsageError);
    CHECK_THROWS_AS(set.fill("app.f", {}), UsageError); // no layer
    CHECK_THROWS_AS(set.fill("app.f", {{Color::black, 1}}, {}), UsageError);
    CHECK_THROWS_AS(set.fill("app.f", {{Color::black, 2}}), UsageError);
    CHECK_THROWS_AS(set.fill("app.f", {{Color{0, 0, 2, 1}, 1}}), UsageError);
    CHECK_THROWS_AS(set.shadow("app.h", TokenShadow{kNaN, 0, 0}), UsageError);
    CHECK_THROWS_AS(set.shadow("app.h", TokenShadow{0, 0, 0, Color::black, 3}), UsageError);
    // Nothing was added by any of them: all of these names are free still.
    CHECK_NOTHROW(set.opacity("app.o", 0.5f));
    CHECK_NOTHROW(set.color("app.c", Color::black));
    CHECK_NOTHROW(set.length("app.l", 1));
    CHECK_NOTHROW(set.font_size("app.s", 1));
    CHECK_NOTHROW(set.font_weight("app.w", 450));
    CHECK_NOTHROW(set.fill("app.f", {{Color::black, 1}}));
    CHECK_NOTHROW(set.shadow("app.h", TokenShadow{}));
}

TEST_CASE("a set that was moved from is an empty set that can still be added to", "[tokens]") {
    TokenSet first;
    first.length("app.a", 1);
    const TokenSet second = std::move(first);
    (void)second;
    CHECK_NOTHROW(first.length("app.a", 2)); // NOLINT(bugprone-use-after-move,clang-analyzer-cplusplus.Move): that is the case
    CHECK_THROWS_AS(first.length("app.a", 3), UsageError);
}

TEST_CASE("copies of a set don't see what is added to the other", "[tokens]") {
    TokenSet first;
    first.length("app.a", 1);
    TokenSet second = first;
    second.length("app.b", 2);
    CHECK_NOTHROW(first.length("app.b", 3)); // not in the first, though in the second
    CHECK_THROWS_AS(second.length("app.a", 3), UsageError);
    CHECK_THROWS_AS(first.length("app.a", 3), UsageError);
}
