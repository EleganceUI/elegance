// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// The callbacks asked of WindowHandle::on_presented, and the frames they wait for: the bookkeeping of one window with
// plain sequence numbers. No GPU, no window.

#include "app/window_presentation.h"
#include "core/app_errors.h"

#include <elg/error.h>

#include <catch2/catch_test_macros.hpp>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <stdexcept>
#include <utility>
#include <vector>

using namespace elg;
using detail::FrameOutcome;
using detail::WindowPresentation;

namespace {

// Reporting as while an App runs, until it goes.
struct Run {
    Run() { detail::begin_app_errors(); }
    ~Run() { detail::end_app_errors(); }
    Run(const Run&) = delete;
    Run& operator=(const Run&) = delete;
    Run(Run&&) = delete;
    Run& operator=(Run&&) = delete;
};

// What the callbacks of one window were called with, in order: `1` and `0` with the id of the callback.
struct Heard {
    std::vector<std::pair<int, bool>> calls;
    int dropped = 0;

    // A callback that notes its call, and counts its drop.
    [[nodiscard]] WindowPresentation::Callback callback(int id) {
        struct Guard {
            Heard* heard;
            explicit Guard(Heard* owner) : heard(owner) {}
            Guard(const Guard&) = delete;
            Guard& operator=(const Guard&) = delete;
            Guard(Guard&&) = delete;
            Guard& operator=(Guard&&) = delete;
            ~Guard() { ++heard->dropped; }
        };
        // Copies of the std::function share one count of drops by sharing the guard.
        const auto guard = std::make_shared<Guard>(this);
        return [this, id, guard](bool presented) { calls.emplace_back(id, presented); };
    }
};

// The callbacks that are ready, as the loop calls them.
std::vector<std::pair<int, bool>> take(WindowPresentation& presentation, Heard& heard) {
    std::vector<WindowPresentation::Call> calls;
    presentation.take_ready(calls);
    const std::size_t before = heard.calls.size();
    detail::call_presented(calls);
    return {heard.calls.begin() + static_cast<std::ptrdiff_t>(before), heard.calls.end()};
}

using Calls = std::vector<std::pair<int, bool>>;

} // namespace

TEST_CASE("a callback asked before any frame is about the first frame that is posted", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.ask(heard.callback(1));
    presentation.settle(false); // the turn ends with no frame posted: it waits
    CHECK_FALSE(presentation.ready());
    CHECK_FALSE(presentation.waiting());

    presentation.posted(3);
    CHECK(presentation.waiting());
    presentation.resulted(3, FrameOutcome::presented);
    CHECK(take(presentation, heard) == Calls{{1, true}});
}

TEST_CASE("a callback is about the frame posted after it in its turn", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask(heard.callback(1)); // a frame of the turn is posted next, and answers
    presentation.posted(2);
    presentation.settle(false);
    CHECK(take(presentation, heard).empty());
    presentation.resulted(2, FrameOutcome::hidden);
    CHECK(take(presentation, heard) == Calls{{1, false}});
}

TEST_CASE("a callback asked while a frame has no result is about that frame", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(5);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    CHECK(presentation.waiting());
    presentation.resulted(5, FrameOutcome::presented);
    CHECK(take(presentation, heard) == Calls{{1, true}});
}

TEST_CASE("a callback asked with damage or an animation not yet drawn waits for the frame that draws it", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask(heard.callback(1));
    presentation.settle(true); // the turn ends with damage that no frame has drawn
    CHECK_FALSE(presentation.ready());
    CHECK_FALSE(presentation.waiting());
    presentation.posted(2); // that frame
    presentation.resulted(2, FrameOutcome::presented);
    CHECK(take(presentation, heard) == Calls{{1, true}});
}

TEST_CASE("with no frame scheduled, a callback gets the outcome of the last frame that was drawn", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    CHECK(take(presentation, heard) == Calls{{1, true}});

    // A frame with no damage is no frame that was drawn: the one before it still counts.
    presentation.posted(2);
    presentation.resulted(2, FrameOutcome::no_damage);
    presentation.ask(heard.callback(2));
    presentation.settle(false);
    CHECK(take(presentation, heard) == Calls{{2, true}});

    // One that was drawn while the window was hidden is, and it was not presented.
    presentation.posted(3);
    presentation.resulted(3, FrameOutcome::hidden);
    presentation.ask(heard.callback(3));
    presentation.settle(false);
    CHECK(take(presentation, heard) == Calls{{3, false}});
}

