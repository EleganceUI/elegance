// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Whether a window is fullscreen, and the requests that change it (ELGSPEC-0051): the bookkeeping of one window, with
// plain calls for what an app asks and what the platform reports. No window.

#include "app/window_fullscreen.h"

#include <elg/reactive.h>

#include <catch2/catch_test_macros.hpp>

#include <vector>

using namespace elg;
using detail::WindowFullscreen;

namespace {

// Effects need an owner; views get one from the framework, tests make their own.
struct Owner {
    detail::Scope scope;
    detail::Scope::Use use{scope};
};

// A platform that is asked, and reports when the test says so.
struct Platform {
    std::vector<bool> asked;
    WindowFullscreen::Ask ask = [this](bool enter) { asked.push_back(enter); };
};

} // namespace

TEST_CASE("a window is not fullscreen until the platform reports it", "[fullscreen]") {
    const Owner owner;
    WindowFullscreen window;
    CHECK_FALSE(window.read());
    CHECK_FALSE(window.pending());

    const Platform platform;
    window.enter(platform.ask);
    CHECK_FALSE(window.read()); // asked, not reported
    CHECK(window.pending() == true);

    window.reported(true);
    CHECK(window.read());
    CHECK_FALSE(window.pending());

    window.reported(false); // the user, or the system, leaves it
    CHECK_FALSE(window.read());
}

TEST_CASE("the read is a read of a signal: what read it runs again when it changes", "[fullscreen]") {
    const Owner owner;
    WindowFullscreen window;
    std::vector<bool> seen;
    effect([&] { seen.push_back(window.read()); });
    REQUIRE(seen == std::vector<bool>{false});

    window.reported(true);
    detail::flush_effects();
    CHECK(seen == std::vector<bool>{false, true});

    window.reported(true); // not a change
    detail::flush_effects();
    CHECK(seen.size() == 2);

    window.gone();
    detail::flush_effects();
    CHECK(seen == std::vector<bool>{false, true, false});
}

TEST_CASE("a request to enter or to leave is passed to the platform whatever the read gives", "[fullscreen]") {
    const Owner owner;
    WindowFullscreen window;
    Platform platform;
    window.leave(platform.ask); // not fullscreen, and asked to leave
    window.reported(true);
    window.enter(platform.ask); // fullscreen, and asked to enter
    CHECK(platform.asked == std::vector<bool>{false, true});
}

TEST_CASE("the request that does the other of the two asks for the opposite of what the read gives", "[fullscreen]") {
    const Owner owner;
    WindowFullscreen window;
    Platform platform;
    window.toggle(platform.ask);
    CHECK(platform.asked == std::vector<bool>{true});
    window.reported(true);
    window.toggle(platform.ask);
    CHECK(platform.asked == std::vector<bool>{true, false});
}

TEST_CASE("the request that does the other of the two, twice in a row, asks for the opposite of the pending one", "[fullscreen]") {
    const Owner owner;
    WindowFullscreen window;
    Platform platform;
    window.toggle(platform.ask); // the read is false: enter
    window.toggle(platform.ask); // enter is pending, and the platform has reported nothing: leave
    window.toggle(platform.ask); // leave is pending: enter
    CHECK(platform.asked == std::vector<bool>{true, false, true});
    CHECK(window.pending() == true);
    CHECK_FALSE(window.read());
}

TEST_CASE("a request replaces the pending one, and a request to enter followed at once by one to leave ends as left",
          "[fullscreen]") {
    const Owner owner;
    WindowFullscreen window;
    Platform platform;
    window.enter(platform.ask);
    window.leave(platform.ask);
    CHECK(platform.asked == std::vector<bool>{true, false});
    CHECK(window.pending() == false);

    // The platform reports each of them in turn: what it last reported is what the read gives.
    window.reported(true);
    CHECK(window.read());
    CHECK_FALSE(window.pending());
    window.reported(false);
    CHECK_FALSE(window.read());
}

TEST_CASE("a request that the platform refuses leaves the read as it was, and can be made again", "[fullscreen]") {
    const Owner owner;
    WindowFullscreen window;
    Platform platform;
    window.enter(platform.ask);
    // No report: the platform refused, or hasn't answered. The app can't tell which, by the read.
    CHECK_FALSE(window.read());
    CHECK(window.pending() == true);

    window.enter(platform.ask); // asked again, though the first is pending
    CHECK(platform.asked == std::vector<bool>{true, true});
    window.toggle(platform.ask); // the opposite of the pending request
    CHECK(platform.asked == std::vector<bool>{true, true, false});
}

TEST_CASE("a report that is not a change does not end the pending request", "[fullscreen]") {
    const Owner owner;
    WindowFullscreen window;
    const Platform platform;
    window.reported(true);
    window.enter(platform.ask);
    window.reported(true); // still fullscreen: no change
    CHECK(window.pending() == true);
    window.reported(false);
    CHECK_FALSE(window.pending());
}

TEST_CASE("a window that is gone is not fullscreen and has nothing pending", "[fullscreen]") {
    const Owner owner;
    WindowFullscreen window;
    const Platform platform;
    window.reported(true);
    window.leave(platform.ask);
    window.gone();
    CHECK_FALSE(window.read());
    CHECK_FALSE(window.pending());
}

TEST_CASE("a platform that answers while it is asked is reported as the request returns", "[fullscreen]") {
    const Owner owner;
    WindowFullscreen window;
    const WindowFullscreen::Ask immediate = [&](bool enter) { window.reported(enter); };
    window.enter(immediate);
    CHECK(window.read());
    CHECK_FALSE(window.pending());
}
