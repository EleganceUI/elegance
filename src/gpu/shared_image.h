// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_GPU_SHARED_IMAGE_H
#define ELG_GPU_SHARED_IMAGE_H

// The images and the synchronization points that a host shares with Elegance to draw embedded UIs into
// (ELGSPEC-0038.R8, ELGSPEC-0038.R10). What they are depends on the platform: on Mikros, memory objects and kernel
// timelines (gpu/mikros/shared_image.cpp); the tests use images of their own device and no points.

#include "gpu/webgpu_types.h"

#include <cstdint>
#include <memory>

namespace elg::detail::gpu {

// A timeline that the host's acquire points and Elegance's release points are on.
class SharedTimeline {
public:
    SharedTimeline() = default;
    SharedTimeline(const SharedTimeline&) = delete;
    SharedTimeline& operator=(const SharedTimeline&) = delete;
    SharedTimeline(SharedTimeline&&) = delete;
    SharedTimeline& operator=(SharedTimeline&&) = delete;
    virtual ~SharedTimeline() = default;

    // The WebGPU fence of the timeline; null for a timeline that has none (the tests').
    [[nodiscard]] virtual wgpu::SharedFence fence() const = 0;
};

// A point on a timeline that is reached when its value is signaled; no timeline: it has been reached.
struct SyncPoint {
    const SharedTimeline* timeline = nullptr;
    std::uint64_t value = 0;
    // Vulkan: the layouts of the image's ownership transfer from the host to Elegance (as the host released it).
    std::int32_t vk_old_layout = 0;
    std::int32_t vk_new_layout = 0;
};

// What the host waits for after a render: the kind of its handle (0: nothing to wait for), the handle (borrowed from
// the image, which keeps it until its next access ends or it is freed; the host duplicates it), the timeline value,
// and, for Vulkan, the layouts of the ownership transfer back to the host.
struct ReleasePoint {
    std::uint32_t kind = 0;
    std::uint32_t handle = 0;
    std::uint64_t value = 0;
    std::int32_t vk_old_layout = 0;
    std::int32_t vk_new_layout = 0;
};

// An image of the host's, as a texture of Elegance's device that it draws into.
class SharedImage {
public:
    SharedImage() = default;
    SharedImage(const SharedImage&) = delete;
    SharedImage& operator=(const SharedImage&) = delete;
    SharedImage(SharedImage&&) = delete;
    SharedImage& operator=(SharedImage&&) = delete;
    virtual ~SharedImage() = default;

    [[nodiscard]] virtual wgpu::Texture texture() const = 0;
    // Elegance's use of the image starts when `acquire` is reached: the GPU waits for it, not the calling thread.
    virtual void begin_access(const SyncPoint& acquire) = 0;
    // Its use ends; the host waits for the returned point before it reads the image.
    virtual ReleasePoint end_access() = 0;
};

} // namespace elg::detail::gpu

#endif // ELG_GPU_SHARED_IMAGE_H
