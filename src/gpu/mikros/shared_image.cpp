// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// The shared images of embedding mode on Mikros (ELGSPEC-0040.R26, ELGSPEC-0038.R10): memory objects and timelines of
// the kernel, which Dawn's Vulkan backend imports by their handles (the SharedTextureMemoryMikrosHandle and
// SharedFenceVkSemaphoreMikrosHandle features of the Mikros branch of the fork).

#include "gpu/device.h"
#include "gpu/instance.h"
#include "gpu/shared_image_import.h"

#include <elg/error.h>

#include <webgpu/webgpu_cpp.h>

#include <format>
#include <optional>

namespace elg::detail::gpu {

namespace {

constexpr std::uint32_t kFormatRgba8 = 1;
constexpr std::uint32_t kFormatBgra8 = 2;

// Collects the validation error of what is done in its scope; waits for the device to say so, which an import may.
class ValidationScope {
public:
    explicit ValidationScope(const Device& device) : device_(device) {
        device_.handle().PushErrorScope(wgpu::ErrorFilter::Validation);
    }
    ValidationScope(const ValidationScope&) = delete;
    ValidationScope& operator=(const ValidationScope&) = delete;
    ValidationScope(ValidationScope&&) = delete;
    ValidationScope& operator=(ValidationScope&&) = delete;
    ~ValidationScope() {
        if (!popped_) {
            (void)finish();
        }
    }
    // The message of the validation error, if there was one.
    std::optional<std::string> finish() {
        popped_ = true;
        std::optional<std::string> message;
        const wgpu::Future future = device_.handle().PopErrorScope(
            wgpu::CallbackMode::WaitAnyOnly,
            [&message](wgpu::PopErrorScopeStatus, wgpu::ErrorType type, wgpu::StringView text) {
                if (type != wgpu::ErrorType::NoError) {
                    message = std::string(text.data, text.length);
                }
            });
        device_.instance().wait(future);
        return message;
    }

private:
    const Device& device_;
    bool popped_ = false;
};

wgpu::TextureFormat stored_format(std::uint32_t format) {
    return format == kFormatBgra8 ? wgpu::TextureFormat::BGRA8Unorm : wgpu::TextureFormat::RGBA8Unorm;
}

wgpu::TextureFormat sampled_format(std::uint32_t format) {
    return format == kFormatBgra8 ? wgpu::TextureFormat::BGRA8UnormSrgb : wgpu::TextureFormat::RGBA8UnormSrgb;
}

class MikrosTimeline final : public SharedTimeline {
public:
    MikrosTimeline(const Device& device, std::uint32_t handle) {
        if (handle == 0) {
            throw UsageError("a timeline to share needs a handle: 0 is none");
        }
        wgpu::SharedFenceVkSemaphoreMikrosHandleDescriptor mikros;
        mikros.handle = handle;
        wgpu::SharedFenceDescriptor descriptor;
        descriptor.nextInChain = &mikros;
        ValidationScope scope(device);
        fence_ = device.handle().ImportSharedFence(&descriptor);
        const std::optional<std::string> error = scope.finish();
        if (!fence_ || error) {
            throw GpuError(std::format("the device could not import the timeline{}", error ? ": " + *error : std::string()));
        }
    }

    [[nodiscard]] wgpu::SharedFence fence() const override { return fence_; }

private:
    wgpu::SharedFence fence_;
};

class MikrosImage final : public SharedImage {
public:
    MikrosImage(const Device& device, const SharedImageDescriptor& descriptor) {
        if (descriptor.kind != kImageKindMikrosHandle) {
            throw UsageError(std::format("the image kind {} can't be shared here", descriptor.kind));
        }
        if (descriptor.width == 0 || descriptor.height == 0 || descriptor.width > device.max_texture_side() ||
            descriptor.height > device.max_texture_side()) {
            throw UsageError("the image to share has a size that the device can't have: 0, or above its limit");
        }
        if (descriptor.format != kFormatRgba8 && descriptor.format != kFormatBgra8) {
            throw UsageError("the image to share must be RGBA8 or BGRA8");
        }
        if (descriptor.memory_handle == 0 || descriptor.vk_image_create_info == nullptr) {
            throw UsageError("the image to share needs a memory handle (0 is none) and its image description");
        }
        const wgpu::TextureFormat stored = stored_format(descriptor.format);
        const wgpu::TextureFormat sampled = sampled_format(descriptor.format);

        ValidationScope scope(device);
        wgpu::SharedTextureMemoryMikrosHandleDescriptor mikros;
        mikros.vkImageCreateInfo = descriptor.vk_image_create_info;
        mikros.memoryHandle = descriptor.memory_handle;
        mikros.handleType = wgpu::SharedTextureMemoryMikrosHandleType::MemoryObject;
        mikros.memoryTypeIndex = descriptor.vk_memory_type_index;
        mikros.allocationSize = descriptor.vk_allocation_size;
        mikros.dedicatedAllocation = descriptor.vk_dedicated_allocation != 0;
        wgpu::SharedTextureMemoryDescriptor memory;
        memory.nextInChain = &mikros;
        memory_ = device.handle().ImportSharedTextureMemory(&memory);
        wgpu::SharedTextureMemoryProperties properties;
        bool ok = memory_ && memory_.GetProperties(&properties) == wgpu::Status::Success;
        constexpr wgpu::TextureUsage kNeeded = wgpu::TextureUsage::RenderAttachment;
        ok = ok && properties.format == stored && properties.size.width == descriptor.width &&
             properties.size.height == descriptor.height && properties.size.depthOrArrayLayers == 1 &&
             (properties.usage & kNeeded) == kNeeded;
        if (ok) {
            // What the image can be used for, among what a frame uses: drawn into, sampled for backdrops, copied from.
            wgpu::TextureDescriptor texture;
            texture.size = {descriptor.width, descriptor.height, 1};
            texture.format = stored;
            texture.usage = properties.usage & (wgpu::TextureUsage::RenderAttachment | wgpu::TextureUsage::TextureBinding |
                                                wgpu::TextureUsage::CopySrc);
            texture.viewFormatCount = 1;
            texture.viewFormats = &sampled;
            texture_ = memory_.CreateTexture(&texture);
            ok = bool(texture_);
        }
        const std::optional<std::string> error = scope.finish();
        if (!ok || error) {
            throw GpuError(std::format("the device could not import the image{}", error ? ": " + *error : std::string()));
        }
    }

