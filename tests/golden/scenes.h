// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_TESTS_GOLDEN_SCENES_H
#define ELG_TESTS_GOLDEN_SCENES_H

// What the scene files share: a window of a usual size, the view in its top-left corner, and the states a control
// can be drawn in.

#include "golden.h"

#include <elg/views.h>

#include <functional>
#include <string>
#include <utility>

namespace elg::golden {

inline constexpr Size kWindow{200, 60};
inline constexpr Point kInside{12, 12};

inline View top_leading(View view) {
    return ZStack({.alignment = Alignment::top_leading}, std::move(view));
}

inline View maybe_disabled(const View& view, bool disabled) {
    return disabled ? view.disabled(true) : view;
}

// A control's states: `make(disabled)` is the scene, and the pointer goes to `hover` or `press`. A control with no look
// for the pointer resting on it (the check box) draws its hover as its rest.
struct States {
    std::string name;
    std::function<View(bool disabled)> make;
    Point hover = kInside;
    Point press = kInside;
    Size window = kWindow;
};

inline void check_states(const States& s) {
    check(s.name + ".rest", [&] { return s.make(false); }, s.window);
    check(s.name + ".hover", [&] { return s.make(false); }, s.window, {.hover = s.hover});
    check(s.name + ".pressed", [&] { return s.make(false); }, s.window, {.press = s.press});
    check(s.name + ".focus", [&] { return s.make(false); }, s.window, {.tab_focus = true});
    check(s.name + ".disabled", [&] { return s.make(true); }, s.window);
}

} // namespace elg::golden

#endif // ELG_TESTS_GOLDEN_SCENES_H
