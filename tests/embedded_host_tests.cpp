// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Embedded UIs (ELGSPEC-0038): created, updated and framed by a host with no window system.

#include <elg/embedded_host.h>

#include <elg/app.h>
#include <elg/desktop.h>
#include <elg/events.h>
#include <elg/error.h>
#include <elg/reactive.h>
#include <elg/shapes.h>
#include <elg/styles.h>
#include <elg/views.h>

#include <catch2/catch_test_macros.hpp>

#include <atomic>
#include <chrono>
#include <filesystem>
#include <fstream>
#include <string>
#include <thread>

using namespace elg;
using namespace elg::detail;

namespace {

// The threads of the process; -1 where it can't be counted.
int threads_of_process() {
#if defined(__linux__)
    int count = 0;
    for ([[maybe_unused]] const auto& entry : std::filesystem::directory_iterator("/proc/self/task")) {
        ++count;
    }
    return count;
#else
    return -1;
#endif
}

EmbeddedHostDesc quiet_host(std::atomic<int>& wakes) {
    return {.wake = [&wakes] { ++wakes; }};
}

} // namespace

TEST_CASE("an embedded UI is laid out and drawn without a window", "[embedded]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host(quiet_host(wakes));
    EmbeddedUi& ui = host.create_ui({.content = [] { return Rectangle().fill(Color::black).frame(40, 20); },
                                     .scale = 2,
                                     .size = Size{100, 50}});
    const EmbeddedUpdate update = host.update();
    CHECK(update.frame_needed);
    const std::vector<EmbeddedUiChange> changed = host.frame();
    REQUIRE(changed.size() == 1);
    CHECK(changed[0].ui == &ui);
    CHECK((changed[0].flags & EmbeddedUiChange::first) != 0);
    CHECK(changed[0].size.width == 100);
    CHECK(changed[0].pixel_width == 200);
    CHECK(changed[0].pixel_height == 100);
    CHECK(host.frame().empty()); // nothing changed since
    host.destroy_ui(ui);
}

TEST_CASE("an embedded UI without a size takes the size of its content, and tells when it changes", "[embedded]") {
    std::atomic<int> wakes = 0;
    const State<std::string> label("Hi");
    EmbeddedHost host(quiet_host(wakes));
    EmbeddedUi& ui = host.create_ui({.content = [label] { return Text([label] { return label(); }); }, .scale = 1});
    host.update();
    const std::vector<EmbeddedUiChange> first = host.frame();
    REQUIRE(first.size() == 1);
    const float width = first[0].size.width;
    CHECK(width > 0);

    const int woken = wakes;
    label = "A much longer text";
    CHECK(wakes > woken); // the effect that updates the text woke the host
    host.update();
    const std::vector<EmbeddedUiChange> second = host.frame();
    REQUIRE(second.size() == 1);
    CHECK(second[0].size.width > width);
    CHECK((second[0].flags & EmbeddedUiChange::size_changed) != 0);
    host.destroy_ui(ui);
}

TEST_CASE("input reaches an embedded UI and reports whether it was handled", "[embedded]") {
    std::atomic<int> wakes = 0;
    int clicks = 0;
    EmbeddedHost host(quiet_host(wakes));
    EmbeddedUi& ui = host.create_ui({.content = [&clicks] { return Rectangle().fill(Color::black).frame(50, 50).on_click([&clicks] { ++clicks; }); },
                                     .scale = 1});
    host.update();
    host.frame();
    CHECK_FALSE(host.pointer_moved(ui, {200, 200}));
    host.pointer_moved(ui, {25, 25});
    CHECK(host.pointer_button(ui, PointerEvent::Kind::down, {25, 25}, MouseButton::left, 1, KeyModifiers::none));
    host.pointer_button(ui, PointerEvent::Kind::up, {25, 25}, MouseButton::left, 1, KeyModifiers::none);
    host.update();
    CHECK(clicks == 1);
    host.destroy_ui(ui);
}

TEST_CASE("embedded UIs exclude App::run, and the last one's destruction stops what Elegance started", "[embedded]") {
    std::atomic<int> wakes = 0;
    // A sanitizer may start a thread of its own at the first thread that a process starts: it is there from then on.
    std::thread([] {}).join();
    const int before = threads_of_process();
    {
        EmbeddedHost host(quiet_host(wakes));
        EmbeddedUi& ui = host.create_ui({.content = [] { return Text("Hello"); }, .scale = 1, .size = Size{10, 10}});
        host.update();
        host.frame();
        App app;
        app.window({.title = "x"}, [] { return Rectangle(); });
        CHECK_THROWS_AS(app.run(), UsageError);
        if (before >= 0) {
            CHECK(threads_of_process() > before); // the host's timer thread
        }
        host.destroy_ui(ui);
    }
    // Threads that ended are gone from /proc; the glyph workers too. (Under a sanitizer it takes a moment.)
    for (int i = 0; i < 100 && threads_of_process() > before; ++i) {
        std::this_thread::sleep_for(std::chrono::milliseconds(20));
    }
    if (threads_of_process() != before) {
        for (const auto& entry : std::filesystem::directory_iterator("/proc/self/task")) {
            std::ifstream comm(entry.path() / "comm");
            std::string name;
            std::getline(comm, name);
            WARN("thread " << entry.path().filename().string() << ": " << name);
        }
    }
    CHECK(threads_of_process() == before);
}

