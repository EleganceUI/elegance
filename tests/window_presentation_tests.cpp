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

// What the callbacks of one window were called with, in order, and how many were dropped.
struct Heard {
    std::vector<std::pair<int, bool>> calls;
    int dropped = 0;

    // A callback that notes its call, and counts its drop (one for the last copy of it).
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
        const auto guard = std::make_shared<Guard>(this);
        return [this, id, guard](bool presented) { calls.emplace_back(id, presented); };
    }
};

using Calls = std::vector<std::pair<int, bool>>;

// The callbacks that are ready, as the loop calls them.
Calls take(WindowPresentation& presentation, Heard& heard) {
    std::vector<WindowPresentation::Call> calls;
    presentation.take_ready(calls);
    const std::size_t before = heard.calls.size();
    detail::call_presented(calls);
    return {heard.calls.begin() + static_cast<std::ptrdiff_t>(before), heard.calls.end()};
}

// A turn of the loop in which a frame is posted: it ends with the window settled.
void post_in_turn(WindowPresentation& presentation, std::uint64_t sequence, bool scheduled = false) {
    presentation.posted(sequence);
    presentation.settle(scheduled);
}

} // namespace

TEST_CASE("a callback asked before any frame waits for the first frame that is drawn", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.ask(heard.callback(1));
    presentation.settle(false); // the turn ends with no frame at all
    CHECK_FALSE(presentation.ready());
    CHECK_FALSE(presentation.waiting());

    post_in_turn(presentation, 3);
    CHECK(presentation.waiting());
    presentation.resulted(3, FrameOutcome::presented);
    CHECK(take(presentation, heard) == Calls{{1, true}});
}

