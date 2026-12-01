// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Replacing design tokens below a view (ELGSPEC-0047.R4, R5, R7): View::tokens() and what the views inside read.

#include "view/view_node.h"

#include <elg/elegance.h>

#include <catch2/catch_test_macros.hpp>

#include <atomic>
#include <exception>
#include <latch>
#include <map>
#include <optional>
#include <string>
#include <thread>
#include <utility>
#include <vector>

using namespace elg;

namespace {

// What a component read in its build: the number of "spacing.8", the color of "app.color" (or that it failed),
// and "color.accent" in the scheme of its environment.
struct Seen {
    std::optional<float> spacing;
    std::optional<Color> app_color;
    std::optional<Color> accent;
    bool app_color_failed = false;
};

struct Probe {
    Seen* seen;
    [[nodiscard]] View body() const {
        const DesignTokens tokens;
        seen->spacing = tokens.number("spacing.8");
        seen->accent = tokens.color("color.accent");
        try {
            seen->app_color = tokens.color("app.color");
        } catch (const UsageError&) {
            seen->app_color_failed = true;
        }
        return EmptyView();
    }
};

// Builds `view` as a window would: the views inside get their body run.
void build(const View& view) {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    const auto root = detail::lower(view, {});
}

constexpr Color kUnread{9, 9, 9, 9}; // what a color that was not read is taken as

bool same(const Color& a, const Color& b) {
    return a.r == b.r && a.g == b.g && a.b == b.b && a.a == b.a;
}

} // namespace

TEST_CASE("views inside see the tokens that a view above replaced", "[tokens][modifier]") {
    TokenSet outer;
    outer.length("spacing.8", 100).color("app.color", Color{1, 0, 0, 1});
    TokenSet inner;
    inner.length("spacing.8", 200);

    Seen plain;
    Seen replaced;
    Seen nested;
    Seen nested_dark;
    build(VStack(View(Probe{&plain}),
                 VStack(View(Probe{&replaced})).tokens(outer),
                 VStack(VStack(View(Probe{&nested})).tokens(inner)).tokens(outer),
                 VStack(VStack(View(Probe{&nested_dark})).tokens(inner)).tokens(outer).color_scheme(ColorScheme::dark)));

    CHECK(plain.spacing == 8);          // outside any replacement: the default
    CHECK(plain.app_color_failed);      // and no token of the app's
    CHECK(replaced.spacing == 100);
    CHECK(replaced.app_color.has_value());
    CHECK(same(replaced.app_color.value_or(kUnread), Color{1, 0, 0, 1}));
    CHECK(nested.spacing == 200);       // the nearest replacement counts
    CHECK(nested.app_color.has_value());   // and a token only the outer set has keeps its value
    CHECK(same(nested.app_color.value_or(kUnread), Color{1, 0, 0, 1}));
    CHECK(nested_dark.spacing == 200);
    // The default accent differs between the schemes: the scheme of the environment of the view decides.
    REQUIRE(plain.accent.has_value());
    REQUIRE(nested_dark.accent.has_value());
    CHECK_FALSE(same(plain.accent.value_or(kUnread), nested_dark.accent.value_or(kUnread)));
}

TEST_CASE("a token of an app has a value for each color scheme", "[tokens][modifier]") {
    TokenSet set;
    set.color("app.color", Color{1, 0, 0, 1}, Color{0, 0, 1, 1});

    Seen light;
    Seen dark;
    build(VStack(VStack(View(Probe{&light})).tokens(set),
                 VStack(View(Probe{&dark})).tokens(set).color_scheme(ColorScheme::dark)));
    REQUIRE(light.app_color.has_value());
    REQUIRE(dark.app_color.has_value());
    CHECK(same(light.app_color.value_or(kUnread), Color{1, 0, 0, 1}));
    CHECK(same(dark.app_color.value_or(kUnread), Color{0, 0, 1, 1}));
}

