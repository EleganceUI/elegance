// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Switching off the inspector (ELGSPEC-0044): the setting of the app, and what F12 does with and without it. The
// tests that run an App need a display, as the other [.gpu] tests do.

#include <elg/elegance.h>

#include <SDL3/SDL_events.h>
#include <SDL3/SDL_video.h>

#include <catch2/catch_test_macros.hpp>

#include <optional>

using namespace elg;

namespace {

// The number of windows that exist: the app's, and the inspector's once it opened.
int window_count() {
    int count = 0;
    SDL_free(static_cast<void*>(SDL_GetWindows(&count)));
    return count;
}

// The id of the first window.
SDL_WindowID first_window() {
    int count = 0;
    SDL_Window** windows = SDL_GetWindows(&count);
    const SDL_WindowID id = count > 0 ? SDL_GetWindowID(windows[0]) : 0;
    SDL_free(static_cast<void*>(windows));
    return id;
}

// F12 pressed and released in that window, as the system sends it.
void press_f12(SDL_WindowID window) {
    for (const bool down : {true, false}) {
        SDL_Event event{};
        event.type = down ? SDL_EVENT_KEY_DOWN : SDL_EVENT_KEY_UP;
        event.key.windowID = window;
        event.key.scancode = SDL_SCANCODE_F12;
        event.key.key = SDLK_F12;
        event.key.down = down;
        SDL_PushEvent(&event);
    }
}

// What an app that presses F12 in its first window saw: whether its own handler got the key (down and up), and
// how many windows there were once the key was through.
struct Pressed {
    int downs = 0;
    int ups = 0;
    int windows = 0;
};

// Runs an app with one window whose key handler counts F12, sets the inspector as asked (nothing: leave it), presses
// F12 once the window is up, and ends after a moment.
Pressed run_and_press(std::optional<bool> inspector) {
    Pressed seen;
    std::optional<Timer> press;
    std::optional<Timer> finish;
    const State<bool> focus(false);
    double waited = 0;
    App app;
    if (inspector) {
        app.inspector(*inspector);
    }
    app.window({.title = "inspector", .width = 200, .height = 100}, [&] {
        return Text("x")
            .focusable()
            .focused(focus.binding())
            .on_appear([&] {
                focus = true; // the keys go to the focused view
                press = after(0.3, [&] { press_f12(first_window()); });
                // Every F12 is released, whoever took its press: the run is through when the key up came, which is
                // after the inspector's window (made at once) would exist. A long wait ends it if the key never does.
                finish = every(0.05, [&] {
                    waited += 0.05;
                    if (seen.ups > 0 || waited > 30) {
                        seen.windows = window_count();
                        app.quit();
                    }
                });
            })
            // Outermost: the route of a key is the focused view and the views around it.
            .on_key_capture([&](const KeyEvent& event) {
                if (event.key == Key::f12) {
                    ++(event.kind == KeyEvent::Kind::down ? seen.downs : seen.ups);
                    return true;
                }
                return false;
            });
    });
    app.run();
    return seen;
}

} // namespace

TEST_CASE("the inspector setting can't change while the app runs", "[.gpu][inspector]") {
    bool threw = false;
    App app;
    app.window({.title = "inspector", .width = 100, .height = 100}, [&] {
        return Text("x").on_appear([&] {
            try {
                app.inspector(false);
            } catch (const UsageError&) {
                threw = true;
            }
            app.quit();
        });
    });
    app.run();
    CHECK(threw);
}

TEST_CASE("the inspector setting is accepted before a run, and every time", "[inspector]") {
    App app;
    CHECK_NOTHROW(app.inspector(false));
    CHECK_NOTHROW(app.inspector(true).inspector(false)); // it chains
}

#if defined(ELG_HAVE_INSPECTOR)
TEST_CASE("F12 opens the inspector unless the app switched it off", "[.gpu][inspector]") {
    const Pressed by_default = run_and_press(std::nullopt);
    CHECK(by_default.windows == 2); // the app's window and the inspector's
    CHECK(by_default.downs == 0);   // the inspector took the key
    CHECK(by_default.ups == 1);     // a key up goes the way every key event goes (ELGSPEC-0009.R3)

    const Pressed on = run_and_press(true);
    CHECK(on.windows == 2);

    const Pressed off = run_and_press(false);
    CHECK(off.windows == 1);
    CHECK(off.downs == 1); // the app gets the key like any other
    CHECK(off.ups == 1);
}
#else
TEST_CASE("F12 is the app's key in a build without the inspector", "[.gpu][inspector]") {
    for (const std::optional<bool> setting : {std::optional<bool>{}, std::optional<bool>{true}, std::optional<bool>{false}}) {
        const Pressed pressed = run_and_press(setting); // the setting is accepted and changes nothing
        CHECK(pressed.windows == 1);
        CHECK(pressed.downs == 1);
        CHECK(pressed.ups == 1);
    }
}
#endif
