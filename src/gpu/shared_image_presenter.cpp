// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "gpu/shared_image_presenter.h"

#include <webgpu/webgpu_cpp.h>

namespace elg::detail::gpu {

struct SharedImagePresenter::State {
    wgpu::Texture texture;
    wgpu::TextureFormat view_format = wgpu::TextureFormat::RGBA8UnormSrgb;
    std::uint32_t width = 0;
    std::uint32_t height = 0;
};

namespace {

// The sRGB format that views of `format` draw with, or Undefined when the format isn't one a shared image has.
wgpu::TextureFormat srgb_view_format(wgpu::TextureFormat format) noexcept {
    switch (format) {
    case wgpu::TextureFormat::RGBA8Unorm:
    case wgpu::TextureFormat::RGBA8UnormSrgb: return wgpu::TextureFormat::RGBA8UnormSrgb;
    case wgpu::TextureFormat::BGRA8Unorm:
    case wgpu::TextureFormat::BGRA8UnormSrgb: return wgpu::TextureFormat::BGRA8UnormSrgb;
    default: return wgpu::TextureFormat::Undefined;
    }
}

} // namespace

SharedImagePresenter::SharedImagePresenter() : state_(std::make_unique<State>()) {}

SharedImagePresenter::~SharedImagePresenter() = default;

wgpu::TextureFormat SharedImagePresenter::view_format() const noexcept {
    return state_->view_format;
}

std::uint32_t SharedImagePresenter::width() const noexcept {
    return state_->width;
}

std::uint32_t SharedImagePresenter::height() const noexcept {
    return state_->height;
}

void SharedImagePresenter::set_target(const wgpu::Texture& texture) {
    State& s = *state_;
    s.texture = texture;
    s.width = texture ? texture.GetWidth() : 0;
    s.height = texture ? texture.GetHeight() : 0;
    if (texture) {
        s.view_format = srgb_view_format(texture.GetFormat());
    }
}

wgpu::TextureView SharedImagePresenter::begin_frame(std::uint32_t width, std::uint32_t height,
                                                    const std::array<float, 4>& /*background*/) {
    // The host's image is the frame's size or the frame isn't drawn: the host resizes its images after a frame says
    // that its UI's size changed.
    const State& s = *state_;
    if (!s.texture || width != s.width || height != s.height) {
        return nullptr;
    }
    wgpu::TextureViewDescriptor descriptor;
    descriptor.label = "embedded UI";
    descriptor.format = s.view_format;
    return s.texture.CreateView(&descriptor);
}

wgpu::Texture SharedImagePresenter::copy_source() const {
    const State& s = *state_;
    return (s.texture && (s.texture.GetUsage() & wgpu::TextureUsage::CopySrc) != wgpu::TextureUsage::None) ? s.texture
                                                                                                          : nullptr;
}

void SharedImagePresenter::end_frame(bool /*reads_backdrops*/, std::span<const Rect> /*drawn*/) {
    // The host composes the image; it reports no damage for it (ELGSPEC-0038.R8).
}

} // namespace elg::detail::gpu
