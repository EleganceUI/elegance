// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "app/window_presentation.h"

#include "core/app_errors.h"
#include "core/scope_exit.h"

#include <elg/error.h>

#include <algorithm>
#include <utility>

namespace elg::detail {

namespace {

bool g_calling = false; // UI thread

} // namespace

bool WindowPresentation::calling_callbacks() noexcept {
    return g_calling;
}

void WindowPresentation::ask(Callback callback) {
    if (closed_) {
        return;
    }
    entries_.push_back({std::move(callback), g_calling ? State::deferred : State::unbound, 0});
}

void WindowPresentation::begin_turn() {
    for (Entry& entry : entries_) {
        if (entry.state == State::deferred) {
            entry.state = State::unbound;
        }
    }
}

void WindowPresentation::posted(std::uint64_t sequence) {
    posted_ = std::max(posted_, sequence);
    for (Entry& entry : entries_) {
        if (entry.state == State::awaiting || (entry.state == State::bound && entry.fresh)) {
            entry.state = State::bound; // the latest frame of the turn after the one that asked, which left it scheduled
            entry.frame = sequence;
            entry.fresh = true;
        }
    }
}

void WindowPresentation::resulted(std::uint64_t sequence, FrameOutcome outcome) {
    if (sequence <= resulted_) {
        return; // what a replay on a new device reports again
    }
    resulted_ = sequence;
    // A frame with no damage answers no callback, and is not the last frame drawn: the callbacks about it get what the
    // last frame that had damage got, or wait for the first one.
    const bool drawn = outcome != FrameOutcome::no_damage;
    if (drawn) {
        last_ = was_presented(outcome);
    }
    for (Entry& entry : entries_) {
        if (entry.state != State::bound || entry.frame > sequence) {
            continue;
        }
        if (drawn || last_) {
            entry.state = *last_ ? State::called_yes : State::called_no;
        } else {
            entry.state = State::unbound;
        }
    }
}

void WindowPresentation::settle(bool scheduled) {
    for (Entry& entry : entries_) {
        entry.fresh = false; // the turn is over: a frame posted from now on is for the callbacks asked after it
        if (entry.state != State::unbound) {
            continue;
        }
        if (scheduled) {
            entry.state = State::awaiting; // damage or an animation that a frame has yet to draw: the next one posted
        } else if (posted_ > resulted_) {
            entry.state = State::bound; // the latest frame that is posted, and has no outcome yet
            entry.frame = posted_;
        } else if (last_) {
            entry.state = *last_ ? State::called_yes : State::called_no;
        }
        // Otherwise no frame was drawn yet: the first one that is, answers.
    }
}

void WindowPresentation::take_ready(std::vector<Call>& out) {
    std::erase_if(entries_, [&](Entry& entry) {
        if (entry.state != State::called_yes && entry.state != State::called_no) {
            return false;
        }
        out.push_back({std::move(entry.callback), entry.state == State::called_yes});
        return true;
    });
}

void WindowPresentation::close(std::vector<Call>& out) {
    for (Entry& entry : entries_) {
        // The outcome of its frame if that is known, false if not. One with no frame yet is about the last frame that
        // had damage, if there was one.
        const bool unplaced = entry.state == State::deferred || entry.state == State::unbound;
        out.push_back({std::move(entry.callback), entry.state == State::called_yes || (unplaced && last_.value_or(false))});
    }
    entries_.clear();
    closed_ = true;
}

void WindowPresentation::end() noexcept {
    entries_.clear();
    closed_ = true;
}

bool WindowPresentation::ready() const noexcept {
    return std::ranges::any_of(entries_, [](const Entry& entry) {
        return entry.state == State::called_yes || entry.state == State::called_no;
    });
}

bool WindowPresentation::waiting() const noexcept {
    return std::ranges::any_of(entries_, [](const Entry& entry) { return entry.state == State::bound; });
}

bool WindowPresentation::deferred() const noexcept {
    return std::ranges::any_of(entries_, [](const Entry& entry) { return entry.state == State::deferred; });
}

void call_presented(std::vector<WindowPresentation::Call>& calls) {
    g_calling = true;
    const ScopeExit done([] { g_calling = false; });
    for (WindowPresentation::Call& call : calls) {
        run_app_code(AppCode::callback, [&] { call.callback(call.presented); });
        call.callback = nullptr; // dropped now: what it holds goes with it
    }
    calls.clear();
}

} // namespace elg::detail
