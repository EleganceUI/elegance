// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "gpu/shared_image_presenter.h"

#include <webgpu/webgpu_cpp.h>

namespace elg::detail::gpu {

wgpu::TextureFormat SharedImagePresenter::srgb_view_format(wgpu::TextureFormat format) noexcept {
    switch (format) {
    case wgpu::TextureFormat::RGBA8Unorm:
    case wgpu::TextureFormat::RGBA8UnormSrgb: return wgpu::TextureFormat::RGBA8UnormSrgb;
    case wgpu::TextureFormat::BGRA8Unorm:
    case wgpu::TextureFormat::BGRA8UnormSrgb: return wgpu::TextureFormat::BGRA8UnormSrgb;
    default: return wgpu::TextureFormat::Undefined;
    }
}

void SharedImagePresenter::set_target(const wgpu::Texture& texture) {
    texture_ = texture;
    width_ = texture ? texture.GetWidth() : 0;
    height_ = texture ? texture.GetHeight() : 0;
    if (texture) {
        view_format_ = srgb_view_format(texture.GetFormat());
    }
}

wgpu::TextureView SharedImagePresenter::begin_frame(std::uint32_t width, std::uint32_t height,
                                                    const std::array<float, 4>& /*background*/) {
    // The host's image is the frame's size or the frame isn't drawn: the host resizes its images after a frame says
    // that its UI's size changed.
    if (!texture_ || width != width_ || height != height_) {
        return nullptr;
    }
    wgpu::TextureViewDescriptor descriptor;
    descriptor.label = "embedded UI";
    descriptor.format = view_format_;
    return texture_.CreateView(&descriptor);
}

wgpu::Texture SharedImagePresenter::copy_source() const {
    return (texture_ && (texture_.GetUsage() & wgpu::TextureUsage::CopySrc) != wgpu::TextureUsage::None) ? texture_
                                                                                                         : nullptr;
}

void SharedImagePresenter::end_frame(bool /*reads_backdrops*/, std::span<const Rect> /*drawn*/) {
    // The host composes the image; it reports no damage for it (ELGSPEC-0038.R8).
}

} // namespace elg::detail::gpu
