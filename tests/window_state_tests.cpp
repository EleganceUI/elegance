// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// WindowHandle's fullscreen state in windows, popups and embedded UIs (ELGSPEC-0051). The rules of the read and of the
// requests are in window_fullscreen_tests.cpp; here they meet the window system, which under a virtual display may
// refuse or never answer (it has no window manager), so what is checked of a real window is what holds either way.

#include <elg/elegance.h>
#include <elg/embedded_host.h>

#include <catch2/catch_test_macros.hpp>

#include <atomic>
#include <chrono>
#include <functional>
#include <algorithm>
#include <optional>
#include <utility>

using namespace elg;

namespace {

// Runs `step` every few milliseconds, with the number of turns it has had; the app ends when it returns true, or after
// a long wait that reports itself as a failure.
struct Stepper {
    std::optional<Timer> timer;
    int turns = 0;
    bool timed_out = false;

    void start(App& app, std::function<bool(int)> step) {
        timer = every(0.02, [this, &app, step = std::move(step)] {
            ++turns;
            if (step(turns)) {
                app.quit();
            } else if (turns > 1500) {
                timed_out = true;
                app.quit();
            }
        });
    }
};

} // namespace

TEST_CASE("the handle of no window is not fullscreen, and its requests do nothing", "[fullscreen]") {
    const WindowHandle handle;
    CHECK_FALSE(handle.is_fullscreen());
    CHECK_NOTHROW(handle.enter_fullscreen());
    CHECK_NOTHROW(handle.toggle_fullscreen());
    CHECK_NOTHROW(handle.leave_fullscreen());
    CHECK_FALSE(handle.is_fullscreen());
}

TEST_CASE("an embedded UI is not fullscreen, and its requests do nothing", "[fullscreen][embedded]") {
    std::atomic<int> wakes = 0;
    WindowHandle seen;
    bool built = false;
    detail::EmbeddedHost host({.wake = [&wakes] { ++wakes; }});
    detail::EmbeddedUi& ui = host.create_ui({.content = [&] {
                                                 const auto window = Environment<WindowKey>();
                                                 seen = window();
                                                 built = true;
                                                 return Rectangle().fill(Color::black);
                                             },
                                             .scale = 1,
                                             .size = Size{10, 10}});
    REQUIRE(built);
    CHECK_FALSE(seen.is_fullscreen());
    CHECK_NOTHROW(seen.enter_fullscreen());
    CHECK_NOTHROW(seen.toggle_fullscreen());
    host.update();
    CHECK_FALSE(seen.is_fullscreen());
    host.destroy_ui(ui);
}

TEST_CASE("a window's fullscreen read follows what the window system reports, and a refusal leaves it false",
          "[.gpu][fullscreen]") {
    WindowHandle kept;
    bool entered = false;
    bool left = false;
    bool asked_again = false;
    double slowest_request_ms = 0; // how long the slowest request took to return, for the report below
    const auto timed = [&](const std::function<void()>& request) {
        const auto start = std::chrono::steady_clock::now();
        request();
        slowest_request_ms = std::max(
            slowest_request_ms,
            std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - start).count());
    };
    Stepper stepper;
    App app;
    // Each stage waits up to a few seconds for the window system, which under a virtual display (no window manager)
    // may never answer.
    int stage = 0;
    int stage_start = 0;
    const std::function<bool(int)> step = [&](int turn) {
        const bool timed_out = turn - stage_start > 150;
        const auto advance = [&](int next) {
            stage = next;
            stage_start = turn;
        };
        switch (stage) {
        case 0:
            timed([&] { kept.enter_fullscreen(); });
            advance(1);
            return false;
        case 1:
            if (kept.is_fullscreen()) {
                entered = true;
                timed([&] { kept.toggle_fullscreen(); }); // the read says fullscreen: leave
                advance(2);
            } else if (timed_out) {
                // Refused, or never answered: the read stays false, and the request can be made again.
                CHECK_NOTHROW(kept.enter_fullscreen());
                asked_again = true;
                advance(4);
            }
            return false;
        case 2:
            if (!kept.is_fullscreen()) {
                left = true;
                advance(3);
            } else if (timed_out) {
                kept.leave_fullscreen();
                advance(4);
            }
            return false;
        case 3:
            // Enter, then leave at once, as the toggle does twice in a row. What the window system makes of the two is
            // its own, and is waited for; then the window is asked to leave, and does.
            timed([&] { kept.toggle_fullscreen(); });
            timed([&] { kept.toggle_fullscreen(); });
            advance(4);
            return false;
        default:
            if (turn - stage_start == 25) {
                kept.leave_fullscreen();
            }
            // Ends once the window has left, or when the window system has had as long as every stage gets.
            return turn - stage_start > 25 && (!kept.is_fullscreen() || timed_out);
        }
    };
    app.window({.title = "fullscreen", .width = 200, .height = 120}, [&] {
        const auto window = Environment<WindowKey>();
        return Text("x").on_appear([&, window] {
            kept = window();
            CHECK_FALSE(kept.is_fullscreen()); // before any request
            stepper.start(app, step);
        });
    });
    app.run();
    INFO("entered: " << entered << ", left: " << left << ", asked again after a refusal: " << asked_again
                     << ", the slowest request returned after " << slowest_request_ms << " ms");
    CHECK_FALSE(stepper.timed_out);
    // Either the window system answered (the window entered), or it never did and the request was made again: never both.
    CHECK(entered != asked_again);
    if (entered) {
        CHECK(left); // what it let a window enter, it let leave
    }
    // The window is gone: not fullscreen, and a request does nothing.
    CHECK_FALSE(kept.is_fullscreen());
    CHECK_NOTHROW(kept.enter_fullscreen());
    CHECK_FALSE(kept.is_fullscreen());
}

