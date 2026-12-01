// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Embedded UIs drawn into shared images (ELGSPEC-0038.R8, R9, R14), on a GPU: the images are textures of the renderer's
// own device, which need no sharing.

#include "gpu/device.h"
#include "gpu/instance.h"
#include "render/embedded_renderer.h"
#include "render/frame_mailbox.h"
#include "render_pixels.h"

#include <elg/embedded_host.h>
#include <elg/shapes.h>
#include <elg/styles.h>
#include <elg/views.h>

#include <catch2/catch_test_macros.hpp>

#include <webgpu/webgpu_cpp.h>

#include <algorithm>
#include <filesystem>
#include <atomic>
#include <cstring>
#include <chrono>
#include <memory>
#include <thread>
#include <vector>

using namespace elg;
using namespace elg::detail;

namespace {

// An image of the renderer's device, with the sRGB view format that shared images have.
class LocalImage final : public SharedImage {
public:
    LocalImage(const gpu::Device& device, std::uint32_t width, std::uint32_t height,
               wgpu::TextureFormat format = wgpu::TextureFormat::RGBA8Unorm)
        : device_(device) {
        const wgpu::TextureFormat views[] = {format == wgpu::TextureFormat::BGRA8Unorm ? wgpu::TextureFormat::BGRA8UnormSrgb
                                                                                      : wgpu::TextureFormat::RGBA8UnormSrgb};
        wgpu::TextureDescriptor descriptor;
        descriptor.label = "local shared image";
        descriptor.size = {width, height, 1};
        descriptor.format = format;
        descriptor.usage = wgpu::TextureUsage::RenderAttachment | wgpu::TextureUsage::CopySrc |
                           wgpu::TextureUsage::TextureBinding;
        descriptor.viewFormatCount = 1;
        descriptor.viewFormats = views;
        texture_ = device.handle().CreateTexture(&descriptor);
    }

    [[nodiscard]] wgpu::Texture texture() const override { return texture_; }
    void begin_access(const SyncPoint&) override { ++begun; }
    ReleasePoint end_access() override {
        ++ended;
        return {};
    }

