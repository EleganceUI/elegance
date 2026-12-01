// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Reference drawings of the switch, check box, number input, slider, picker and progress views in each state (see
// golden.h).

#include "golden.h"

#include <elg/styles.h>
#include <elg/views.h>

#include <catch2/catch_test_macros.hpp>

#include <functional>
#include <optional>
#include <string>
#include <utility>

using namespace elg;
using namespace elg::golden;

namespace {

constexpr Size kWindow{200, 60};
constexpr Point kInside{12, 12};

View top_leading(View view) {
    return ZStack({.alignment = Alignment::top_leading}, std::move(view));
}

// The states every control can be in (a control with no look for the pointer resting on it, such as the check box,
// draws its hover as its rest): `make(disabled)` is the scene, built with the control's value as given.
struct States {
    std::string name;
    std::function<View(bool disabled)> make;
    Point hover = kInside;
    Point press = kInside;
};

void check_states(const States& s) {
    check(s.name + ".rest", [&] { return s.make(false); }, kWindow);
    check(s.name + ".hover", [&] { return s.make(false); }, kWindow, {.hover = s.hover});
    check(s.name + ".pressed", [&] { return s.make(false); }, kWindow, {.press = s.press});
    check(s.name + ".focus", [&] { return s.make(false); }, kWindow, {.tab_focus = true});
    check(s.name + ".disabled", [&] { return s.make(true); }, kWindow);
}

View maybe_disabled(const View& view, bool disabled) {
    return disabled ? view.disabled(true) : view;
}

} // namespace

TEST_CASE("switches: off and on, with and without a label", "[golden][switch]") {
    for (const bool on : {false, true}) {
        const std::string value = on ? "on" : "off";
        check_states({"switch." + value, [on](bool disabled) {
                          const State<bool> is_on(on);
                          return top_leading(maybe_disabled(Toggle(is_on.binding()), disabled));
                      }});
        check_states({"switch." + value + ".labelled", [on](bool disabled) {
                          const State<bool> is_on(on);
                          return top_leading(maybe_disabled(Toggle("Notifications", is_on.binding()), disabled));
                      }});
    }
}

TEST_CASE("check boxes: unchecked and checked, with a label", "[golden][checkbox]") {
    for (const bool checked : {false, true}) {
        const std::string value = checked ? "checked" : "unchecked";
        check_states({"checkbox." + value, [checked](bool disabled) {
                          const State<bool> is_checked(checked);
                          return top_leading(maybe_disabled(Checkbox("Agree", is_checked.binding()), disabled));
                      }});
    }
}

TEST_CASE("number inputs: the box and the plain style, the pointer on the upper arrow", "[golden][number-input]") {
    constexpr Point box_arrow{104, 11};
    constexpr Point plain_arrow{112, 11};
    check_states({"number_input.box", [](bool disabled) {
                      const State<double> value(42);
                      return top_leading(maybe_disabled(NumberInput(value, {.min = 0, .max = 100}).frame(120, 32), disabled));
                  },
                  box_arrow, box_arrow});
    check_states({"number_input.plain", [](bool disabled) {
                      const State<double> value(1.5);
                      return top_leading(maybe_disabled(
                          NumberInput(value, {.step = 0.5, .decimals = 1}).number_input_style(PlainNumberInputStyle{}).frame(120, 32),
                          disabled));
                  },
                  plain_arrow, plain_arrow});
}

TEST_CASE("sliders: the knob at the ends and in the middle", "[golden][slider]") {
    for (const float at : {0.f, 0.5f, 1.f}) {
        const std::string value = at == 0.f ? "start" : at == 0.5f ? "middle" : "end";
        // The knob is under the pointer where the value is.
        const Point knob{at * 180.f + 10.f, 10.f};
        check_states({"slider." + value, [at](bool disabled) {
                          const State<float> position(at);
                          return top_leading(maybe_disabled(Slider(position.binding()).frame(200, 20), disabled));
                      },
                      knob, knob});
    }
}

TEST_CASE("pickers: the segmented and the menu style", "[golden][picker]") {
    const auto segmented = [](bool disabled) {
        const State<int> selection(1);
        return top_leading(maybe_disabled(
            Picker(selection.binding(), {{0, "Day"}, {1, "Week"}, {2, "Month"}}).picker_style(SegmentedPickerStyle{}),
            disabled));
    };
    check_states({"picker.segmented", segmented, {20, 14}, {20, 14}});
    check_states({"picker.menu", [](bool disabled) {
                      const State<int> selection(1);
                      return top_leading(maybe_disabled(
                          Picker(selection.binding(), {{0, "Day"}, {1, "Week"}, {2, "Month"}}).picker_style(MenuPickerStyle{}),
                          disabled));
                  },
                  {20, 14}, {20, 14}});
}

TEST_CASE("progress: the bar and the ring, empty, half and full, and indeterminate", "[golden][progress]") {
    for (const float fraction : {0.f, 0.5f, 1.f}) {
        const std::string value = fraction == 0.f ? "empty" : fraction == 0.5f ? "half" : "full";
        check("progress.bar." + value, [fraction] { return top_leading(Progress(fraction).frame(160, 12)); }, kWindow);
        check("progress.ring." + value,
              [fraction] { return top_leading(Progress(fraction).progress_style(CircularProgressStyle{})); }, kWindow);
    }
    // Animations that never end are drawn at the fixed first frame.
    check("progress.bar.indeterminate", [] { return top_leading(Progress().frame(160, 12)); }, kWindow,
          {.at_first_frame = true});
    check("progress.ring.indeterminate", [] { return top_leading(Progress().progress_style(CircularProgressStyle{})); },
          kWindow, {.at_first_frame = true});
}
