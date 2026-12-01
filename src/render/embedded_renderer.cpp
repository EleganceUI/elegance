// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "render/embedded_renderer.h"

#include "core/log.h"
#include "core/profile.h"
#include "core/scope_exit.h"
#include "core/threads.h"
#include "gpu/device.h"
#include "gpu/instance.h"
#include "gpu/pipeline_cache.h"
#include "gpu/shared_image_presenter.h"

#include <elg/error.h>

#include <webgpu/webgpu_cpp.h>

#include <exception>
#include <future>
#include <new>
#include <unordered_map>

namespace elg::detail {

namespace {

// The device is made with the stack that Linux gives a thread, not the system's default, which is 128 KiB on Mikros:
// the drivers (lavapipe, for one) use a deep one.
constexpr std::size_t kStackSize = std::size_t{8} << 20;

std::shared_ptr<gpu::PipelineCache> make_pipeline_cache() {
    try {
        return std::make_shared<gpu::PipelineCache>(gpu::pipeline_cache_settings_from_environment());
    } catch (const std::bad_alloc&) {
        throw;
    } catch (const std::exception& e) {
        log_warning("pipeline cache: not used, because its settings couldn't be read: {}", e.what());
        return nullptr;
    }
}

} // namespace

struct EmbeddedRenderer::Objects {
    explicit Objects(gpu::AdapterIds ids) : instance(ids) {}
    gpu::Instance instance;
    std::shared_ptr<gpu::PipelineCache> cache = make_pipeline_cache();
    std::unique_ptr<RenderSession> session;
    // The presenter of each UI, and the format of the images it was made for.
    struct Target {
        gpu::SharedImagePresenter* presenter = nullptr;
        wgpu::TextureFormat format = wgpu::TextureFormat::Undefined;
    };
    std::unordered_map<std::uint32_t, Target> targets;
    RenderBatch batch;
};

EmbeddedRenderer::EmbeddedRenderer(FrameMailbox& mailbox, RenderKept& kept, std::uint32_t adapter_vendor_id,
                                   std::uint32_t adapter_device_id)
    : mailbox_(mailbox), kept_(kept),
      objects_(std::make_unique<Objects>(gpu::AdapterIds{adapter_vendor_id, adapter_device_id})) {
    std::promise<void> ready;
    std::future<void> made = ready.get_future();
    // The device is made on a thread that ends as soon as it has, with the setup of Elegance's other threads.
    StackThread thread(kStackSize, [&] {
        ELG_THREAD_NAME("Elegance device");
        const ThreadSetup setup;
        try {
            objects_->session = std::make_unique<RenderSession>(objects_->instance, objects_->cache, kept_, frames_drawn_);
            objects_->session->prepare_embedded();
            ready.set_value();
        } catch (...) {
            ready.set_exception(std::current_exception());
        }
    });
    try {
        made.get();
    } catch (...) {
        thread.join();
        throw;
    }
    thread.join();
}

EmbeddedRenderer::~EmbeddedRenderer() = default;

std::uint32_t EmbeddedRenderer::adapter_vendor_id() const {
    wgpu::AdapterInfo info;
    objects_->session->device().adapter().GetInfo(&info);
    return info.vendorID;
}

std::uint32_t EmbeddedRenderer::adapter_device_id() const {
    wgpu::AdapterInfo info;
    objects_->session->device().adapter().GetInfo(&info);
    return info.deviceID;
}

const gpu::Device& EmbeddedRenderer::device() const {
    return objects_->session->device();
}

EmbeddedRenderer::Result EmbeddedRenderer::render(std::uint32_t ui_id, SharedImage& target, const SyncPoint& acquire,
                                                  SharedImage* backdrop, const SyncPoint& backdrop_acquire) {
    Result result;
    if (lost_) {
        result.status = Status::device_lost;
        return result;
    }
    Objects& o = *objects_;
    try {
        const wgpu::Texture texture = target.texture();
        // Frames that the UI thread posted come first, so that the UI's own come in.
        Objects::Target& entry = o.targets[ui_id];
        if (entry.presenter == nullptr || entry.format != texture.GetFormat()) {
            entry.presenter = &o.session->add_embedded(ui_id);
            entry.format = texture.GetFormat();
        }
        if (mailbox_.try_take(o.batch)) {
            o.session->stage(o.batch);
        }
        const WindowFrame* frame = o.session->last_frame(ui_id);
        if (frame == nullptr) {
            result.status = Status::no_frame;
            return result;
        }
        if (backdrop == &target) {
            throw UsageError("embedded UIs: the backdrop can't be the image that is drawn into");
        }
        const wgpu::Texture backdrop_texture = backdrop != nullptr ? backdrop->texture() : wgpu::Texture();
        if (backdrop_texture && (backdrop_texture.GetUsage() & wgpu::TextureUsage::TextureBinding) ==
                                    wgpu::TextureUsage::None) {
            throw UsageError("embedded UIs: the backdrop image was shared without being sampled");
        }
        if (static_cast<std::uint32_t>(frame->pixel_width) != texture.GetWidth() ||
            static_cast<std::uint32_t>(frame->pixel_height) != texture.GetHeight() ||
            (backdrop_texture && (backdrop_texture.GetWidth() != texture.GetWidth() ||
                                  backdrop_texture.GetHeight() != texture.GetHeight()))) {
            result.status = Status::size_mismatch;
            return result;
        }
        entry.presenter->set_target(texture);
        target.begin_access(acquire);
        bool ended = false;
        bool backdrop_begun = false;
        bool backdrop_ended = false;
        const ScopeExit end([&] {
            // Each access ends on its own, also when the other one's end failed.
            if (!ended) {
                try {
                    (void)target.end_access();
                } catch (...) {
                    // Swallowed: the frame failed, and that is what the caller hears.
                }
            }
            if (backdrop_begun && !backdrop_ended) {
                try {
                    (void)backdrop->end_access();
                } catch (...) {
                    // Swallowed: as above.
                }
            }
        });
        if (backdrop != nullptr) {
            backdrop->begin_access(backdrop_acquire);
            backdrop_begun = true;
        }
        o.session->draw_embedded(ui_id, backdrop_texture);
        ended = true; // ended here, once, whether that works or not
        result.target = target.end_access();
        if (backdrop != nullptr) {
            backdrop_ended = true;
            result.backdrop = backdrop->end_access();
        }
        return result;
    } catch (const gpu::DeviceLost&) {
        lost_ = true;
        result.status = Status::device_lost;
        return result;
    }
}

} // namespace elg::detail
