// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_RENDER_FRAME_OUTCOME_H
#define ELG_RENDER_FRAME_OUTCOME_H

#include <cstdint>

namespace elg::detail {

// What became of a frame that the UI thread built, as the render thread reports it. The values keep the reasons apart;
// was_presented() is the one place that turns them into the yes or no that the app hears.
enum class FrameOutcome : std::uint8_t {
    presented, // submitted for presentation: what every platform reports today, none reporting more
    no_damage, // nothing changed, and nothing to show again
    hidden,    // the window was hidden or minimized
};
// A frame that the render thread could not draw or show (its surface was lost, or out of date, or the device was lost)
// has no outcome: the next frame that is drawn answers for it, as a frame that the mailbox replaced is answered for.

constexpr bool was_presented(FrameOutcome outcome) noexcept {
    return outcome == FrameOutcome::presented;
}

// The outcome of the frame of one window that carried `sequence` (FrameMailbox::post). It tells of every frame of that
// window that was posted before it and has no outcome of its own: the mailbox replaced it with this one, or it could
// not be drawn.
struct FrameResult {
    std::uint32_t window_id = 0;
    std::uint64_t sequence = 0;
    FrameOutcome outcome = FrameOutcome::presented;
};

} // namespace elg::detail

#endif // ELG_RENDER_FRAME_OUTCOME_H
