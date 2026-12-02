// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_TESTS_GOLDEN_GOLDEN_H
#define ELG_TESTS_GOLDEN_GOLDEN_H

// Reference drawings of the built-in controls. A scene is a view in a window of a given size, in a color scheme, with
// the pointer, a press or the keyboard focus on it; its display list is dumped (display_dump.h) and compared with the
// file recorded for it. The text is set in one checked-in font, so that the dumps are the same on every machine.
//
// Recording: run the tests with ELG_GOLDEN_RECORD set to anything; the dumps are written to the reference folder
// (tests/golden/data/reference) instead of compared.

#include <elg/environment.h>
#include <elg/events.h>
#include <elg/geometry.h>
#include <elg/view.h>

#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <string_view>

namespace elg::detail {
class DisplayList;
struct TextSystem;
} // namespace elg::detail

namespace elg::golden {

// What happens to the scene before it is drawn.
struct Interaction {
    std::optional<Point> hover; // the pointer rests here
    std::optional<Point> press; // the pointer is pressed (and held) here
    bool tab_focus = false;     // Tab is pressed once: the first focusable view takes keyboard focus
    bool at_first_frame = false; // draw the first frame at the fixed time, for a scene that animates forever
};

// What a scene is: a function that makes the view. It runs inside the scene's own reactive scope, so the view can
// own State.
using Scene = std::function<View()>;

// Draws the scene in a window of `window` points, in `scheme`, after `interaction`; returns the dump of its display list.
// Each scene has a text system of its own, so that where its glyphs are in the atlas (and so how the GPU samples them)
// is the same whichever scenes ran before it. With `list` and `text`, also gives the display list the dump is of, and
// the text system its glyphs are in.
[[nodiscard]] std::string paint(const Scene& scene, Size window, ColorScheme scheme, const Interaction& interaction = {},
                                detail::DisplayList* list = nullptr, std::unique_ptr<detail::TextSystem>* text = nullptr);

// Draws the scene in both color schemes, and compares each with its reference file, `<name>.light.txt` and
// `<name>.dark.txt`, or records them. A difference fails the running test case.
void check(std::string_view name, const Scene& scene, Size window, const Interaction& interaction = {});

} // namespace elg::golden

#endif // ELG_TESTS_GOLDEN_GOLDEN_H
