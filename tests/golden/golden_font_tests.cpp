// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// The test font of the reference drawings: Font::system() is it while the override is set.

#include "text/font_library.h"

#include <elg/error.h>
#include <elg/font.h>

#include <catch2/catch_test_macros.hpp>

#include <filesystem>

using namespace elg;

namespace {

// Clears the override when the test ends, also when an assertion throws.
struct ClearOverride {
    ClearOverride() = default;
    ~ClearOverride() { detail::set_system_font_override({}); }
    ClearOverride(const ClearOverride&) = delete;
    ClearOverride& operator=(const ClearOverride&) = delete;
    ClearOverride(ClearOverride&&) = delete;
    ClearOverride& operator=(ClearOverride&&) = delete;
};

} // namespace

TEST_CASE("the system font is a registered family while the override is set, and the system's after", "[golden][text]") {
    register_font("elg.golden.override", std::filesystem::path(ELG_GOLDEN_FONT_DIR) / "NotoSans-Regular-golden.ttf");
    detail::FontLibrary fonts;
    const ClearOverride clear;
    const detail::FontFace& registered = fonts.resolve(Font::custom("elg.golden.override", 14));
    const detail::FontFace& system_before = fonts.resolve(Font::system(14));
    CHECK(&system_before != &registered);

    detail::set_system_font_override("elg.golden.override");
    CHECK(&fonts.resolve(Font::system(14)) == &registered);
    CHECK(&fonts.resolve(Font::body) == &registered);

    detail::set_system_font_override({});
    CHECK(&fonts.resolve(Font::system(14)) == &system_before);

    detail::set_system_font_override("elg.golden.not-registered");
    CHECK_THROWS_AS(fonts.resolve(Font::system(14)), ResourceError);
    detail::set_system_font_override({});
}
