// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Lost surfaces and devices: a window whose surface is lost gets a new one, which its next frame
// is drawn on (ELGSPEC-0025.R1); a lost device is made again, and every window drawn again on the
// new one (ELGSPEC-0025.R4).

#include "gpu/device.h"
#include "gpu/instance.h"
#include "gpu/render_device.h"
#include "gpu/swapchain.h"
#include "platform/platform.h"
#include "render/frame_mailbox.h"
#include "render/render_thread.h"

#include <elg/app.h>

#include <catch2/catch_test_macros.hpp>

#include <webgpu/webgpu_cpp.h>

#include <atomic>
#include <chrono>
#include <cstdint>
#include <memory>
#include <vector>

namespace {

using namespace elg::detail;

gpu::SurfaceSource gpu_surface(const platform::SurfaceSource& source) {
    using From = platform::SurfaceSource::Kind;
    using To = gpu::SurfaceSource::Kind;
    To kind = To::none;
    switch (source.kind) {
    case From::none: kind = To::none; break;
    case From::win32: kind = To::win32; break;
    case From::metal: kind = To::metal; break;
    case From::xlib: kind = To::xlib; break;
    case From::wayland: kind = To::wayland; break;
    }
    return {.kind = kind, .display = source.display, .handle = source.handle, .xlib_window = source.xlib_window};
}

// Clears the window's next image and presents it. Whether there was an image to draw on.
bool draw_frame(const gpu::Device& device, gpu::Swapchain& swapchain, std::uint32_t width, std::uint32_t height) {
    const wgpu::TextureView view = swapchain.begin_frame(width, height, {0, 0, 0, 1});
    if (!view) {
        return false;
    }
    wgpu::RenderPassColorAttachment color;
    color.view = view;
    color.loadOp = wgpu::LoadOp::Clear;
    color.storeOp = wgpu::StoreOp::Store;
    color.clearValue = {0.2, 0.4, 0.6, 1};
    wgpu::RenderPassDescriptor pass;
    pass.colorAttachmentCount = 1;
    pass.colorAttachments = &color;
    const wgpu::CommandEncoder encoder = device.handle().CreateCommandEncoder();
    encoder.BeginRenderPass(&pass).End();
    device.submit(encoder.Finish());
    swapchain.end_frame(false, {});
    return true;
}

} // namespace

TEST_CASE("a window whose surface was lost draws its next frame on a new one", "[.gpu]") {
    const std::unique_ptr<platform::Platform> platform = platform::create_platform();
    elg::WindowDesc desc;
    desc.title = "lost surface";
    desc.width = 64;
    desc.height = 64;
    const std::unique_ptr<platform::Window> window = platform::create_window(desc);
    const platform::PixelSize size = window->pixel_size();
    const auto width = static_cast<std::uint32_t>(size.width);
    const auto height = static_cast<std::uint32_t>(size.height);

    const gpu::Instance instance;
    const gpu::Device device(instance);
    gpu::Swapchain swapchain(device, gpu_surface(window->surface_source()));
    REQUIRE(draw_frame(device, swapchain, width, height));
    CHECK(swapchain.surfaces_made() == 1);

    swapchain.lose_surface_for_testing();
    CHECK(draw_frame(device, swapchain, width, height)); // this frame, on the new surface
    CHECK(swapchain.surfaces_made() == 2);
    CHECK(draw_frame(device, swapchain, width, height));
    CHECK(swapchain.surfaces_made() == 2);
}

TEST_CASE("a lost device is made again and every window is drawn again on the new one", "[.gpu]") {
    using namespace std::chrono_literals;
    const std::unique_ptr<platform::Platform> platform = platform::create_platform();
    elg::WindowDesc desc;
    desc.title = "lost device";
    desc.width = 64;
    desc.height = 64;
    const std::unique_ptr<platform::Window> window = platform::create_window(desc);
    const platform::PixelSize size = window->pixel_size();

    FrameMailbox mailbox;
    std::atomic<int> stopped{0};
    const RenderThread renderer(mailbox, [&] { ++stopped; });
    mailbox.post(AddWindowCommand{.window_id = 1, .surface = gpu_surface(window->surface_source())});
    const WindowFrame frame{.window_id = 1, .pixel_width = size.width, .pixel_height = size.height, .scale = 1};
    REQUIRE(mailbox.wait_until_done(mailbox.post(frame), 5s));
    REQUIRE(renderer.frames_drawn() == 1);

    const std::shared_ptr<gpu::RenderDevice> lost = gpu::render_device();
    REQUIRE(lost);
    lost->device.ForceLoss(wgpu::DeviceLostReason::Unknown, "lost on purpose");
    // This frame finds the device lost: a new one draws the window again, from this frame.
    REQUIRE(mailbox.wait_until_done(mailbox.post(frame), 10s));
    CHECK(renderer.devices_made() == 2);
    CHECK(renderer.frames_drawn() == 2);
    CHECK(gpu::render_device() != lost); // GPU images publish to the new one
    CHECK_FALSE(lost->active);

    REQUIRE(mailbox.wait_until_done(mailbox.post(frame), 5s));
    CHECK(renderer.frames_drawn() == 3);
    CHECK(renderer.error() == nullptr);
    CHECK(stopped == 0);
}

TEST_CASE("the render thread tells the outcome of each frame, with the sequence the frame carried", "[.gpu]") {
    using namespace std::chrono_literals;
    const std::unique_ptr<platform::Platform> platform = platform::create_platform();
    elg::WindowDesc desc;
    desc.title = "frame outcomes";
    desc.width = 64;
    desc.height = 64;
    const std::unique_ptr<platform::Window> window = platform::create_window(desc);
    const platform::PixelSize size = window->pixel_size();

    FrameMailbox mailbox;
    const RenderThread renderer(mailbox, [] {});
    mailbox.post(AddWindowCommand{.window_id = 1, .surface = gpu_surface(window->surface_source())});
    const auto frame_of_width = [&](int width) {
        return WindowFrame{.window_id = 1, .pixel_width = width, .pixel_height = size.height, .scale = 1};
    };
    // Posts the frame and waits for it; gives the results taken since the last call.
    std::uint64_t sequence = 0;
    const auto render = [&](WindowFrame frame) {
        sequence = mailbox.post(std::move(frame));
        REQUIRE(mailbox.wait_until_done(sequence, 10s));
        std::vector<FrameResult> results;
        CHECK(mailbox.take_results(results, false) >= sequence);
        return results;
    };

    auto results = render(frame_of_width(size.width));
    REQUIRE(results.size() == 1);
    CHECK(results[0].window_id == 1);
    CHECK(results[0].sequence == sequence);
    CHECK(results[0].outcome == FrameOutcome::presented);

    results = render(frame_of_width(size.width)); // the same: nothing changed
    REQUIRE(results.size() == 1);
    CHECK(results[0].sequence == sequence);
    CHECK(results[0].outcome == FrameOutcome::no_damage);

    // Hidden, a window that changed is drawn, and nobody sees it.
    mailbox.post(WindowVisibilityCommand{.window_id = 1, .visible = false});
    results = render(frame_of_width(size.width + 1));
    REQUIRE(results.size() == 1);
    CHECK(results[0].sequence == sequence);
    CHECK(results[0].outcome == FrameOutcome::hidden);

    mailbox.post(WindowVisibilityCommand{.window_id = 1, .visible = true});
    results = render(frame_of_width(size.width));
    REQUIRE(results.size() == 1);
    CHECK(results[0].outcome == FrameOutcome::presented);
    CHECK(renderer.error() == nullptr);
}
