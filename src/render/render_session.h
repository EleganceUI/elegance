// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_RENDER_RENDER_SESSION_H
#define ELG_RENDER_RENDER_SESSION_H

#include "render/frame_mailbox.h"
#include "render/frame_outcome.h"
#include "gpu/webgpu_types.h"
#include "render/frame_sources.h"

#include <atomic>
#include <cstdint>
#include <memory>
#include <optional>
#include <unordered_map>
#include <vector>

namespace elg::detail {

namespace gpu {
class Device;
class Instance;
class PipelineCache;
class SharedImagePresenter;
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

    // Embedded UIs (ELGSPEC-0038): their targets are shared images that the host gives for each frame, so a frame is
    // kept until the host asks for it to be drawn. Their windows are not kept for a new device: the host shares its
    // images again.
    // Makes the pipelines that embedded UIs draw with into images of the formats that hosts share, so that a render
    // doesn't compile them on the host's thread, which has no stack for the drivers to do that on.
    void prepare_embedded();
    // Makes the target of embedded UI `id`, replacing the one it had, and returns its presenter.
    gpu::SharedImagePresenter& add_embedded(std::uint32_t id);
    // Runs the commands of a batch, and keeps its frames as the last of their UIs, without drawing them.
    void stage(RenderBatch& batch);
    // Draws the last frame of embedded UI `id` whole into the image its presenter has, and returns what became of it,
    // or nothing when the UI has no frame or no target. Throws gpu::DeviceLost when the device is lost.
    // `backdrop`, a texture of the UI's size or null, is what its backdrop blurs see under the content drawn before them
    // (ELGSPEC-0038.R15); without one, the UI's background color is.
    std::optional<FrameOutcome> draw_embedded(std::uint32_t id, const wgpu::Texture& backdrop);
    // Whether a frame was kept for UI `id`, and its size in pixels.
    [[nodiscard]] const WindowFrame* last_frame(std::uint32_t id) const;
    // The device, for what has to be made on it (shared images).
    [[nodiscard]] const gpu::Device& device() const;

private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
};

} // namespace elg::detail

#endif // ELG_RENDER_RENDER_SESSION_H
