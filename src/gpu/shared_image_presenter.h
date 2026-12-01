// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_GPU_SHARED_IMAGE_PRESENTER_H
#define ELG_GPU_SHARED_IMAGE_PRESENTER_H

#include "gpu/presenter.h"

#include <webgpu/webgpu_cpp.h>

namespace elg::detail::gpu {

// The presenter of an embedded UI (ELGSPEC-0038.R8): its frames go into the image that the host shares for each render,
// not to a window. The image is set before the frame (set_target()), and the host's access to it begins and ends around
// the frame; this class only makes the view to draw into. Render thread only.
class SharedImagePresenter final : public Presenter {
public:
    SharedImagePresenter() = default;

    // The image the next frame is drawn into: its size and format are those of the frame. It is sampled and drawn
    // through its sRGB view, as the images of windows are, so its format must be the UNORM one with the sRGB one
    // among the view formats.
    void set_target(const wgpu::Texture& texture);

    wgpu::TextureView begin_frame(std::uint32_t width, std::uint32_t height,
                                  const std::array<float, 4>& background) override;
    [[nodiscard]] wgpu::TextureFormat view_format() const noexcept override { return view_format_; }
    [[nodiscard]] std::uint32_t width() const noexcept override { return width_; }
    [[nodiscard]] std::uint32_t height() const noexcept override { return height_; }
    [[nodiscard]] wgpu::Texture copy_source() const override;
    void end_frame(bool reads_backdrops, std::span<const Rect> drawn) override;

    // The sRGB format that views of `format` draw with, or Undefined when the format isn't one a shared image has.
    static wgpu::TextureFormat srgb_view_format(wgpu::TextureFormat format) noexcept;

private:
    wgpu::Texture texture_;
    wgpu::TextureFormat view_format_ = wgpu::TextureFormat::RGBA8UnormSrgb;
    std::uint32_t width_ = 0;
    std::uint32_t height_ = 0;
};

} // namespace elg::detail::gpu

#endif // ELG_GPU_SHARED_IMAGE_PRESENTER_H
