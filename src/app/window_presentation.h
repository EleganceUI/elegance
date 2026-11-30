// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_APP_WINDOW_PRESENTATION_H
#define ELG_APP_WINDOW_PRESENTATION_H

#include "render/frame_outcome.h"

#include <cstdint>
#include <functional>
#include <optional>
#include <vector>

namespace elg::detail {

// The callbacks that an app asked a window for (WindowHandle::on_presented), and the frames they wait for. UI thread
// only; knows nothing of the GPU or the platform, so its rules can be tried with plain numbers.
//
// A callback starts unbound. The turn that asked it ends in settle(), which binds it to the latest frame posted that
// has no outcome yet, or gives it the outcome of the last frame drawn, or leaves it waiting for a frame that is about to
// be posted (awaiting). A frame is named by its sequence number; the callback gets the outcome that the render thread
// reports for it.
class WindowPresentation {
public:
    using Callback = std::function<void(bool)>;
    struct Call {
        Callback callback;
        bool presented = false;
    };

    // Keeps the callback until it is called. One asked while callbacks are being called (calling_callbacks()) waits for
    // the next turn: begin_turn().
    void ask(Callback callback);
    // A new turn starts: what was asked while callbacks were called now counts as asked in it.
    void begin_turn();
    // A frame with this sequence was posted: the callbacks that a turn left waiting for the frame that is scheduled are
    // about it.
    void posted(std::uint64_t sequence);
    // The render thread reported the outcome of the frame with this sequence, and of the frames before it that have no
    // outcome of their own. A frame with no damage answers no callback: they get the outcome of the last frame that was
    // drawn, or wait for the first.
    void resulted(std::uint64_t sequence, FrameOutcome outcome);
    // The end of a turn. `scheduled`: the window has damage or an animation that a frame will draw, which the callbacks
    // asked in the turn wait for. Otherwise they are bound to the latest frame that has no outcome yet, or get the
    // outcome of the last frame drawn, or wait until a frame is.
    void settle(bool scheduled);
    // Moves the callbacks that have an outcome to `out`, in the order they were asked.
    void take_ready(std::vector<Call>& out);
    // The window closed: moves every callback that was not called to `out`, with the outcome of its frame if that is
    // known, and false if not.
    void close(std::vector<Call>& out);
    // The run ends: drops every callback uncalled.
    void end() noexcept;

    [[nodiscard]] bool ready() const noexcept;
    // Whether callbacks wait for a frame's outcome.
    [[nodiscard]] bool waiting() const noexcept;
    // Whether a callback was asked while callbacks were called, which a turn of its own settles.
    [[nodiscard]] bool deferred() const noexcept;
    [[nodiscard]] bool closed() const noexcept { return closed_; }

    // Whether callbacks of any window are being called.
    [[nodiscard]] static bool calling_callbacks() noexcept;

private:
    enum class State : std::uint8_t { deferred, unbound, awaiting, bound, called_yes, called_no };
    struct Entry {
        Callback callback;
        State state = State::unbound;
        std::uint64_t frame = 0; // when bound
        bool fresh = false;      // bound in the turn that is not settled yet: a later frame of it takes its place
    };

    std::vector<Entry> entries_;
    std::uint64_t posted_ = 0;
    std::uint64_t resulted_ = 0;
    std::optional<bool> last_; // whether the last frame that was drawn was presented
    bool closed_ = false;
};

// Calls the callbacks, in order, each as app code that is reported when it throws (AppCode::callback); the ones after a
// throwing one still run. Callbacks that call on_presented again wait for the next turn.
void call_presented(std::vector<WindowPresentation::Call>& calls);

} // namespace elg::detail

#endif // ELG_APP_WINDOW_PRESENTATION_H