TEST_CASE("a token that an app added can't change its kind below the set that added it", "[tokens][modifier]") {
    TokenSet outer;
    outer.length("app.size", 1);
    TokenSet inner;
    inner.color("app.size", Color::black);
    TokenSet other;
    other.color("app.other", Color::black);
    Seen seen;
    // Calling tokens() is fine: it is when the views below are built that it fails.
    CHECK_NOTHROW(VStack(View(Probe{&seen})).tokens(inner));
    CHECK_THROWS_AS(build(VStack(VStack(View(Probe{&seen})).tokens(inner)).tokens(outer)), UsageError);
    CHECK_NOTHROW(build(VStack(VStack(View(Probe{&seen})).tokens(other)).tokens(outer)));
    CHECK_NOTHROW(build(VStack(View(Probe{&seen})).tokens(inner))); // nothing above has it
}

TEST_CASE("a set that was moved from replaces nothing", "[tokens][modifier]") {
    TokenSet set;
    set.length("spacing.8", 100);
    const TokenSet taken = std::move(set);
    (void)taken;
    Seen seen;
    CHECK_NOTHROW(build(VStack(View(Probe{&seen})).tokens(set))); // NOLINT(bugprone-use-after-move,clang-analyzer-cplusplus.Move): that is the case
    CHECK(seen.spacing == 8);
}

TEST_CASE("a set that follows state replaces tokens as the state changes", "[tokens][modifier]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    State<TokenSet> set(TokenSet{});
    float spacing_when_read = 0;
    struct Reader {
        float* out;
        [[nodiscard]] View body() const {
            const DesignTokens tokens;
            effect([tokens, out = out] { *out = tokens.number("spacing.8"); });
            return EmptyView();
        }
    };
    const auto root = detail::lower(VStack(View(Reader{&spacing_when_read})).tokens(set), {});
    CHECK(spacing_when_read == 8);
    TokenSet replaced;
    replaced.length("spacing.8", 30);
    set = replaced;
    detail::flush_effects();
    CHECK(spacing_when_read == 30);
    set = TokenSet{};
    detail::flush_effects();
    CHECK(spacing_when_read == 8);
}

TEST_CASE("building views below tokens from state doesn't subscribe what builds them to the state", "[tokens][modifier]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    const State<TokenSet> set(TokenSet{});
    int builds = 0;
    // The views are built inside an effect, as a component's body is: reading the set while they are built must not
    // make that effect run again when the set changes.
    effect([&] {
        ++builds;
        const auto root = detail::lower(VStack(EmptyView()).tokens(set), {});
    });
    CHECK(builds == 1);
    TokenSet replaced;
    replaced.length("spacing.8", 30);
    set = replaced;
    detail::flush_effects();
    CHECK(builds == 1);
}

TEST_CASE("tokens are applied to environments from several threads at once", "[tokens][modifier][threads]") {
    // No App runs and no views are built: a program may apply tokens to environments of its own, as the C API's
    // callers do. Applying them must not write what the runtime of the UI thread keeps.
    constexpr int kThreads = 8;
    constexpr int kRounds = 400;
    std::vector<std::thread> threads;
    threads.reserve(kThreads);
    std::atomic<int> failures{0};
    std::latch start(kThreads); // they all start applying at once
    for (int t = 0; t < kThreads; ++t) {
        threads.emplace_back([&] {
            start.arrive_and_wait();
            for (int round = 0; round < kRounds; ++round) {
                try {
                    TokenSet set;
                    set.length("spacing.8", static_cast<float>(round));
                    EnvironmentValues environment;
                    TokensModifier(set).apply(environment);
                    TokensModifier(TokenSet{}).apply(environment);
                    if (DesignTokens(environment).number("spacing.8") != static_cast<float>(round)) {
                        ++failures;
                    }
                } catch (const std::exception&) {
                    ++failures; // not to end the process: it is a failure of the test
                }
            }
        });
    }
    for (std::thread& thread : threads) {
        thread.join();
    }
    CHECK(failures == 0);
}
