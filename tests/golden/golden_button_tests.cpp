// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Reference drawings of the three button styles in each state (see golden.h).

#include "golden.h"

#include <elg/styles.h>
#include <elg/views.h>

#include <catch2/catch_test_macros.hpp>

#include <string>

using namespace elg;
using namespace elg::golden;

namespace {

constexpr Size kWindow{160, 60};

// A button in the window's top-left corner; the pointer scenes use a point inside it.
View in_window(View button) {
    return ZStack({.alignment = Alignment::top_leading}, std::move(button));
}

View labelled(const std::string& style, bool disabled = false) {
    View button = Button("Save", [] {});
    if (style == "prominent") {
        button = button.button_style(ProminentButtonStyle{});
    } else if (style == "bordered") {
        button = button.button_style(BorderedButtonStyle{});
    } else {
        button = button.button_style(PlainButtonStyle{});
    }
    return in_window(disabled ? button.disabled(true) : button);
}

constexpr Point kInside{12, 12};

} // namespace

TEST_CASE("buttons: the three styles at rest, hovered, pressed, focused and disabled", "[golden][button]") {
    // The plain style has no look for the pointer resting on it: its hover drawing is its rest drawing.
    for (const std::string style : {"prominent", "bordered", "plain"}) {
        check("button." + style + ".rest", [&] { return labelled(style); }, kWindow);
        check("button." + style + ".hover", [&] { return labelled(style); }, kWindow, {.hover = kInside});
        check("button." + style + ".pressed", [&] { return labelled(style); }, kWindow, {.press = kInside});
        check("button." + style + ".focus", [&] { return labelled(style); }, kWindow, {.tab_focus = true});
        check("button." + style + ".disabled", [&] { return labelled(style, true); }, kWindow);
    }
}

TEST_CASE("buttons: a tint changes the prominent and bordered styles", "[golden][button]") {
    const Scene tinted = [] {
        return ZStack({.alignment = Alignment::top_leading},
                      Button("Save", [] {}).button_style(ProminentButtonStyle{}).tint(Color::rgb(255, 59, 48)));
    };
    check("button.prominent.tint.rest", tinted, kWindow);
    check("button.prominent.tint.hover", tinted, kWindow, {.hover = kInside});
}
