// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// The comparison of two dumps: what is the same within the tolerance, and what is not.

#include "display_dump.h"

#include <catch2/catch_test_macros.hpp>

#include <string>

using namespace elg::golden;

namespace {

const Tolerance kTolerance{.geometry = 0.01, .color = 0.002};

std::string rect(const std::string& rect_values, const std::string& fill) {
    return "list clear=1.0000,1.0000,1.0000,1.0000 scale=1.000\nrect rect=" + rect_values +
           " radii=0.000,0.000,0.000,0.000 fill=" + fill + " border=0.0000,0.0000,0.0000,0.0000 border_width=0.000\n";
}

} // namespace

TEST_CASE("dumps that differ by no more than the tolerance are the same", "[golden][dump]") {
    const std::string base = rect("10.000,20.000,30.000,40.000", "0.5000,0.5000,0.5000,1.0000");
    CHECK(compare(base, base, kTolerance).empty());
    CHECK(compare(base, rect("10.009,20.000,30.000,40.000", "0.5000,0.5000,0.5000,1.0000"), kTolerance).empty());
    CHECK(compare(base, rect("10.000,20.000,30.000,40.000", "0.5019,0.5000,0.5000,1.0000"), kTolerance).empty());
    // The same file with CR LF line endings.
    std::string crlf;
    for (const char c : base) {
        crlf += c == '\n' ? std::string("\r\n") : std::string(1, c);
    }
    CHECK(compare(crlf, base, kTolerance).empty());
}

TEST_CASE("dumps that differ by more than the tolerance, or in anything else, are not", "[golden][dump]") {
    const std::string base = rect("10.000,20.000,30.000,40.000", "0.5000,0.5000,0.5000,1.0000");
    // A geometry and a color just past the tolerance; the sign of a number.
    CHECK_FALSE(compare(base, rect("10.020,20.000,30.000,40.000", "0.5000,0.5000,0.5000,1.0000"), kTolerance).empty());
    CHECK_FALSE(compare(base, rect("10.000,20.000,30.000,40.000", "0.5030,0.5000,0.5000,1.0000"), kTolerance).empty());
    CHECK_FALSE(compare(base, rect("-10.000,20.000,30.000,40.000", "0.5000,0.5000,0.5000,1.0000"), kTolerance).empty());
    // A number that isn't one: not a match for the number it replaces.
    CHECK_FALSE(compare(base, rect("nan,20.000,30.000,40.000", "0.5000,0.5000,0.5000,1.0000"), kTolerance).empty());
    CHECK_FALSE(compare(base, rect("inf,20.000,30.000,40.000", "0.5000,0.5000,0.5000,1.0000"), kTolerance).empty());
    CHECK_FALSE(compare(base, rect("10.000x,20.000,30.000,40.000", "0.5000,0.5000,0.5000,1.0000"), kTolerance).empty());
    // A number missing from a list, a field missing, a line missing, another command.
    CHECK_FALSE(compare(base, rect("10.000,20.000,30.000", "0.5000,0.5000,0.5000,1.0000"), kTolerance).empty());
    CHECK_FALSE(compare(base, base + base, kTolerance).empty());
    std::string no_border = base;
    no_border.erase(no_border.find(" border="));
    no_border += "\n";
    CHECK_FALSE(compare(base, no_border, kTolerance).empty());
    std::string other = base;
    other.replace(other.find("rect rect="), 4, "glyph");
    CHECK_FALSE(compare(base, other, kTolerance).empty());
}
