// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// The default design tokens of the library, each read in both color schemes from the C API, against the token file they
// are made from (ELGSPEC-0047.R2, R7). The C++ API's reads are compared in design_token_file_tests.cpp.

#include "design_tokens_json.h"

#include <elg/elegance.h>

#include <catch2/catch_approx.hpp>
#include <catch2/catch_test_macros.hpp>

#include <cstdint>
#include <cstring>
#include <string>

#include "shim.h"

using namespace elg;
using namespace elg_tests;
using Catch::Approx;

extern "C" {
EnvironmentValues* elg_env_new();
void elg_env_free(EnvironmentValues* environment);
void elg_env_set_color_scheme(EnvironmentValues* environment, ElgProp value);
bool elg_env_get_token_color(const EnvironmentValues* environment, ElgStr name, ElgColor* value);
bool elg_env_get_token_number(const EnvironmentValues* environment, ElgStr name, float* value);
bool elg_env_get_token_font_weight(const EnvironmentValues* environment, ElgStr name, int32_t* value);
bool elg_env_get_token_shadow(const EnvironmentValues* environment, ElgStr name, float* x, float* y, float* blur,
                              ElgColor* color, float* opacity);
}

namespace {

void check_color(const ElgColor& got, const FileColor& want) {
    CHECK(got.r == Approx(want.r).margin(1e-5));
    CHECK(got.g == Approx(want.g).margin(1e-5));
    CHECK(got.b == Approx(want.b).margin(1e-5));
    CHECK(got.a == Approx(want.a).margin(1e-5));
}

} // namespace

TEST_CASE("every default token reads as the token file has it from the C API, in both color schemes",
          "[c-api][tokens][file]") {
    const Json file = read_json_file(ELG_TEST_DESIGN_TOKENS);
    for (const bool dark : {false, true}) {
        EnvironmentValues* const environment = elg_env_new();
        REQUIRE(environment);
        const int32_t scheme = dark ? 1 : 0;
        elg_env_set_color_scheme(environment, {.kind = 0, .theme = 0, .value = &scheme, .fn = {}});
        for (const Json& token : file.at("tokens").array()) {
            const std::string& text = token.at("name").text();
            const std::string& kind = token.at("kind").text();
            INFO(text << " (" << kind << ")" << (dark ? " dark" : " light"));
            const ElgStr name{text.data(), text.size()};
            // A shadow has its fields in the token itself, for both schemes.
            const Json& value = token.has("value")   ? token.at("value")
                                : token.has("light") ? token.at(dark ? "dark" : "light")
                                                     : token;
            ElgColor color{};
            float number = 0;
            int32_t weight = 0;
            if (kind == "colour") {
                REQUIRE(elg_env_get_token_color(environment, name, &color));
                check_color(color, file_color(value.text()));
            } else if (kind == "fill") {
                REQUIRE(elg_env_get_token_color(environment, name, &color));
                check_color(color, file_fill(value.array()));
            } else if (kind == "opacity" || kind == "length" || kind == "font_size") {
                REQUIRE(elg_env_get_token_number(environment, name, &number));
                CHECK(number == Approx(value.number()).margin(1e-6));
            } else if (kind == "font_weight") {
                REQUIRE(elg_env_get_token_font_weight(environment, name, &weight));
                CHECK(weight == static_cast<int32_t>(value.number()));
            } else {
                REQUIRE(kind == "shadow");
                float x = 0;
                float y = 0;
                float blur = 0;
                float opacity = 0;
                REQUIRE(elg_env_get_token_shadow(environment, name, &x, &y, &blur, &color, &opacity));
                CHECK(x == Approx(token.at("x").number()));
                CHECK(y == Approx(token.at("y").number()));
                CHECK(blur == Approx(token.at("blur").number()));
                CHECK(opacity == Approx(token.at("opacity").number()).margin(1e-6));
                check_color(color, file_color(token.at("color").text()));
            }
        }
        elg_env_free(environment);
    }
}
