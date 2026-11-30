// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// WindowHandle::on_presented in running apps, under a virtual display: when the callbacks are called, and what
// becomes of those that are not. The rules of the bookkeeping are in window_presentation_tests.cpp.

#include <elg/elegance.h>

#include <catch2/catch_test_macros.hpp>

#include <algorithm>
#include <functional>
#include <memory>
#include <optional>
#include <stdexcept>
#include <thread>
#include <vector>

using namespace elg;

namespace {

// Callbacks that note how they were called, and count their drops (one for the last copy of each).
struct Notes {
    std::vector<int> called; // ids, in order
    std::vector<bool> with;
    int dropped = 0;
    bool inside_ask = false; // while the app is asking
    int asked_inside = 0;    // calls that came during an ask
    std::thread::id thread;

    std::function<void(bool)> callback(int id) {
        struct Guard {
            Notes* notes;
            explicit Guard(Notes* owner) : notes(owner) {}
            Guard(const Guard&) = delete;
            Guard& operator=(const Guard&) = delete;
            Guard(Guard&&) = delete;
            Guard& operator=(Guard&&) = delete;
            ~Guard() { ++notes->dropped; }
        };
        const auto guard = std::make_shared<Guard>(this);
        return [this, id, guard](bool presented) {
            called.push_back(id);
            with.push_back(presented);
            asked_inside += inside_ask ? 1 : 0;
            thread = std::this_thread::get_id();
        };
    }

    [[nodiscard]] bool was_called(int id) const { return std::ranges::find(called, id) != called.end(); }
};

// Ends the app once `done` says so, or after a long wait that reports itself as a failure.
struct Finisher {
    std::optional<Timer> timer;
    double waited = 0;

    void start(App& app, std::function<bool()> done) {
        timer = every(0.02, [this, &app, done = std::move(done)] {
            waited += 0.02;
            if (done() || waited > 30) {
                app.quit();
            }
        });
    }
};

} // namespace

TEST_CASE("an empty callback is a usage error, whatever the handle", "[presented]") {
    const WindowHandle handle;
    CHECK_THROWS_AS(handle.on_presented({}), UsageError);
}

TEST_CASE("a default handle drops the callback, and it is no error", "[presented]") {
    Notes notes;
    const WindowHandle handle;
    CHECK_NOTHROW(handle.on_presented(notes.callback(1)));
    CHECK(notes.dropped == 1);
    CHECK(notes.called.empty());
}

TEST_CASE("callbacks asked in a window's content are called once each, in order, on the UI thread, after the ask",
          "[.gpu][presented]") {
    Notes notes;
    WindowHandle kept;
    Finisher finisher;
    App app;
    app.window({.title = "presented", .width = 120, .height = 80}, [&] {
        const auto window = Environment<WindowKey>();
        return Text("x").on_appear([&, window] {
            kept = window();
            notes.inside_ask = true;
            kept.on_presented(notes.callback(1));
            kept.on_presented(notes.callback(2)); // the same frame: called after the first
            notes.inside_ask = false;
            finisher.start(app, [&] {
                // Asked later, with the window idle: about the last frame that was drawn, which every platform
                // presents once it is submitted.
                if (notes.called.size() == 2 && !notes.was_called(3)) {
                    kept.on_presented(notes.callback(3));
                }
                return notes.called.size() == 3;
            });
        });
    });
    const std::thread::id ui = std::this_thread::get_id();
    app.run();
    CHECK(notes.called == std::vector<int>{1, 2, 3});
    // Submitted is presented, on every platform. The first two were asked in a turn that rebuilt a frame in which nothing
    // changed, which answers no callback: the frame before it does.
    CHECK(notes.with == std::vector<bool>{true, true, true});
    CHECK(notes.asked_inside == 0);
    CHECK(notes.thread == ui);
    CHECK(notes.dropped == 3);
    // The window is gone now: a handle that was kept drops what it is given.
    kept.on_presented(notes.callback(4));
    CHECK(notes.dropped == 4);
    CHECK(notes.called.size() == 3);
}

TEST_CASE("a callback asked from a callback is called in the next turn, with nothing else going on", "[.gpu][presented]") {
    bool second_called = false;
    bool fallback = false;
    std::optional<Timer> fallback_timer;
    App app;
    app.window({.title = "presented", .width = 120, .height = 80}, [&] {
        const auto window = Environment<WindowKey>();
        return Text("x").on_appear([&, window] {
            // No timer drives the loop: only the fallback, far off. The second callback has to wake it.
            fallback_timer = after(15, [&] {
                fallback = true;
                app.quit();
            });
            window().on_presented([&, window](bool) {
                window().on_presented([&](bool) {
                    second_called = true;
                    app.quit();
                });
            });
        });
    });
    app.run();
    CHECK(second_called);
    CHECK_FALSE(fallback);
}

TEST_CASE("a callback that throws is reported, and the ones after it are called", "[.gpu][presented]") {
    Notes notes;
    int errors = 0;
    Finisher finisher;
    App app;
    app.on_error([&](const AppError&) {
        ++errors;
        return ErrorAction::resume;
    });
    app.window({.title = "presented", .width = 120, .height = 80}, [&] {
        const auto window = Environment<WindowKey>();
        return Text("x").on_appear([&, window] {
            window().on_presented(notes.callback(1));
            window().on_presented([](bool) { throw std::runtime_error("the app's callback throws"); });
            window().on_presented(notes.callback(3));
            finisher.start(app, [&] { return notes.called.size() == 2; });
        });
    });
    app.run();
    CHECK(notes.called == std::vector<int>{1, 3});
    CHECK(errors == 1);
}

TEST_CASE("the callbacks of windows that close are called at most once, the last window's before the run returns",
          "[.gpu][presented]") {
    Notes first_notes;
    Notes second_notes;
    std::optional<WindowHandle> first;
    std::optional<WindowHandle> second;
    Finisher finisher;
    int step = 0;
    App app;
    app.window({.title = "first", .width = 120, .height = 80}, [&] {
        const auto window = Environment<WindowKey>();
        return Text("1").on_appear([&, window] {
            first = window();
            finisher.start(app, [&] {
                if (!first || !second) {
                    return false;
                }
                if (++step == 5) {
                    second->on_presented(second_notes.callback(1));
                    second->close();
                } else if (step == 15) {
                    first->on_presented(first_notes.callback(1));
                    first->close(); // the last window: the run ends
                }
                return false; // the run ends when the last window closes
            });
        });
    });
    app.window({.title = "second", .width = 120, .height = 80}, [&] {
        const auto window = Environment<WindowKey>();
        return Text("2").on_appear([&, window] { second = window(); });
    });
    app.run();
    // A callback is called when the frame it waits for has an outcome, or with false when its window closed first:
    // once either way, and dropped once.
    CHECK(second_notes.called.size() == 1);
    CHECK(second_notes.dropped == 1);
    CHECK(first_notes.called.size() == 1);
    CHECK(first_notes.dropped == 1);
}

TEST_CASE("the callbacks of a window that is open when the run ends are dropped, not called", "[.gpu][presented]") {
    Notes notes;
    Finisher finisher;
    App app;
    app.window({.title = "presented", .width = 120, .height = 80}, [&] {
        const auto window = Environment<WindowKey>();
        return Text("x").on_appear([&, window] {
            finisher.start(app, [&, window] {
                // Asked in the turn that quits: no turn follows for it, and the window is still open.
                window().on_presented(notes.callback(1));
                return true;
            });
        });
    });
    app.run();
    CHECK_FALSE(notes.was_called(1));
    CHECK(notes.dropped == 1);
}