    ~MikrosImage() override {
        if (begun_) {
            try {
                (void)end_access();
            } catch (...) {
                // Swallowed: the device is going, and a destructor can't say so.
            }
        }
    }

    [[nodiscard]] wgpu::Texture texture() const override { return texture_; }

    void begin_access(const SyncPoint& acquire) override {
        wgpu::SharedFence fence;
        wgpu::SharedTextureMemoryBeginAccessDescriptor access;
        access.initialized = true;
        access.concurrentRead = false;
        if (acquire.timeline != nullptr) {
            fence = acquire.timeline->fence();
            access.fenceCount = access.signaledValueCount = 1;
            access.fences = &fence;
            access.signaledValues = &acquire.value;
        }
        wgpu::SharedTextureMemoryVkImageLayoutBeginState layouts;
        layouts.oldLayout = acquire.vk_old_layout;
        layouts.newLayout = acquire.vk_new_layout;
        access.nextInChain = &layouts;
        if (memory_.BeginAccess(texture_, &access) != wgpu::Status::Success) {
            throw GpuError("the device could not begin access to the shared image");
        }
        begun_ = true;
    }

    ReleasePoint end_access() override {
        begun_ = false;
        wgpu::SharedTextureMemoryEndAccessState end;
        wgpu::SharedTextureMemoryVkImageLayoutEndState layouts;
        end.nextInChain = &layouts;
        if (memory_.EndAccess(texture_, &end) != wgpu::Status::Success || end.fenceCount != end.signaledValueCount ||
            end.fenceCount > 1) {
            throw GpuError("the device could not end access to the shared image");
        }
        ReleasePoint release;
        release.vk_old_layout = layouts.oldLayout;
        release.vk_new_layout = layouts.newLayout;
        if (end.fenceCount == 1) {
            wgpu::SharedFenceVkSemaphoreMikrosHandleExportInfo mikros;
            wgpu::SharedFenceExportInfo info;
            info.nextInChain = &mikros;
            end.fences[0].ExportInfo(&info);
            if (info.type != wgpu::SharedFenceType::VkSemaphoreMikrosHandle || mikros.handle == 0) {
                throw GpuError("the release point of the shared image is not a timeline of the kernel");
            }
            // The handle is the fence's own: the image keeps the fence, so the handle stays valid until the next access
            // ends or the image is freed, and the host duplicates it to keep it longer.
            release_fence_ = end.fences[0];
            release.kind = kSyncKindMikrosTimeline;
            release.handle = mikros.handle;
            release.value = end.signaledValues[0];
        }
        return release;
    }

private:
    wgpu::SharedTextureMemory memory_;
    wgpu::Texture texture_;
    wgpu::SharedFence release_fence_;
    bool begun_ = false;
};

} // namespace

void add_shared_features(const wgpu::Adapter& adapter, std::vector<wgpu::FeatureName>& features) {
    // Both, or neither: an image can't be imported without the fence feature.
    if (adapter.HasFeature(wgpu::FeatureName::SharedTextureMemoryMikrosHandle) &&
        adapter.HasFeature(wgpu::FeatureName::SharedFenceVkSemaphoreMikrosHandle)) {
        features.push_back(wgpu::FeatureName::SharedTextureMemoryMikrosHandle);
        features.push_back(wgpu::FeatureName::SharedFenceVkSemaphoreMikrosHandle);
    }
}

SharedCapabilities shared_capabilities(const Device& device) {
    SharedCapabilities capabilities;
    if (device.has_feature(wgpu::FeatureName::SharedTextureMemoryMikrosHandle) &&
        device.has_feature(wgpu::FeatureName::SharedFenceVkSemaphoreMikrosHandle)) {
        capabilities.image_kinds = 1u << (kImageKindMikrosHandle - 1);
        capabilities.sync_kinds = 1u << (kSyncKindMikrosTimeline - 1);
    }
    return capabilities;
}

std::unique_ptr<SharedImage> import_shared_image(const Device& device, const SharedImageDescriptor& descriptor) {
    if ((shared_capabilities(device).image_kinds & (1u << (kImageKindMikrosHandle - 1))) == 0) {
        throw UsageError("the device can't import images shared by handle");
    }
    return std::make_unique<MikrosImage>(device, descriptor);
}

std::unique_ptr<SharedTimeline> import_shared_timeline(const Device& device, std::uint32_t kind, std::uint32_t handle) {
    if (kind != kSyncKindMikrosTimeline || (shared_capabilities(device).sync_kinds & 1u) == 0) {
        throw UsageError("the device can't import timelines of this kind");
    }
    return std::make_unique<MikrosTimeline>(device, handle);
}

} // namespace elg::detail::gpu
