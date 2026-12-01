// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_GPU_SHARED_IMAGE_IMPORT_H
#define ELG_GPU_SHARED_IMAGE_IMPORT_H

// GPU's backend interface (ELGSPEC-0001.R4): how the images and timelines that a host shares become textures and fences
// of Elegance's device (ELGSPEC-0038.R10), implemented by the platform: gpu/mikros/shared_image.cpp on Mikros, and
// gpu/shared_image_unsupported.cpp where no kind is offered.

#include "gpu/shared_image.h"
#include "gpu/webgpu_types.h"

#include <cstdint>
#include <memory>
#include <vector>

namespace elg::detail::gpu {

class Device;

// The kinds of images and of timelines that a host can share, as the bits of Capabilities.
inline constexpr std::uint32_t kImageKindMikrosHandle = 1; // a memory object of the Mikros kernel (bit 0)
inline constexpr std::uint32_t kSyncKindMikrosTimeline = 1; // a timeline of the Mikros kernel (bit 0)

struct SharedCapabilities {
    std::uint32_t image_kinds = 0; // bit (kind - 1) for each kind of image the device can import
    std::uint32_t sync_kinds = 0;  // bit (kind - 1) for each kind of timeline
};

struct SharedImageDescriptor {
    std::uint32_t kind = 0;
    std::uint32_t format = 0; // 1: RGBA8, 2: BGRA8 (the UNORM format; the sRGB one is the view)
    std::uint32_t width = 0;
    std::uint32_t height = 0;
    std::uint32_t memory_handle = 0;
    const void* vk_image_create_info = nullptr; // read during the import
    std::uint32_t vk_memory_type_index = 0;
    std::uint32_t vk_dedicated_allocation = 0;
    std::uint64_t vk_allocation_size = 0;
};

// Adds to `features` the optional features of `adapter` that sharing of the platform's kinds needs, before the device
// is made with them.
void add_shared_features(const wgpu::Adapter& adapter, std::vector<wgpu::FeatureName>& features);
// What `device` can import.
SharedCapabilities shared_capabilities(const Device& device);
// Imports an image the host shares; blocks until the device has accepted it. Throws elg::UsageError when the kind or
// the description is not one it can import, and elg::GpuError when the import fails.
std::unique_ptr<SharedImage> import_shared_image(const Device& device, const SharedImageDescriptor& descriptor);
// Imports a timeline the host shares, by the platform's handle.
std::unique_ptr<SharedTimeline> import_shared_timeline(const Device& device, std::uint32_t kind, std::uint32_t handle);

} // namespace elg::detail::gpu

#endif // ELG_GPU_SHARED_IMAGE_IMPORT_H