TEST_CASE("a callback is about the frame that its turn posted after the ask", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    post_in_turn(presentation, 1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask(heard.callback(1));
    post_in_turn(presentation, 2);
    CHECK(take(presentation, heard).empty());
    presentation.resulted(2, FrameOutcome::hidden);
    CHECK(take(presentation, heard) == Calls{{1, false}});
}

TEST_CASE("a callback asked while a frame has no outcome is about that frame", "[presented]") {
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

TEST_CASE("a callback is about the latest frame that was posted in its turn", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.ask(heard.callback(1));
    presentation.posted(2);
    presentation.posted(3); // a later frame of the same turn
    presentation.settle(false);
    presentation.resulted(2, FrameOutcome::presented);
    CHECK(take(presentation, heard).empty()); // not about frame 2
    presentation.resulted(3, FrameOutcome::hidden);
    CHECK(take(presentation, heard) == Calls{{1, false}});
}

TEST_CASE("a callback asked with damage or an animation not yet drawn waits for the frame that draws it", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    post_in_turn(presentation, 1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask(heard.callback(1));
    presentation.settle(true); // the turn ends with damage that no frame has drawn
    CHECK_FALSE(presentation.ready());
    CHECK_FALSE(presentation.waiting());
    presentation.posted(2); // that frame, in a turn that ends with the animation still running
    presentation.settle(true);
    CHECK(presentation.waiting());
    presentation.resulted(2, FrameOutcome::hidden);
    CHECK(take(presentation, heard) == Calls{{1, false}});
}

TEST_CASE("with no frame scheduled, a callback gets the outcome of the last frame that was drawn", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    post_in_turn(presentation, 1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    CHECK(take(presentation, heard) == Calls{{1, true}});

    // A frame with no damage is no frame that was drawn: the one before it still counts.
    post_in_turn(presentation, 2);
    presentation.resulted(2, FrameOutcome::no_damage);
    presentation.ask(heard.callback(2));
    presentation.settle(false);
    CHECK(take(presentation, heard) == Calls{{2, true}});

    // One that was drawn while the window was hidden is, and it was not presented.
    post_in_turn(presentation, 3);
    presentation.resulted(3, FrameOutcome::hidden);
    presentation.ask(heard.callback(3));
    presentation.settle(false);
    CHECK(take(presentation, heard) == Calls{{3, false}});
}

TEST_CASE("a frame with no damage answers no callback: the last frame drawn does, or the first to come", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    post_in_turn(presentation, 1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask(heard.callback(1));
    post_in_turn(presentation, 2); // the turn's frame, in which nothing changed
    presentation.resulted(2, FrameOutcome::no_damage);
    CHECK(take(presentation, heard) == Calls{{1, true}});

    // Before any frame was drawn it waits for the first.
    WindowPresentation fresh;
    fresh.ask(heard.callback(2));
    post_in_turn(fresh, 1);
    fresh.resulted(1, FrameOutcome::no_damage);
    CHECK(take(fresh, heard).empty());
    CHECK_FALSE(fresh.waiting());
    post_in_turn(fresh, 2);
    fresh.resulted(2, FrameOutcome::hidden);
    CHECK(take(fresh, heard) == Calls{{2, false}});
}

TEST_CASE("an earlier frame of the turn that was drawn answers when the latest has no damage", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.ask(heard.callback(1));
    presentation.posted(1);
    presentation.posted(2);
    presentation.settle(false);
    presentation.resulted(1, FrameOutcome::presented);
    CHECK(take(presentation, heard).empty());
    presentation.resulted(2, FrameOutcome::no_damage); // nothing changed after frame 1
    CHECK(take(presentation, heard) == Calls{{1, true}});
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
    post_in_turn(presentation, 4);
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
    post_in_turn(presentation, 1);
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

TEST_CASE("the callbacks of a window that closes are handed over with the outcome that is known, or false", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    presentation.posted(1);
    presentation.ask(heard.callback(1));
    presentation.settle(false);
    presentation.resulted(1, FrameOutcome::presented); // known, not called yet
    presentation.ask(heard.callback(2));               // asked after it: no frame of its own, and nothing known yet
    presentation.ask(heard.callback(3));
    presentation.settle(true);

    std::vector<WindowPresentation::Call> gone;
    presentation.close(gone);
    REQUIRE(gone.size() == 3);
    CHECK(gone[0].presented);        // its frame's outcome was known
    CHECK_FALSE(gone[1].presented);  // not known
    CHECK_FALSE(gone[2].presented);
    CHECK(presentation.closed());
    CHECK_FALSE(presentation.ready());
    presentation.ask(heard.callback(4)); // after the window closed: dropped
    CHECK_FALSE(presentation.ready());
    CHECK(heard.calls.empty());
    CHECK(heard.dropped == 1); // the one that was dropped at once
    gone.clear();
    CHECK(heard.dropped == 4); // each once
}

TEST_CASE("a callback that no frame was found for yet gets the last outcome known when its window closes", "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    post_in_turn(presentation, 1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask(heard.callback(1)); // closed before its turn settles it
    std::vector<WindowPresentation::Call> gone;
    presentation.close(gone);
    REQUIRE(gone.size() == 1);
    CHECK(gone[0].presented);

    WindowPresentation fresh; // no frame drawn at all: nothing is known
    fresh.ask(heard.callback(2));
    gone.clear();
    fresh.close(gone);
    REQUIRE(gone.size() == 1);
    CHECK_FALSE(gone[0].presented);
}

TEST_CASE("a callback that waited for a scheduled frame is about the latest frame posted in the turn that follows",
          "[presented]") {
    const Run run;
    WindowPresentation presentation;
    Heard heard;
    post_in_turn(presentation, 1);
    presentation.resulted(1, FrameOutcome::presented);
    presentation.ask(heard.callback(1));
    presentation.settle(true); // damage that no frame has drawn: it waits for the next frame
    presentation.posted(2);    // two frames in the turn after: the live resize one, then the turn's own
    presentation.posted(3);
    presentation.settle(false);
    presentation.resulted(2, FrameOutcome::presented);
    CHECK(take(presentation, heard).empty());
    presentation.resulted(3, FrameOutcome::hidden);
    CHECK(take(presentation, heard) == Calls{{1, false}});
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
