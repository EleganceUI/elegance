// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Reference drawings of navigation, split views, scrolling, separators and the stacks' and grids' default spacing,
// window controls, styled text and the focus ring (see golden.h).

#include "golden.h"
#include "scenes.h"

#include <elg/grid.h>
#include <elg/navigation.h>
#include <elg/platform.h>
#include <elg/shapes.h>
#include <elg/styles.h>
#include <elg/text.h>
#include <elg/views.h>
#include <elg/window.h>

#include <catch2/catch_test_macros.hpp>

#include <string>
#include <vector>

using namespace elg;
using namespace elg::golden;

namespace {

constexpr Size kPage{240, 160};
// Wide enough for the title between the bar's back button and its edge, and for the columns' ideal widths.
constexpr Size kNavigation{360, 160};
constexpr Size kTwoColumns{520, 160};
constexpr Size kThreeColumns{800, 160};
const Color kRed = Color::rgb(255, 59, 48);
const Color kGreen = Color::rgb(52, 199, 89);
const Color kBlue = Color::rgb(10, 132, 255);

} // namespace

TEST_CASE("navigation: the bar at the root and with a page pushed", "[golden][navigation]") {
    const auto stack = [](const std::vector<int>& routes) {
        return [routes] {
            const State<std::vector<int>> path(routes);
            return NavigationStack<int>(
                       path, Text("Home"), [](const int& route) { return Text("Page " + std::to_string(route)); },
                       {.root_title = "Inbox", .title = [](const int& route) { return "Page " + std::to_string(route); },
                        .transition = PageTransition::none})
                .navigation_stack_style(BarNavigationStackStyle{});
        };
    };
    check("navigation.root", stack({}), kNavigation);
    check("navigation.pushed", stack({1}), kNavigation);
    check("navigation.pushed.back.focus", stack({1}), kNavigation, {.tab_focus = true});
}

TEST_CASE("split views: horizontal, vertical and navigation, the divider at rest and hovered", "[golden][split]") {
    const auto side = [](const char* name) { return Text(name).frame({.max_width = infinity, .max_height = infinity}); };
    check("split.horizontal", [&] { return HSplitView(side("Left"), side("Right")).frame(kPage.width, kPage.height); }, kPage);
    check("split.horizontal.hover", [&] { return HSplitView(side("Left"), side("Right")).frame(kPage.width, kPage.height); },
          kPage, {.hover = Point{27.4f, 80}});
    check("split.vertical", [&] { return VSplitView(side("Top"), side("Bottom")).frame(kPage.width, kPage.height); }, kPage);
    check("split.navigation.two",
          [&] { return NavigationSplitView(side("Sidebar"), side("Detail")).frame(kTwoColumns.width, kTwoColumns.height); },
          kTwoColumns);
    check("split.navigation.three",
          [&] {
              return NavigationSplitView(side("Sidebar"), side("Content"), side("Detail"))
                  .frame(kThreeColumns.width, kThreeColumns.height);
          },
          kThreeColumns);
}

TEST_CASE("scroll views: the indicators while the pointer is over them", "[golden][scroll]") {
    const auto content = [](bool horizontal) {
        const std::vector<int> lines{0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11};
        const float width = horizontal ? 400.f : 160.f;
        return VStack({.spacing = 0},
                      ForEach(lines, [](int id) { return id; },
                              [width](int id) { return Text("Line " + std::to_string(id + 1)).frame(width, 24); }))
            .frame(width, 288);
    };
    check("scroll.vertical", [&] { return top_leading(ScrollView(content(false)).frame(180, 100)); }, kWindow);
    check("scroll.vertical.hover", [&] { return top_leading(ScrollView(content(false)).frame(180, 100)); }, kWindow,
          {.hover = Point{90, 50}});
    check("scroll.both.hover",
          [&] { return top_leading(ScrollView({.axes = ScrollAxes::both}, content(true)).frame(180, 100)); },
          kWindow, {.hover = Point{90, 50}});
}

TEST_CASE("separators, stack spacing and grids", "[golden][layout]") {
    const auto box = [](Color color) { return Rectangle().fill(color).frame(40, 20); };
    check("separator.horizontal", [] { return top_leading(VStack({.spacing = 4}, Text("Above"), Separator(), Text("Below")).frame(120, 60)); },
          kWindow);
    check("separator.vertical", [] { return top_leading(HStack({.spacing = 4}, Text("Left"), Separator(Axis::vertical), Text("Right")).frame(160, 30)); },
          kWindow);
    check("stack.default_spacing", [&] {
        return top_leading(VStack(HStack(box(kRed), box(kGreen), box(kBlue)),
                                  HStack(box(kBlue), box(kRed), box(kGreen))));
    }, kWindow);
    check("stack.lazy.separators", [] {
        const std::vector<int> items{0, 1, 2};
        return top_leading(LazyVStack({.separators = StackSeparators{}},
                                      ForEach(items, [](int id) { return id; }, [](int id) { return Text("Item " + std::to_string(id)); }))
                               .frame(180, 100));
    }, kWindow);
    check("grid.default_spacing", [&] {
        return top_leading(VGrid({.columns = {GridItem::flexible(), GridItem::flexible()}},
                                 box(kRed), box(kGreen), box(kBlue), box(kRed)));
    }, kWindow);
}

TEST_CASE("window controls: the caption buttons and the traffic lights", "[golden][window]") {
    // WindowControlsStyle::automatic depends on the platform, so both styles are asked for.
    const auto controls = [](WindowControlsStyle style) {
        return [style] { return top_leading(HStack(Spacer(), WindowControls({.style = style})).frame(kWindow.width, 40)); };
    };
    // The caption glyphs come from Segoe MDL2 where Windows has it, and from the built-in icons elsewhere: Windows has
    // references of its own.
    const std::string caption = current_platform() == Platform::windows ? "window_controls.caption.windows" : "window_controls.caption";
    check(caption, controls(WindowControlsStyle::caption), kWindow);
    check(caption + ".hover", controls(WindowControlsStyle::caption), kWindow, {.hover = Point{kWindow.width - 20, 12}});
    check(caption + ".pressed", controls(WindowControlsStyle::caption), kWindow, {.press = Point{kWindow.width - 20, 12}});
    check("window_controls.traffic_lights", controls(WindowControlsStyle::traffic_lights), kWindow);
    check("window_controls.traffic_lights.pressed", controls(WindowControlsStyle::traffic_lights), kWindow, {.press = Point{142, 20}});
}

TEST_CASE("styled text: background, underline and strikethrough runs", "[golden][text]") {
    check("styled_text.runs", [] {
        return top_leading(StyledText({{.text = "Plain "},
                                       {.text = "marked", .style = {.background = Color::rgb(255, 214, 10)}},
                                       {.text = " underlined", .style = {.underline = true}},
                                       {.text = " struck", .style = {.strikethrough = true}},
                                       {.text = " bold", .style = {.weight = Weight::bold}}})
                               .frame(190, 50));
    }, kWindow);
}

TEST_CASE("the focus ring of a slider and of a button", "[golden][focus]") {
    check("focus.slider", [] {
        const State<float> position(0.5f);
        return top_leading(Slider(position.binding()).frame(180, 24));
    }, kWindow, {.tab_focus = true});
}
