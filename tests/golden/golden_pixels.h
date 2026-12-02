// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_TESTS_GOLDEN_GOLDEN_PIXELS_H
#define ELG_TESTS_GOLDEN_GOLDEN_PIXELS_H

// The images of the golden scenes. With ELG_GOLDEN_PIXELS set, the scenes are also drawn by the GPU into images, and
// compared with the PNG files under tests/golden/data/images (which are only made from what the Linux GPU job uploads; see
// tests/golden/data/README.md). The images depend
// on the rasterizer that drew them: they are recorded from, and compared on, the Linux GPU job (Mesa's lavapipe), which
// runs the golden tests with ELG_GOLDEN_PIXELS set; nothing else does.

#include "display/display_list.h"
#include "text/text_system.h"

#include <elg/environment.h>
#include <elg/geometry.h>

#include <string>
#include <string_view>

namespace elg::golden {

// Whether the scenes are drawn into images too.
[[nodiscard]] bool pixels_enabled();

// Draws `list` (in a window of `window` points) with the GPU, and compares the image with the file recorded for it, or
// records it. Returns what is wrong, or an empty string. The glyphs of `text` are the ones the list's text uses.
[[nodiscard]] std::string check_pixels(std::string_view name, ColorScheme scheme, const detail::DisplayList& list,
                                       Size window, detail::TextSystem& text);

} // namespace elg::golden

#endif // ELG_TESTS_GOLDEN_GOLDEN_PIXELS_H