TEST_CASE("a window made with WindowDesc::fullscreen is not fullscreen until the window system says so",
          "[.gpu][fullscreen]") {
    WindowHandle kept;
    bool became_fullscreen = false;
    bool left = false;
    Stepper stepper;
    App app;
    int stage = 0;
    int stage_start = 0;
    const std::function<bool(int)> step = [&](int turn) {
        const bool timed_out = turn - stage_start > 150;
        if (stage == 0) {
            if (kept.is_fullscreen()) {
                became_fullscreen = true; // the window system reported what the window was made to ask for
                kept.leave_fullscreen();
                stage = 1;
                stage_start = turn;
            } else if (timed_out) {
                return true; // it never answered (no window manager): the read stayed false
            }
            return false;
        }
        left = !kept.is_fullscreen();
        return left || timed_out;
    };
    app.window({.title = "made fullscreen", .width = 200, .height = 120, .fullscreen = true}, [&] {
        const auto window = Environment<WindowKey>();
        return Text("x").on_appear([&, window] {
            kept = window();
            stepper.start(app, step);
        });
    });
    app.run();
    INFO("became fullscreen: " << became_fullscreen << ", left: " << left);
    CHECK_FALSE(stepper.timed_out);
    if (became_fullscreen) {
        CHECK(left);
    }
    CHECK_FALSE(kept.is_fullscreen()); // the window is gone
}

TEST_CASE("the window of a popover is not fullscreen, and its requests do nothing", "[.gpu][fullscreen]") {
    const State<bool> shown(false);
    WindowHandle popup;
    WindowHandle main_window;
    bool built = false;
    int built_at = 0;
    Stepper stepper;
    App app;
    const std::function<bool(int)> step = [&](int turn) {
        if (!built) {
            return false;
        }
        if (built_at == 0) {
            built_at = turn;
            popup.enter_fullscreen();
            popup.toggle_fullscreen();
        }
        CHECK_FALSE(popup.is_fullscreen());
        return turn - built_at > 25;
    };
    app.window({.title = "popover", .width = 200, .height = 120}, [&] {
        const auto outer = Environment<WindowKey>();
        main_window = outer();
        return Text("x")
            .on_appear([&] {
                shown.set(true);
                stepper.start(app, step);
            })
            .popover(shown.binding(), [&] {
                const auto window = Environment<WindowKey>();
                popup = window();
                built = true;
                return Text("in a popover");
            });
    });
    app.run();
    REQUIRE(built);
    CHECK_FALSE(stepper.timed_out);
    CHECK(popup != main_window); // the popover's handle is a window of its own, not the one it opened from
    CHECK_FALSE(popup.is_fullscreen());
}