TEST_CASE("a callback of a window that drew no frame with damage stays until there is one", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.resulted(1, FrameOutcome::no_damage);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    CHECK_FALSE(presentation.ready());
    CHECK_FALSE(presentation.waiting());
    presentation.posted(2);
    presentation.resulted(2, FrameOutcome::presented);
    CHECK(take(presentation, heard) == Calls{{1, true}});
}

TEST_CASE("a frame with no damage gets false", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask(heard.callback(1));
    presentation.posted(2); // the turn's frame, in which nothing changed
    presentation.settle(false);
    presentation.resulted(2, FrameOutcome::no_damage);
    CHECK(take(presentation, heard) == Calls{{1, false}});
}

TEST_CASE("a frame that the mailbox replaced answers with the frame that replaced it", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.ask(heard.callback(1));
    presentation.settle(false); // bound to frame 1
    presentation.posted(2);
    presentation.ask(heard.callback(2));
    presentation.settle(false); // bound to frame 2
    // Frame 1 never reached the render thread: frame 2 replaced it, and its outcome is for both.
    presentation.resulted(2, FrameOutcome::presented);
    CHECK(take(presentation, heard) == Calls{{1, true}, {2, true}});
}

TEST_CASE("a frame that could not be drawn has no outcome: the next frame that is drawn answers for it", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    presentation.posted(2); // the render thread reported nothing for frame 1
    presentation.resulted(2, FrameOutcome::presented);
    CHECK(take(presentation, heard) == Calls{{1, true}});
}

TEST_CASE("an outcome that is reported again is ignored", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(4);
    presentation.resulted(4, FrameOutcome::presented);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    take(presentation, heard);
    presentation.resulted(4, FrameOutcome::hidden); // a replay on a new device
    presentation.resulted(3, FrameOutcome::hidden);
    presentation.ask(heard.callback(2));
    presentation.settle(false);
    CHECK(take(presentation, heard) == Calls{{2, true}}); // the last outcome is still the first one that was reported
}

TEST_CASE("callbacks are called in the order they were asked, and the ones after a throwing one still are", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.ask(heard.callback(1));
    presentation.ask([&](bool) {
        heard.calls.emplace_back(2, true);
        throw std::runtime_error("the app's callback throws");
    });
    presentation.ask(heard.callback(3));
    presentation.settle(false);
    presentation.resulted(1, FrameOutcome::presented);
    CHECK(take(presentation, heard) == Calls{{1, true}, {2, true}, {3, true}});
}

TEST_CASE("a callback that asks again is asked in the next turn", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask([&](bool) {
        heard.calls.emplace_back(1, true);
        presentation.ask(heard.callback(2));
    });
    presentation.settle(false);
    CHECK(take(presentation, heard) == Calls{{1, true}});
    // Asked from a callback, it is not settled in the turn it was asked in, and a turn of its own settles it.
    CHECK(presentation.deferred());
    presentation.settle(false);
    CHECK_FALSE(presentation.ready());
    presentation.begin_turn();
    CHECK_FALSE(presentation.deferred());
    presentation.settle(false);
    CHECK(take(presentation, heard) == Calls{{2, true}});
}

TEST_CASE("the callbacks of a window that closes are all handed over, called or not", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    presentation.resulted(1, FrameOutcome::presented); // known, not called yet
    presentation.ask(heard.callback(2));

    std::vector<WindowPresentation::Callback> gone;
    presentation.close(gone);
    CHECK(gone.size() == 2);
    CHECK(presentation.closed());
    CHECK_FALSE(presentation.ready());
    presentation.ask(heard.callback(3)); // after the window closed: dropped
    CHECK_FALSE(presentation.ready());
    CHECK(heard.calls.empty());
    gone.clear();
    CHECK(heard.dropped == 3); // all three, once each
}

TEST_CASE("the callbacks of a window that is still open when the run ends are dropped uncalled", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    presentation.end();
    CHECK(heard.calls.empty());
    CHECK(heard.dropped == 1);
    CHECK(presentation.closed());
}
