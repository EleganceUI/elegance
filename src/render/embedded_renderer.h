// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_RENDER_EMBEDDED_RENDERER_H
#define ELG_RENDER_EMBEDDED_RENDERER_H

#include "render/frame_mailbox.h"
#include "render/render_session.h"
#include "gpu/shared_image.h"

#include <atomic>
#include <cstdint>
#include <memory>

namespace elg::detail {

using gpu::ReleasePoint;
using gpu::SharedImage;
using gpu::SyncPoint;

namespace gpu {
class Instance;
class PipelineCache;
class Device;
} // namespace gpu

// Draws embedded UIs into the images that the host shares (ELGSPEC-0038.R8), on the host's render thread. Its GPU device
// is made on a thread of its own that ends with it, so that the host's thread needs no stack for the drivers (the first
// pipelines made on the device are made there too). It never waits for the GPU or the UI thread when it draws
// (ELGSPEC-0038.R9).
class EmbeddedRenderer {
public:
    enum class Status : std::uint8_t {
        ok,
        device_lost,   // the device is lost: make a new renderer, share the images again and render again
        size_mismatch, // the image is not the size of the UI's last frame
        no_frame,      // the UI has no frame yet
    };
    struct Result {
        Status status = Status::ok;
        ReleasePoint target;
        ReleasePoint backdrop; // when a backdrop was given
    };

    // Makes the device and blocks until it exists. `mailbox` has the frames of the UIs, `kept` what a new device starts
    // from; both outlive the renderer. Throws elg::GpuError (or UsageError) when no device can be made.
    // The device is made on the adapter with these PCI ids (0: any).
    EmbeddedRenderer(FrameMailbox& mailbox, RenderKept& kept, std::uint32_t adapter_vendor_id = 0,
                     std::uint32_t adapter_device_id = 0);
    // Ends the device, and the threads that it started.
    ~EmbeddedRenderer();

    EmbeddedRenderer(const EmbeddedRenderer&) = delete;
    EmbeddedRenderer& operator=(const EmbeddedRenderer&) = delete;
    EmbeddedRenderer(EmbeddedRenderer&&) = delete;
    EmbeddedRenderer& operator=(EmbeddedRenderer&&) = delete;

    // Draws the latest frame of embedded UI `ui_id` into `target`, once `acquire` is reached. Returns when the GPU work
    // is submitted, with the point to wait for before reading the image. The render thread only.
    // `backdrop`, when given, is an image of the target's size that the UI's backdrop blurs see under the content drawn
    // before them, with its own acquire point (ELGSPEC-0038.R15); the result has its release point.
    Result render(std::uint32_t ui_id, SharedImage& target, const SyncPoint& acquire, SharedImage* backdrop = nullptr,
                  const SyncPoint& backdrop_acquire = {});

    // The PCI ids of the adapter that the device is on.
    [[nodiscard]] std::uint32_t adapter_vendor_id() const;
    [[nodiscard]] std::uint32_t adapter_device_id() const;
    // The device of the session, for the images that are shared with it.
    [[nodiscard]] const gpu::Device& device() const;
    // How many frames of UIs it drew.
    [[nodiscard]] int frames_drawn() const noexcept { return frames_drawn_.load(); }

private:
    struct Objects;

    FrameMailbox& mailbox_;
    RenderKept& kept_;
    std::atomic<int> frames_drawn_{0};
    std::unique_ptr<Objects> objects_;
    bool lost_ = false;
};

} // namespace elg::detail

#endif // ELG_RENDER_EMBEDDED_RENDERER_H
