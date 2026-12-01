// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_TESTS_GOLDEN_DISPLAY_DUMP_H
#define ELG_TESTS_GOLDEN_DISPLAY_DUMP_H

// A display list as text, and the comparison of two such texts. Display lists are built without a GPU, so the
// dumps of the built-in controls can be compared on every machine; identical lists draw identical images.

#include "display/display_list.h"

#include <optional>
#include <string>
#include <string_view>

namespace elg::golden {

// One line per command, fixed field order, numbers with a fixed number of decimals. Glyph commands
// carry their quad and color but not their atlas coordinates, which depend on the order the glyphs were drawn in.
[[nodiscard]] std::string dump(const detail::DisplayList& list);

// The value of an environment variable, if it is set (getenv is deprecated in the Microsoft runtime).
[[nodiscard]] std::optional<std::string> environment_variable(const char* name);

// How far two numbers of a dump may differ and still be the same. Colors are compared in components (0...1), the
// rest in points. The classic token file stores colors with 8 bits per component, so a color may differ from the old
// code's float by up to 0.0016.
struct Tolerance {
    double geometry = 0.01;
    double color = 0.002;
};

// The defaults, or what ELG_GOLDEN_GEOMETRY_TOLERANCE and ELG_GOLDEN_COLOR_TOLERANCE say.
[[nodiscard]] Tolerance tolerance();

// An empty string when `actual` is `expected` within `allowed`; else the first difference, as a line of text.
[[nodiscard]] std::string compare(std::string_view expected, std::string_view actual, const Tolerance& allowed);

} // namespace elg::golden

#endif // ELG_TESTS_GOLDEN_DISPLAY_DUMP_H
