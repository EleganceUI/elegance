// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "render/frame_mailbox.h"

#include "core/profile.h"

#include <algorithm>
#include <utility>

namespace elg::detail {

std::uint64_t FrameMailbox::post(RenderCommand command) {
    const std::lock_guard lock(mutex_);
    if (closed_) {
        return done_;
    }
    commands_.push_back(std::move(command));
    work_ready_.notify_one();
    return ++posted_;
}

std::uint64_t FrameMailbox::post(WindowFrame frame) {
    const std::lock_guard lock(mutex_);
    if (closed_) {
        return done_;
    }
    frame.sequence = posted_ + 1;
    auto pending = std::ranges::find(frames_, frame.window_id, &WindowFrame::window_id);
    if (pending != frames_.end()) {
        frame.show_again = frame.show_again || pending->show_again; // the one it replaces asked for it
        *pending = std::move(frame);
    } else {
        frames_.push_back(std::move(frame));
    }
    work_ready_.notify_one();
    return ++posted_;
}

bool FrameMailbox::wait_until_done(std::uint64_t sequence, std::chrono::milliseconds timeout) {
    ELG_ZONE("Wait for render");
    std::unique_lock lock(mutex_);
    return work_done_.wait_for(lock, timeout, [&] { return closed_ || done_ >= sequence; });
}

void FrameMailbox::wake() {
    const std::lock_guard lock(mutex_);
    woken_ = true;
    work_ready_.notify_one();
}

void FrameMailbox::request_stop() {
    const std::lock_guard lock(mutex_);
    stop_ = true;
    work_ready_.notify_one();
}

bool FrameMailbox::take(RenderBatch& batch) {
    // The previous batch goes before locking: the UI thread posts under the lock.
    batch.commands.clear();
    batch.frames.clear();
    std::unique_lock lock(mutex_);
    work_ready_.wait(lock, [&] { return stop_ || woken_ || !commands_.empty() || !frames_.empty(); });
    if (stop_) {
        return false;
    }
    woken_ = false;
    batch.commands = std::exchange(commands_, {});
    batch.frames = std::exchange(frames_, {});
    batch.sequence = posted_;
    return true;
}

bool FrameMailbox::try_take(RenderBatch& batch) {
    batch.commands.clear();
    batch.frames.clear();
    const std::lock_guard lock(mutex_);
    if (stop_ || (commands_.empty() && frames_.empty())) {
        return false;
    }
    woken_ = false;
    batch.commands = std::exchange(commands_, {});
    batch.frames = std::exchange(frames_, {});
    batch.sequence = posted_;
    return true;
}

bool FrameMailbox::take_for(RenderBatch& batch, std::chrono::milliseconds timeout) {
    batch.commands.clear(); // as in take()
    batch.frames.clear();
    std::unique_lock lock(mutex_);
    work_ready_.wait_for(lock, timeout, [&] { return stop_ || woken_ || !commands_.empty() || !frames_.empty(); });
    if (stop_) {
        return false;
    }
    woken_ = false;
    batch.commands = std::exchange(commands_, {});
    batch.frames = std::exchange(frames_, {});
    batch.sequence = posted_;
    return true;
}

std::uint64_t FrameMailbox::take_results(std::vector<FrameResult>& out, bool waiting) {
    const std::lock_guard lock(mutex_);
    out.insert(out.end(), results_.begin(), results_.end());
    results_.clear();
    waiting_ = waiting;
    return done_;
}

void FrameMailbox::set_results_waker(std::function<void()> waker) {
    const std::lock_guard lock(mutex_);
    results_waker_ = std::move(waker);
}

void FrameMailbox::mark_done(std::uint64_t sequence, std::span<const FrameResult> results) {
    bool wake_results = false;
    {
        const std::lock_guard lock(mutex_);
        done_ = std::max(done_, sequence);
        results_.insert(results_.end(), results.begin(), results.end());
        wake_results = waiting_ && !results.empty() && results_waker_;
        work_done_.notify_all();
    }
    if (wake_results) {
        results_waker_(); // set before this thread started, and not changed since
    }
}

void FrameMailbox::close() {
    const std::lock_guard lock(mutex_);
    closed_ = true;
    done_ = posted_;
    commands_.clear();
    frames_.clear();
    work_done_.notify_all();
}

} // namespace elg::detail
