// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Reference drawings of the text field and area, the rows of a list, menus, popovers and tooltips (see golden.h).

#include "golden.h"
#include "scenes.h"

#include <elg/shapes.h>
#include <elg/styles.h>
#include <elg/views.h>

#include <catch2/catch_test_macros.hpp>

#include <optional>
#include <string>
#include <vector>

using namespace elg;
using namespace elg::golden;

TEST_CASE("text fields: empty with a placeholder, and with text", "[golden][text-field]") {
    check_states({"text_field.empty", [](bool disabled) {
                      const State<std::string> text{std::string()};
                      return top_leading(maybe_disabled(TextField("Name", text.binding()).frame(160, 32), disabled));
                  }});
    check_states({"text_field.text", [](bool disabled) {
                      const State<std::string> text{std::string("Hello")};
                      return top_leading(maybe_disabled(TextField("Name", text.binding()).frame(160, 32), disabled));
                  }});
}

TEST_CASE("text areas: empty with a placeholder, and with two lines", "[golden][text-field]") {
    constexpr Size window{200, 100};
    check_states({"text_area.empty", [](bool disabled) {
                      const State<std::string> text{std::string()};
                      return top_leading(maybe_disabled(TextArea("Notes", text.binding()).frame(160, 80), disabled));
                  },
                  kInside, kInside, window});
    check_states({"text_area.text", [](bool disabled) {
                      const State<std::string> text{std::string("First line\nSecond line")};
                      return top_leading(maybe_disabled(TextArea("Notes", text.binding()).frame(160, 80), disabled));
                  },
                  kInside, kInside, window});
}

TEST_CASE("list rows: selected, hovered and focused", "[golden][row]") {
    constexpr Size window{200, 120};
    const auto list = [](std::optional<int> selected) {
        return [selected](bool disabled) {
            const State<std::optional<int>> selection(selected);
            const std::vector<int> items{0, 1, 2};
            return top_leading(maybe_disabled(
                LazyVStack({.spacing = 0},
                           ForEach(items, [](int id) { return id; },
                                   [](int id) { return Text("Row " + std::to_string(id + 1)).frame({.max_width = infinity}); }))
                    .selection(selection.binding())
                    .frame(180, 100),
                disabled));
        };
    };
    check_states({"row.none", list(std::nullopt), {20, 14}, {20, 14}, window});
    check_states({"row.second", list(1), {20, 14}, {20, 14}, window});
}

TEST_CASE("menus: the panel with every kind of item, and the menu button", "[golden][menu]") {
    constexpr Size window{240, 260};
    const auto panel = [](bool disabled) {
        return top_leading(maybe_disabled(
            Menu(MenuItem("Open", [] {}, {.shortcut = "Ctrl+O"}),
                 MenuItem("Show toolbar", [] {}, {.checked = constant(true)}),
                 MenuItem("Hide sidebar", [] {}, {.checked = constant(false)}), Separator(),
                 MenuItem("Delete", [] {}, {.destructive = true}), MenuItem("Unavailable", [] {}).disabled(),
                 Submenu("More", [] { return Menu(MenuItem("Inner", [] {})); })),
            disabled));
    };
    check_states({"menu.panel", panel, {20, 20}, {20, 20}, window});
    check("menu.panel.destructive.hover", [&] { return panel(false); }, window, {.hover = Point{20, 128}});
    check("menu.panel.submenu.hover", [&] { return panel(false); }, window, {.hover = Point{20, 196}});
    check_states({"menu.button", [](bool disabled) {
                      return top_leading(
                          maybe_disabled(MenuButton("File", [] { return Menu(MenuItem("Open", [] {})); }), disabled));
                  }});
}

// Floating content is placed in the area of the layer it opens in, which is as large as the view that fills it: a scene
// with floating content fills its window, as an app's root does.
constexpr Size kFloatingWindow{240, 160};

namespace {

View filling(View view) {
    return top_leading(std::move(view)).frame(kFloatingWindow.width, kFloatingWindow.height);
}

} // namespace

TEST_CASE("popovers and tooltips open inside the window", "[golden][popover]") {
    constexpr Size window = kFloatingWindow;
    check("popover.open", [] {
        const State<bool> shown(true);
        return filling(Button("Anchor", [] {})
                               .popover(shown.binding(), [] { return Text("Popover content"); },
                                        {.boundary = FloatingBoundary::window}));
    }, window);
    check("popover.open.unpadded", [] {
        const State<bool> shown(true);
        return filling(Button("Anchor", [] {})
                               .popover(shown.binding(), [] { return Text("Popover content"); },
                                        {.boundary = FloatingBoundary::window, .padded = false}));
    }, window);
    check("tooltip.shown", [] {
        return filling(Button("Anchor", [] {}).tooltip("A short hint", {.boundary = FloatingBoundary::window, .delay = 0}));
    }, window, {.hover = Point{kFloatingWindow.width / 2, kFloatingWindow.height / 2}}); // on the anchor, in the middle
    check("tooltip.hidden", [] {
        return filling(Button("Anchor", [] {}).tooltip("A short hint", {.boundary = FloatingBoundary::window, .delay = 0}));
    }, window);
}
