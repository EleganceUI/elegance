// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "golden.h"

#include "display_dump.h"
#include "golden_pixels.h"
#include "text/font_library.h"
#include "animation/frame_clock.h"
#include "text/text_system.h"
#include "view/event_dispatcher.h"
#include "view/floating.h"
#include "view/focus.h"
#include "view/view_node.h"

#include <elg/font.h>

#include <catch2/catch_test_macros.hpp>

#include <filesystem>
#include <system_error>
#include <fstream>
#include <memory>
#include <optional>
#include <sstream>
#include <utility>

namespace elg::golden {

namespace {

constexpr const char* kFamily = "elg.golden";

// The checked-in font, registered once. While one of these is alive Font::system() resolves to it.
class GoldenFont {
public:
    GoldenFont() {
        static const bool registered = [] {
            const std::filesystem::path folder = ELG_GOLDEN_FONT_DIR;
            register_font(kFamily, folder / "NotoSans-Regular-golden.ttf", Weight::regular);
            register_font(kFamily, folder / "NotoSans-Bold-golden.ttf", Weight::bold);
            return true;
        }();
        static_cast<void>(registered);
        detail::set_system_font_override(kFamily);
    }
    ~GoldenFont() { detail::set_system_font_override({}); }
    GoldenFont(const GoldenFont&) = delete;
    GoldenFont& operator=(const GoldenFont&) = delete;
    GoldenFont(GoldenFont&&) = delete;
    GoldenFont& operator=(GoldenFont&&) = delete;
};

// Puts the frame time back as it was: other tests start from the time they find.
class FrameTimeGuard {
public:
    FrameTimeGuard() : saved_(detail::frame_time()) {}
    ~FrameTimeGuard() { detail::set_frame_time(saved_); }
    FrameTimeGuard(const FrameTimeGuard&) = delete;
    FrameTimeGuard& operator=(const FrameTimeGuard&) = delete;
    FrameTimeGuard(FrameTimeGuard&&) = delete;
    FrameTimeGuard& operator=(FrameTimeGuard&&) = delete;

private:
    double saved_;
};

const char* scheme_name(ColorScheme scheme) {
    return scheme == ColorScheme::dark ? "dark" : "light";
}

std::filesystem::path reference_file(std::string_view name, ColorScheme scheme) {
    return std::filesystem::path(ELG_GOLDEN_REFERENCE_DIR) / (std::string(name) + "." + scheme_name(scheme) + ".txt");
}

std::string read_file(const std::filesystem::path& path) {
    const std::ifstream in(path, std::ios::binary);
    std::ostringstream text;
    text << in.rdbuf();
    return text.str();
}

} // namespace

std::string paint(const Scene& scene, Size window, ColorScheme scheme, const Interaction& interaction,
                  detail::DisplayList* list_out, std::unique_ptr<detail::TextSystem>* text_out) {
    const GoldenFont font;
    // The events below read the frame time too (a caret's blink starts when a press or focus arrives): it is the same in
    // every scene, and put back as it was after.
    const FrameTimeGuard frame_time_guard;
    detail::set_frame_time(1000);
    detail::Scope scope;
    const detail::Scope::Use use(scope);

    EnvironmentValues environment;
    environment.set<ColorSchemeKey>(scheme);

    const View view = scene();
    // The dump doesn't depend on the atlas, and the glyphs of a shared text system are made once: only the images, which
    // sample the atlas, want one for each scene.
    static detail::TextSystem shared_text;
    auto own_text = text_out != nullptr ? std::make_unique<detail::TextSystem>() : nullptr;
    detail::TextSystem* text = own_text ? own_text.get() : &shared_text;
    detail::FocusManager focus; // outlives the tree: its elements let go of it when destroyed
    bool tree_changed = false;
    // As the app makes it: the root is the layer that in-window floating content (popovers, tooltips) opens in.
    std::unique_ptr<detail::Element> root = std::make_unique<detail::FloatingLayerElement>(detail::lower(
        view, {.text = text, .tree_changed = &tree_changed, .environment = environment, .focus = &focus}));
    detail::EventDispatcher events(*root, focus);
    const auto lay_out = [&] {
        detail::flush_effects();
        root->size_that_fits({window.width, window.height});
        root->place({}, {window.width, window.height});
        if (std::exchange(tree_changed, false)) {
            events.revalidate();
        }
    };
    lay_out();
    if (interaction.hover) {
        events.pointer_moved(*interaction.hover);
        events.tick(); // a tooltip with no delay shows
    }
    if (interaction.press) {
        events.pointer_moved(*interaction.press);
        events.pointer_button(PointerEvent::Kind::down, *interaction.press, MouseButton::left, 1, KeyModifiers::none);
    }
    if (interaction.tab_focus) {
        events.key({.kind = KeyEvent::Kind::down, .key = Key::tab});
    }
    detail::flush_effects();

    // The frame time is fixed, and moved on until nothing animates: what the scene shows is where its animations end.
    // A scene that never settles (an indeterminate progress bar) stays at the first frame instead.
    double now = 1000;
    detail::DisplayList list;
    for (int frame = 0; frame < 8; ++frame) {
        detail::set_frame_time(now);
        lay_out();
        lay_out(); // floating content that the first pass opened is placed by the second, as the next frame's would
        list = {};
        list.clear_color = environment.color(ThemeColor::background);
        root->paint(list);
        if (!list.animating || interaction.at_first_frame) {
            break;
        }
        now += 5;
        detail::flush_effects();
    }
    if (!interaction.at_first_frame) {
        CHECK_FALSE(list.animating);
    }
    if (list_out != nullptr) {
        *list_out = list;
    }
    if (text_out != nullptr) {
        *text_out = std::move(own_text);
    }
    return dump(list);
}

namespace {

// Where the drawing of a scene that differs from its reference, or has none, is written: ELG_GOLDEN_ACTUAL_DIR names
// the folder (CI uploads it, so that the reference can be made from what another platform drew).
// The failure of the test is reported either way: one that couldn't write the drawing says so beside it.
std::string write_actual(std::string_view name, ColorScheme scheme, const std::string& actual) {
    const std::optional<std::string> folder = environment_variable("ELG_GOLDEN_ACTUAL_DIR");
    if (!folder || folder->empty()) {
        return {};
    }
    const std::filesystem::path file = std::filesystem::path(*folder) / (std::string(name) + "." + scheme_name(scheme) + ".txt");
    std::error_code error;
    std::filesystem::create_directories(file.parent_path(), error);
    std::ofstream out(file, std::ios::binary);
    out << actual;
    out.close();
    if (error || !out) {
        return " (the drawing could not be written to " + file.string() + ")";
    }
    return {};
}

} // namespace

void check(std::string_view name, const Scene& scene, Size window, const Interaction& interaction) {
    const bool record = environment_variable("ELG_GOLDEN_RECORD").has_value();
    const bool pixels = pixels_enabled();
    for (const ColorScheme scheme : {ColorScheme::light, ColorScheme::dark}) {
        detail::DisplayList list;
        std::unique_ptr<detail::TextSystem> text;
        const std::string actual = paint(scene, window, scheme, interaction, pixels ? &list : nullptr, pixels ? &text : nullptr);
        const std::filesystem::path file = reference_file(name, scheme);
        if (pixels) {
            const std::string wrong = check_pixels(name, scheme, list, window, *text);
            if (!wrong.empty()) {
                FAIL_CHECK(name << " in the " << scheme_name(scheme) << " scheme: " << wrong);
            }
        }
        if (record) {
            std::filesystem::create_directories(file.parent_path());
            std::ofstream(file, std::ios::binary) << actual;
            continue;
        }
        if (!std::filesystem::is_regular_file(file)) {
            FAIL_CHECK("no reference for " << name << " in the " << scheme_name(scheme) << " scheme: " << file.string()
                                           << write_actual(name, scheme, actual));
            continue;
        }
        const std::string difference = compare(read_file(file), actual, tolerance());
        if (!difference.empty()) {
            FAIL_CHECK(name << " in the " << scheme_name(scheme) << " scheme differs from " << file.string() << ": "
                            << difference << write_actual(name, scheme, actual));
        }
    }
}

} // namespace elg::golden