TEST_CASE("functions of an embedded host must be called on its UI thread", "[embedded]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host(quiet_host(wakes));
    EmbeddedUi& ui = host.create_ui({.content = [] { return Rectangle(); }, .scale = 1, .size = Size{10, 10}});
    bool threw = false;
    std::thread other([&] {
        try {
            host.update();
        } catch (const UsageError&) {
            threw = true;
        }
    });
    other.join();
    CHECK(threw);
    host.destroy_ui(ui);
}

TEST_CASE("a press on a window drag area is left to the host, which moves the window", "[embedded]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host(quiet_host(wakes));
    EmbeddedUi& ui = host.create_ui({.content = [] { return Rectangle().fill(Color::black).frame(50, 50).window_drag_area(); },
                                     .scale = 1});
    host.update();
    host.frame();
    host.pointer_moved(ui, {25, 25});
    CHECK_FALSE(host.pointer_button(ui, PointerEvent::Kind::down, {25, 25}, MouseButton::left, 1, KeyModifiers::none));
    host.destroy_ui(ui);
}

TEST_CASE("a host woken by a setter gets the frame it needs", "[embedded]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host(quiet_host(wakes));
    EmbeddedUi& ui = host.create_ui({.content = [] { return Rectangle().fill(Color::black).frame(50, 50); }, .scale = 1});
    host.update();
    host.frame();
    const int woken = wakes;
    host.set_size(ui, Size{80, 80});
    CHECK(wakes > woken);
    host.update();
    const std::vector<EmbeddedUiChange> changed = host.frame();
    REQUIRE(changed.size() == 1);
    CHECK(changed[0].size.width == 80);
    host.destroy_ui(ui);
}

TEST_CASE("what needs a window system fails with a usage error in embedded UIs", "[embedded]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host(quiet_host(wakes));
    EmbeddedUi& ui = host.create_ui({.content = [] { return Rectangle(); }, .scale = 1, .size = Size{10, 10}});
    CHECK_THROWS_AS(notify({.title = "x"}), UsageError);
    CHECK_THROWS_AS(choose_files({}, [](const std::vector<std::filesystem::path>&) {}), UsageError);
    CHECK_THROWS_AS(request_attention(), UsageError);
    host.destroy_ui(ui);
}

TEST_CASE("the clipboard of an embedded UI goes through the host's functions", "[embedded]") {
    std::string clipboard = "from the host";
    EmbeddedHostDesc desc{.wake = [] {},
                          .clipboard_get = [&] { return clipboard; },
                          .clipboard_set = [&](const std::string& text) { clipboard = text; }};
    EmbeddedHost host(std::move(desc));
    const State<std::string> text("selected");
    EmbeddedUi& ui = host.create_ui({.content = [text] { return Text([text] { return text(); }).selectable(); },
                                     .scale = 1,
                                     .size = Size{200, 40}});
    host.update();
    host.frame();
    // Double-click the text to select a word, then Copy as the keyboard does it.
    host.pointer_moved(ui, {100, 20});
    for (const int count : {1, 2}) {
        host.pointer_button(ui, PointerEvent::Kind::down, {100, 20}, MouseButton::left, count, KeyModifiers::none);
        host.pointer_button(ui, PointerEvent::Kind::up, {100, 20}, MouseButton::left, count, KeyModifiers::none);
    }
    host.key(ui, {.kind = KeyEvent::Kind::down, .key = Key::c, .modifiers = primary_modifier()});
    CHECK(clipboard == "selected");
    host.destroy_ui(ui);
}

TEST_CASE("a popover of an embedded UI opens nothing and its binding goes back to false", "[embedded]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host(quiet_host(wakes));
    const State<bool> shown(true);
    EmbeddedUi& ui = host.create_ui({.content = [shown] {
                                         return Rectangle().fill(Color::black).frame(40, 40).popover(
                                             shown.binding(), [] { return Text("never shown"); });
                                     },
                                     .scale = 1,
                                     .size = Size{40, 40}});
    host.update();
    host.frame();
    host.update();
    CHECK_FALSE(shown());
    host.destroy_ui(ui);
}

TEST_CASE("a request to end the run fails while embedded UIs exist, and destroys nothing", "[embedded]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host(quiet_host(wakes));
    EmbeddedUi& ui = host.create_ui({.content = [] { return Rectangle().fill(Color::black); }, .scale = 1, .size = Size{10, 10}});
    App app;
    CHECK_THROWS_AS(app.quit(), UsageError);
    // The UI is still there, and the host updates and frames as before.
    host.update();
    CHECK(host.frame().size() == 1);
    host.destroy_ui(ui);
    CHECK_NOTHROW(app.quit()); // no embedded UIs left: before run() it has no effect
}

TEST_CASE("the size of an embedded UI in pixels is its points times its scale, rounded up", "[embedded]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host(quiet_host(wakes));
    EmbeddedUi& ui = host.create_ui({.content = [] { return Rectangle().fill(Color::black); },
                                     .scale = 1.5f,
                                     .size = Size{33, 20.1f}});
    host.update();
    const std::vector<EmbeddedUiChange> changed = host.frame();
    REQUIRE(changed.size() == 1);
    CHECK(changed[0].pixel_width == 50);  // 33 * 1.5 = 49.5
    CHECK(changed[0].pixel_height == 31); // 20.1 * 1.5 = 30.15
    host.destroy_ui(ui);
}