    // The pixels, top row first: reading waits for the GPU, as a host's compositor does with the release point.
    [[nodiscard]] std::vector<std::uint8_t> read() const {
        const std::uint32_t w = texture_.GetWidth();
        const std::uint32_t h = texture_.GetHeight();
        const std::uint32_t row = (w * 4 + 255) / 256 * 256;
        wgpu::BufferDescriptor descriptor;
        descriptor.size = static_cast<std::uint64_t>(row) * h;
        descriptor.usage = wgpu::BufferUsage::CopyDst | wgpu::BufferUsage::MapRead;
        const wgpu::Buffer buffer = device_.handle().CreateBuffer(&descriptor);
        wgpu::TexelCopyTextureInfo source;
        source.texture = texture_;
        wgpu::TexelCopyBufferInfo destination;
        destination.buffer = buffer;
        destination.layout.bytesPerRow = row;
        destination.layout.rowsPerImage = h;
        const wgpu::Extent3D size{w, h, 1};
        const wgpu::CommandEncoder encoder = device_.handle().CreateCommandEncoder();
        encoder.CopyTextureToBuffer(&source, &destination, &size);
        device_.submit(encoder.Finish());
        bool mapped = false;
        const wgpu::Future future = buffer.MapAsync(wgpu::MapMode::Read, 0, descriptor.size,
                                                    wgpu::CallbackMode::WaitAnyOnly,
                                                    [&mapped](wgpu::MapAsyncStatus status, wgpu::StringView) {
                                                        mapped = status == wgpu::MapAsyncStatus::Success;
                                                    });
        device_.instance().handle().WaitAny(future, 60'000'000'000);
        REQUIRE(mapped);
        const auto* bytes = static_cast<const std::uint8_t*>(buffer.GetConstMappedRange(0, descriptor.size));
        std::vector<std::uint8_t> pixels(static_cast<std::size_t>(w) * h * 4);
        for (std::uint32_t y = 0; y < h; ++y) {
            std::memcpy(pixels.data() + static_cast<std::size_t>(y) * w * 4, bytes + static_cast<std::size_t>(y) * row,
                        static_cast<std::size_t>(w) * 4);
        }
        buffer.Unmap();
        return pixels;
    }

    int begun = 0;
    int ended = 0;

private:
    const gpu::Device& device_;
    wgpu::Texture texture_;
};

View sample_content() {
    return ZStack(Rectangle().fill(Color(0.1f, 0.3f, 0.8f, 1)),
                  RoundedRectangle(8).fill(Color(1, 0.8f, 0.2f, 1)).frame(30, 20),
                  Circle().fill(Color(0.9f, 0.1f, 0.2f, 1)).frame(16, 16).offset(20, -10));
}

} // namespace

TEST_CASE("an embedded UI drawn into a shared image matches the same frame drawn in a window", "[embedded][.gpu]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host({.wake = [&wakes] { ++wakes; }});
    EmbeddedUi& ui = host.create_ui({.content = [] { return sample_content(); }, .scale = 2, .size = Size{64, 48}});
    host.update();
    REQUIRE(host.frame().size() == 1);

    // The frame as the window path would draw it: taken from the mailbox, and given back for the renderer.
    FrameMailbox& mailbox = host.frame_mailbox();
    RenderBatch batch;
    REQUIRE(mailbox.try_take(batch));
    REQUIRE(batch.frames.size() == 1);
    const DisplayList list = batch.frames.front().list;
    const std::uint32_t id = EmbeddedHost::id(ui);
    for (RenderCommand& command : batch.commands) {
        mailbox.post(std::move(command));
    }
    for (WindowFrame& frame : batch.frames) {
        mailbox.post(std::move(frame));
    }

    elg_tests::PixelRenderer window;
    if (!window.draws()) {
        SKIP("no GPU draws here");
    }
    const elg_tests::Pixels expected = window.draw(list, 128, 96, 2);

    EmbeddedRenderer renderer(mailbox, host.render_kept());
    LocalImage image(renderer.device(), 128, 96);
    const std::uint64_t waits = gpu::Instance::waits();
    const EmbeddedRenderer::Result result = renderer.render(id, image, {});
    CHECK(gpu::Instance::waits() == waits); // rendering doesn't wait for the GPU (ELGSPEC-0038.R9)
    REQUIRE(result.status == EmbeddedRenderer::Status::ok);
    CHECK(image.begun == 1);
    CHECK(image.ended == 1);

    const std::vector<std::uint8_t> drawn = image.read();
    REQUIRE(drawn.size() == expected.rgba.size());
    CHECK(drawn[2] > 150); // the blue background, not an empty image
    int worst = 0;
    for (std::size_t i = 0; i < drawn.size(); ++i) {
        worst = std::max(worst, std::abs(static_cast<int>(drawn[i]) - static_cast<int>(expected.rgba[i])));
    }
    CHECK(worst <= 1); // within 1/255 (ELGSPEC-0038.R14)

    // Again with nothing new: the whole image is filled again, from the kept frame.
    LocalImage second(renderer.device(), 128, 96);
    REQUIRE(renderer.render(id, second, {}).status == EmbeddedRenderer::Status::ok);
    CHECK(second.read() == drawn);

    host.destroy_ui(ui);
}

TEST_CASE("rendering an embedded UI says when it has no frame or the image has the wrong size", "[embedded][.gpu]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host({.wake = [&wakes] { ++wakes; }});
    EmbeddedUi& ui = host.create_ui({.content = [] { return sample_content(); }, .scale = 1, .size = Size{40, 30}});
    const std::uint32_t id = EmbeddedHost::id(ui);
    EmbeddedRenderer renderer(host.frame_mailbox(), host.render_kept());
    LocalImage image(renderer.device(), 40, 30);
    if (renderer.device().backend() == wgpu::BackendType::Null) {
        SKIP("no GPU draws here");
    }
    CHECK(renderer.render(id, image, {}).status == EmbeddedRenderer::Status::no_frame);
    host.update();
    host.frame();
    LocalImage wrong(renderer.device(), 41, 30);
    CHECK(renderer.render(id, wrong, {}).status == EmbeddedRenderer::Status::size_mismatch);
    CHECK(wrong.begun == 0); // nothing was drawn, so the host's image was not touched
    CHECK(renderer.render(id, image, {}).status == EmbeddedRenderer::Status::ok);
    host.destroy_ui(ui);
}

TEST_CASE("a lost device says so, and a new one draws every embedded UI again", "[embedded][.gpu]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host({.wake = [&wakes] { ++wakes; }});
    EmbeddedUi& ui = host.create_ui({.content = [] { return sample_content(); }, .scale = 1, .size = Size{40, 30}});
    const std::uint32_t id = EmbeddedHost::id(ui);
    host.update();
    host.frame();

    auto renderer = std::make_unique<EmbeddedRenderer>(host.frame_mailbox(), host.render_kept());
    if (renderer->device().backend() == wgpu::BackendType::Null) {
        SKIP("no GPU draws here");
    }
    LocalImage first(renderer->device(), 40, 30);
    REQUIRE(renderer->render(id, first, {}).status == EmbeddedRenderer::Status::ok);
    const std::vector<std::uint8_t> before = first.read();

    renderer->device().handle().ForceLoss(wgpu::DeviceLostReason::Unknown, "lost on purpose");
    // Dawn reports the loss to the device's callbacks, which run when it is next ticked.
    CHECK_THROWS_AS(renderer->device().tick(), gpu::DeviceLost);
    LocalImage lost(renderer->device(), 40, 30);
    CHECK(renderer->render(id, lost, {}).status == EmbeddedRenderer::Status::device_lost);
    CHECK(renderer->render(id, lost, {}).status == EmbeddedRenderer::Status::device_lost); // it stays lost

    // A new device: the UI is drawn again from its kept frame, with nothing new from the UI thread.
    renderer = std::make_unique<EmbeddedRenderer>(host.frame_mailbox(), host.render_kept());
    LocalImage again(renderer->device(), 40, 30);
    REQUIRE(renderer->render(id, again, {}).status == EmbeddedRenderer::Status::ok);
    CHECK(again.read() == before);
    renderer.reset();
    host.destroy_ui(ui);
}

TEST_CASE("every embedded UI that was framed can be drawn, whichever is drawn first", "[embedded][.gpu]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host({.wake = [&wakes] { ++wakes; }});
    EmbeddedUi& first = host.create_ui({.content = [] { return Rectangle().fill(Color(0.8f, 0.1f, 0.1f, 1)); },
                                        .scale = 1,
                                        .size = Size{20, 10}});
    EmbeddedUi& second = host.create_ui({.content = [] { return Rectangle().fill(Color(0.1f, 0.1f, 0.8f, 1)); },
                                         .scale = 1,
                                         .size = Size{30, 12}});
    host.update();
    REQUIRE(host.frame().size() == 2);

    EmbeddedRenderer renderer(host.frame_mailbox(), host.render_kept());
    if (renderer.device().backend() == wgpu::BackendType::Null) {
        SKIP("no GPU draws here");
    }
    // The first draw takes the frames of both UIs from the mailbox: the second's must be kept for its own draw.
    LocalImage a(renderer.device(), 20, 10);
    LocalImage b(renderer.device(), 30, 12);
    REQUIRE(renderer.render(EmbeddedHost::id(first), a, {}).status == EmbeddedRenderer::Status::ok);
    REQUIRE(renderer.render(EmbeddedHost::id(second), b, {}).status == EmbeddedRenderer::Status::ok);
    const std::vector<std::uint8_t> red = a.read();
    const std::vector<std::uint8_t> blue = b.read();
    CHECK(red[0] > 150);
    CHECK(red[2] < 100);
    CHECK(blue[2] > 150);
    CHECK(blue[0] < 100);

    // A UI that is freed is gone from the renderer too: it has no frame to draw any more.
    const std::uint32_t gone = EmbeddedHost::id(second);
    host.destroy_ui(second);
    CHECK(renderer.render(gone, b, {}).status == EmbeddedRenderer::Status::no_frame);
    host.destroy_ui(first);
}

namespace {

// Fills a local image with one color, as a host's backdrop is drawn.
void fill(const gpu::Device& device, LocalImage& image, wgpu::Color color) {
    wgpu::RenderPassColorAttachment attachment;
    attachment.view = image.texture().CreateView();
    attachment.loadOp = wgpu::LoadOp::Clear;
    attachment.storeOp = wgpu::StoreOp::Store;
    attachment.clearValue = color;
    wgpu::RenderPassDescriptor descriptor;
    descriptor.colorAttachmentCount = 1;
    descriptor.colorAttachments = &attachment;
    const wgpu::CommandEncoder encoder = device.handle().CreateCommandEncoder();
    encoder.BeginRenderPass(&descriptor).End();
    device.submit(encoder.Finish());
}

} // namespace

TEST_CASE("backdrop blurs in an embedded UI see the host's backdrop, or the background color without one",
          "[embedded][.gpu]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host({.wake = [&wakes] { ++wakes; }});
    // A pane that blurs what lies behind it, over nothing else.
    EmbeddedUi& ui = host.create_ui({.content = [] { return Rectangle().fill(Color::clear).backdrop_blur(4); },
                                     .scale = 1,
                                     .size = Size{32, 32}});
    const std::uint32_t id = EmbeddedHost::id(ui);
    host.update();
    host.frame();
    EmbeddedRenderer renderer(host.frame_mailbox(), host.render_kept());
    if (renderer.device().backend() == wgpu::BackendType::Null) {
        SKIP("no GPU draws here");
    }

    LocalImage plain(renderer.device(), 32, 32);
    REQUIRE(renderer.render(id, plain, {}).status == EmbeddedRenderer::Status::ok);
    const std::vector<std::uint8_t> without = plain.read();

    LocalImage red(renderer.device(), 32, 32);
    fill(renderer.device(), red, wgpu::Color{1, 0, 0, 1});
    LocalImage with(renderer.device(), 32, 32);
    const EmbeddedRenderer::Result result = renderer.render(id, with, {}, &red, {});
    REQUIRE(result.status == EmbeddedRenderer::Status::ok);
    CHECK(red.begun == 1);
    CHECK(red.ended == 1);
    const std::vector<std::uint8_t> over_red = with.read();

    const auto center = static_cast<std::size_t>((16 * 32 + 16) * 4);
    // Over the host's red backdrop: red, blurred, and the backdrop itself is not drawn into the target elsewhere.
    CHECK(over_red[center] > 200);
    CHECK(over_red[center + 1] < 60);
    CHECK(over_red[center + 2] < 60);
    // Over nothing: the theme's background color, which isn't that red.
    CHECK(without[center + 1] > 100);
    CHECK(without != over_red);

    // The host stops sharing a backdrop: the blur shows the background again, though the UI didn't change.
    LocalImage later(renderer.device(), 32, 32);
    REQUIRE(renderer.render(id, later, {}).status == EmbeddedRenderer::Status::ok);
    CHECK(later.read() == without);
    // An image can't be its own backdrop.
    CHECK_THROWS_AS(renderer.render(id, later, {}, &later, {}), UsageError);
    host.destroy_ui(ui);
}

TEST_CASE("the device is made on the adapter with the ids the host names", "[embedded][.gpu]") {
    std::atomic<int> wakes = 0;
    EmbeddedHost host({.wake = [&wakes] { ++wakes; }});
    const EmbeddedRenderCaps first = host.render_begin(0, 0);
    if (first.adapter_vendor_id == 0 && first.adapter_device_id == 0) {
        SKIP("the GPU reports no ids");
    }
    // The same ids again: the same adapter.
    const EmbeddedRenderCaps again = host.render_begin(first.adapter_vendor_id, first.adapter_device_id);
    CHECK(again.adapter_vendor_id == first.adapter_vendor_id);
    CHECK(again.adapter_device_id == first.adapter_device_id);
    // None named after a device before: the new one is on the adapter of the first (a lost device's).
    const EmbeddedRenderCaps kept = host.render_begin(0, 0);
    CHECK(kept.adapter_vendor_id == first.adapter_vendor_id);
    CHECK(kept.adapter_device_id == first.adapter_device_id);
    // An adapter that isn't there is an error.
    host.render_end();
    EmbeddedHost other({.wake = [&wakes] { ++wakes; }});
    CHECK_THROWS_AS(other.render_begin(0xFFFE, 0xFFFD), GpuError);
}

#if defined(__linux__)
namespace {
int threads_of_process() {
    int count = 0;
    for ([[maybe_unused]] const auto& entry : std::filesystem::directory_iterator("/proc/self/task")) {
        ++count;
    }
    return count;
}
} // namespace

TEST_CASE("the render side and the last UI leave no thread of Elegance's running", "[embedded][.gpu]") {
    std::atomic<int> wakes = 0;
    std::thread([] {}).join(); // a sanitizer may start a thread of its own at the first one: it stays
    const int before = threads_of_process();
    {
        EmbeddedHost host({.wake = [&wakes] { ++wakes; }});
        EmbeddedUi& ui = host.create_ui({.content = [] { return sample_content(); }, .scale = 1, .size = Size{20, 20}});
        host.update();
        host.frame();
        {
            EmbeddedRenderer renderer(host.frame_mailbox(), host.render_kept());
            if (renderer.device().backend() == wgpu::BackendType::Null) {
                SKIP("no GPU draws here");
            }
            LocalImage image(renderer.device(), 20, 20);
            REQUIRE(renderer.render(EmbeddedHost::id(ui), image, {}).status == EmbeddedRenderer::Status::ok);
        } // the render side ends first
        host.destroy_ui(ui);
    }
    // The device's own threads (Dawn's) may take a moment to end after their owner; Elegance's don't outlive it.
    for (int i = 0; i < 100 && threads_of_process() > before; ++i) {
        std::this_thread::sleep_for(std::chrono::milliseconds(20));
    }
    CHECK(threads_of_process() <= before);
}
#endif
