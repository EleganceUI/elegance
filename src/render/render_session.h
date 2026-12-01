// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_RENDER_RENDER_SESSION_H
#define ELG_RENDER_RENDER_SESSION_H

#include "render/frame_mailbox.h"
#include "render/frame_outcome.h"
#include "render/frame_sources.h"

#include <atomic>
#include <cstdint>
#include <memory>
#include <optional>
#include <unordered_map>
#include <vector>

namespace elg::detail {

namespace gpu {
class Instance;
class PipelineCache;
} // namespace gpu

// What the UI thread sent that a new device starts from: the windows, the glyphs of the atlas's layout, each window's
// last frame, and the frame sources the windows show. It outlives the devices of one RenderSession.
struct RenderKept {
    std::unordered_map<std::uint32_t, AddWindowCommand> windows;
    std::uint64_t atlas_layout = 0;
    std::vector<GlyphUpload> atlas; // that layout's glyphs, in upload order
    std::unordered_map<std::uint32_t, WindowFrame> last_frames;
    FrameSources sources;
    std::optional<std::uint64_t> unfinished; // the batch a lost device didn't finish
};

// One GPU device and everything drawn with it: the atlas texture, the renderers, and a WindowTarget for each window.
// The render thread of an app makes one for each device it has (the first, and one more for each device that is lost),
// and runs the batches that the UI thread posts through it. Render thread only.
class RenderSession {
public:
    // Makes a device on `instance`, with the atlas, the windows and the sources of `kept` on it. Throws gpu::DeviceLost
    // or an elg::Error when no device can be made. `frames_drawn` counts the frames of windows that it draws.
    RenderSession(const gpu::Instance& instance, const std::shared_ptr<gpu::PipelineCache>& cache, RenderKept& kept,
                  std::atomic<int>& frames_drawn);
    ~RenderSession();

    RenderSession(const RenderSession&) = delete;
    RenderSession& operator=(const RenderSession&) = delete;
    RenderSession(RenderSession&&) = delete;
    RenderSession& operator=(RenderSession&&) = delete;

    // Draws every window again from its last frame (after a device was lost); the outcomes are added to `results`.
    void redraw_all(std::vector<FrameResult>& results);
    // Runs a batch: its commands, then its frames, and the windows whose sources have new frames. The outcomes of the
    // frames the UI thread built are added to `results`. Sets `kept.unfinished` to the batch's sequence while it runs.
    void run(RenderBatch& batch, std::vector<FrameResult>& results);

private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
};

} // namespace elg::detail

#endif // ELG_RENDER_RENDER_SESSION_H
