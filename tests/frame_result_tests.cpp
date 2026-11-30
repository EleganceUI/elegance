// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// What the render thread tells the UI thread about each frame it was given: the sequence that a frame carries, and the
// results that FrameMailbox hands over with the progress of the render thread. No GPU.

#include "render/frame_mailbox.h"
#include "render/frame_outcome.h"

#include <catch2/catch_test_macros.hpp>

#include <chrono>
#include <cstdint>
#include <vector>

using namespace elg::detail;

namespace {

WindowFrame frame_of(std::uint32_t window) {
    WindowFrame frame;
    frame.window_id = window;
    return frame;
}

} // namespace

TEST_CASE("a posted frame carries the sequence that post returned", "[frame-result]") {
    FrameMailbox mailbox;
    const std::uint64_t first = mailbox.post(frame_of(1));
    const std::uint64_t command = mailbox.post(RemoveWindowCommand{.window_id = 9});
    const std::uint64_t second = mailbox.post(frame_of(2));
    CHECK(first < command);
    CHECK(command < second);

    RenderBatch batch;
    REQUIRE(mailbox.take_for(batch, std::chrono::milliseconds(0)));
    REQUIRE(batch.frames.size() == 2);
    CHECK(batch.frames[0].window_id == 1);
    CHECK(batch.frames[0].sequence == first);
    CHECK(batch.frames[1].window_id == 2);
    CHECK(batch.frames[1].sequence == second);
}

TEST_CASE("a frame that replaces another of its window carries the newer sequence", "[frame-result]") {
    FrameMailbox mailbox;
    const std::uint64_t older = mailbox.post(frame_of(1));
    const std::uint64_t newer = mailbox.post(frame_of(1));
    CHECK(older < newer);

    RenderBatch batch;
    REQUIRE(mailbox.take_for(batch, std::chrono::milliseconds(0)));
    REQUIRE(batch.frames.size() == 1);
    CHECK(batch.frames[0].sequence == newer);
    CHECK(batch.sequence == newer);
}

TEST_CASE("the results of mark_done come out in order, with how far the render thread is", "[frame-result]") {
    FrameMailbox mailbox;
    const std::uint64_t one = mailbox.post(frame_of(1));
    const std::uint64_t two = mailbox.post(frame_of(2));
    const std::vector<FrameResult> results{{.window_id = 1, .sequence = one, .outcome = FrameOutcome::no_damage},
                                           {.window_id = 2, .sequence = two, .outcome = FrameOutcome::presented}};
    mailbox.mark_done(two, results);

    // Whoever sees the sequence done finds its results: they went in under the same lock.
    CHECK(mailbox.wait_until_done(two, std::chrono::milliseconds(0)));
    std::vector<FrameResult> taken;
    CHECK(mailbox.take_results(taken, false) == two);
    REQUIRE(taken.size() == 2);
    CHECK(taken[0].window_id == 1);
    CHECK(taken[0].sequence == one);
    CHECK(taken[0].outcome == FrameOutcome::no_damage);
    CHECK(taken[1].window_id == 2);
    CHECK(taken[1].sequence == two);
    CHECK(taken[1].outcome == FrameOutcome::presented);

    taken.clear();
    CHECK(mailbox.take_results(taken, false) == two);
    CHECK(taken.empty()); // taken once
}

TEST_CASE("the results of several batches are kept until taken", "[frame-result]") {
    FrameMailbox mailbox;
    mailbox.mark_done(1, std::vector<FrameResult>{{.window_id = 1, .sequence = 1, .outcome = FrameOutcome::hidden}});
    mailbox.mark_done(2, std::vector<FrameResult>{{.window_id = 1, .sequence = 2, .outcome = FrameOutcome::presented}});
    mailbox.mark_done(3); // a batch that rendered no frame the UI thread built

    std::vector<FrameResult> taken;
    CHECK(mailbox.take_results(taken, false) == 3);
    REQUIRE(taken.size() == 2);
    CHECK(taken[0].outcome == FrameOutcome::hidden);
    CHECK(taken[1].outcome == FrameOutcome::presented);
}

TEST_CASE("only presented counts as presented", "[frame-result]") {
    CHECK(was_presented(FrameOutcome::presented));
    CHECK_FALSE(was_presented(FrameOutcome::no_damage));
    CHECK_FALSE(was_presented(FrameOutcome::hidden));
}

TEST_CASE("the waker is called when results come while the caller waits for them", "[frame-result]") {
    FrameMailbox mailbox;
    int woken = 0;
    mailbox.set_results_waker([&] { ++woken; });
    std::vector<FrameResult> taken;
    const std::vector<FrameResult> one{{.window_id = 1, .sequence = 1, .outcome = FrameOutcome::presented}};

    mailbox.mark_done(1, one);
    CHECK(woken == 0); // nobody waits

    mailbox.take_results(taken, true);
    mailbox.mark_done(2); // a batch with no frame of the UI thread's: a video, say
    CHECK(woken == 0);
    mailbox.mark_done(3, one);
    CHECK(woken == 1);

    mailbox.take_results(taken, false); // taking again, told that nobody waits, ends the wait
    mailbox.mark_done(4, one);
    CHECK(woken == 1);
}
