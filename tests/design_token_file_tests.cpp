// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// The default design tokens of the library, each read in both color schemes from the C++ API, against the token file
// they are made from (ELGSPEC-0047.R2, R7). The C API's reads are compared in design_token_file_c_tests.cpp.

#include "design_tokens_json.h"
#include "view/tokens.h"

#include <elg/elegance.h>

#include <catch2/catch_approx.hpp>
#include <catch2/catch_test_macros.hpp>

#include <algorithm>
#include <set>
#include <string>

using namespace elg;
using namespace elg_tests;
using Catch::Approx;

namespace {

EnvironmentValues environment_for(bool dark) {
    EnvironmentValues environment;
    environment.set<ColorSchemeKey>(dark ? ColorScheme::dark : ColorScheme::light);
    return environment;
}

// The file's value of a token in one color scheme: `light` or `dark`, or the token's `value`.
const Json& file_value(const Json& token, bool dark) {
    if (token.has("value")) {
        return token.at("value");
    }
    return token.at(dark ? "dark" : "light");
}

void check_color(const Color& got, const FileColor& want) {
    CHECK(got.r == Approx(want.r).margin(1e-5));
    CHECK(got.g == Approx(want.g).margin(1e-5));
    CHECK(got.b == Approx(want.b).margin(1e-5));
    CHECK(got.a == Approx(want.a).margin(1e-5));
}

} // namespace

TEST_CASE("every default token reads as the token file has it, in both color schemes", "[tokens][file]") {
    const Json file = read_json_file(ELG_TEST_DESIGN_TOKENS);
    const JsonArray& tokens = file.at("tokens").array();
    REQUIRE(tokens.size() == 60);

    std::set<std::string> names;
    for (const Json& token : tokens) {
        const std::string& name = token.at("name").text();
        const std::string& kind = token.at("kind").text();
        INFO(name << " (" << kind << ")");
        names.insert(name);
        for (const bool dark : {false, true}) {
            INFO(std::string(dark ? "dark" : "light"));
            const DesignTokens tokens_in(environment_for(dark));
            if (kind == "colour") {
                check_color(tokens_in.color(name), file_color(file_value(token, dark).text()));
            } else if (kind == "fill") {
                check_color(tokens_in.color(name), file_fill(file_value(token, dark).array()));
            } else if (kind == "opacity" || kind == "length" || kind == "font_size") {
                CHECK(tokens_in.number(name) == Approx(file_value(token, dark).number()).margin(1e-6));
            } else if (kind == "font_weight") {
                CHECK(tokens_in.font_weight(name) == static_cast<int>(file_value(token, dark).number()));
            } else {
                REQUIRE(kind == "shadow");
                const TokenShadow shadow = tokens_in.shadow(name); // the same in both schemes
                CHECK(shadow.x == Approx(token.at("x").number()));
                CHECK(shadow.y == Approx(token.at("y").number()));
                CHECK(shadow.blur == Approx(token.at("blur").number()));
                CHECK(shadow.opacity == Approx(token.at("opacity").number()).margin(1e-6));
                check_color(shadow.color, file_color(token.at("color").text()));
            }
        }
    }

    // The library has no token that the file does not have, and the file has no name that is not valid.
    const detail::TokenSetData& defaults = detail::default_tokens();
    CHECK(defaults.entries.size() == names.size());
    for (const detail::TokenEntry& entry : defaults.entries) {
        INFO(entry.name);
        CHECK(names.contains(entry.name));
        const auto in_file = std::ranges::find_if(tokens, [&](const Json& t) { return t.at("name").text() == entry.name; });
        REQUIRE(in_file != tokens.end());
        CHECK(std::string(detail::kind_name(entry.kind)) == in_file->at("kind").text());
    }
}

TEST_CASE("the shadows have a value that does not depend on the color scheme", "[tokens][file]") {
    const DesignTokens light(environment_for(false));
    const DesignTokens dark(environment_for(true));
    for (const char* name : {"shadow.small", "shadow.window_light", "shadow.window_dark", "shadow.card",
                             "shadow.hairline", "shadow.handle"}) {
        INFO(name);
        const TokenShadow a = light.shadow(name);
        const TokenShadow b = dark.shadow(name);
        CHECK(a.x == b.x);
        CHECK(a.blur == b.blur);
        CHECK(a.opacity == b.opacity);
    }
}
