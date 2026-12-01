// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "render/render_thread.h"

#include "core/crash.h"
#include "core/log.h"
#include "core/profile.h"
#include "core/threads.h"
#include "gpu/atlas_texture.h"
#include "gpu/blur_renderer.h"
#include "gpu/device.h"
#include "gpu/instance.h"
#include "gpu/path_renderer.h"
#include "gpu/pipeline_cache.h"
#include "gpu/quad_renderer.h"
#include "gpu/texture_cache.h"
#include "gpu/webgpu.h"
#include "media/image_decode.h"
#include "media/video_source.h"
#include "render/frame_sources.h"
#include "render/gpu_image.h"
#include "render/render_session.h"

#include <elg/error.h>

#include <webgpu/webgpu_cpp.h>

#include <format>
#include <functional>
#include <numeric>
#include <array>
#include <memory>
#include <new>
#include <optional>
#include <unordered_map>
#include <vector>

namespace elg::detail {

namespace {

// The render thread makes the GPU's device, which takes a deep stack in the drivers (lavapipe, for one): it is given
// the stack that Linux gives a thread, not the system's default, which is 128 KiB on Mikros.
constexpr std::size_t kStackSize = std::size_t{8} << 20;

} // namespace

RenderThread::RenderThread(FrameMailbox& mailbox, MoveOnlyFunction<void()> on_error)
    : mailbox_(mailbox), on_error_(std::move(on_error)) {
    std::promise<void> ready;
    std::future<void> initialized = ready.get_future();
    thread_ = StackThread(kStackSize, [this, ready = std::move(ready)]() mutable { run(std::move(ready)); });
    try {
        initialized.get();
    } catch (...) {
        thread_.join();
        throw;
    }
}

RenderThread::~RenderThread() {
    mailbox_.request_stop();
    if (thread_.joinable()) {
        thread_.join();
    }
}

std::exception_ptr RenderThread::error() const {
    const std::lock_guard lock(error_mutex_);
    return error_;
}

namespace {

// The pipeline cache of the app's settings. Without one, the shaders are compiled each run, as with no cache.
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

void RenderThread::run(std::promise<void> ready) noexcept {
    // Presenting and video frames use COM on Windows (DXGI, DirectComposition, Media Foundation).
    ELG_THREAD_NAME("Elegance render");
    const ThreadSetup thread_setup;
    bool started = false;
    const auto fail = [&](const std::exception_ptr& error) {
        if (!started) {
            ready.set_exception(error);
            return;
        }
        {
            const std::lock_guard lock(error_mutex_);
            error_ = error;
        }
        on_error_();
    };

    try {
        // Decoders that make frames in GPU memory hand them to this renderer's device, once it
        // exists and while it runs.
        set_native_frame_importer({&imports_native_frames, &import_native_frame, &imported_frame_current});
        const gpu::Instance instance;
        // Made here, on this thread, and ended with it: nothing waits for the files.
        const std::shared_ptr<gpu::PipelineCache> cache = make_pipeline_cache();
        RenderKept kept;
        // Devices lost in a row before they drew anything: a GPU that loses every new device
        // can't draw, as if none could be made.
        constexpr int kMaxFruitlessDevices = 3;
        int fruitless = 0;
        for (;;) {
            const int drawn = frames_drawn_.load();
            try {
                draw(instance, cache, kept, ready, started);
                break; // the mailbox closed
            } catch (const gpu::DeviceLost& lost) {
                if (!started) {
                    throw; // the first device: the app doesn't start
                }
                fruitless = frames_drawn_.load() == drawn ? fruitless + 1 : 0;
                if (fruitless >= kMaxFruitlessDevices) {
                    throw GpuError(std::format("{}: {} devices in a row were lost before they drew anything",
                                               lost.what(), kMaxFruitlessDevices));
                }
                // A new device, or a GpuError when none can be made.
                log_warning("{}: drawing with a new device", lost.what());
            }
        }
    } catch (const Error&) {
        fail(std::current_exception());
    } catch (const std::bad_alloc&) {
        fail(std::current_exception());
    } catch (const std::exception& e) {
        internal_error(std::format("unexpected exception on the render thread: {}", e.what()));
    } catch (...) {
        internal_error("exception of unknown type on the render thread");
    }

    set_frame_waker({});
    mailbox_.close();
}

void RenderThread::draw(const gpu::Instance& instance, const std::shared_ptr<gpu::PipelineCache>& cache,
                        RenderKept& kept, std::promise<void>& ready, bool& started) {
    RenderSession session(instance, cache, kept, frames_drawn_);
    devices_made_.fetch_add(1);
    // The outcomes of the frames the UI thread built that this pass renders; handed over with mark_done.
    std::vector<FrameResult> results;

    if (!started) {
        ready.set_value();
        started = true;
        // Sources with new frames wake the render thread (when a window shows them).
        set_frame_waker([this] { mailbox_.wake(); });
    } else {
        session.redraw_all(results);
        if (kept.unfinished) {
            mailbox_.mark_done(*kept.unfinished, results);
            results.clear();
            kept.unfinished.reset();
        }
    }

    RenderBatch batch;
    // While videos that don't wake the render thread play (the Windows and macOS players and
    // cameras, until they do), look for their next frame every few milliseconds; otherwise
    // sleep until the UI thread posts work or a source wakes it.
    while (kept.sources.polling() ? mailbox_.take_for(batch, std::chrono::milliseconds(4)) : mailbox_.take(batch)) {
        session.run(batch, results);
        mailbox_.mark_done(batch.sequence, results);
        results.clear();
        kept.unfinished.reset();
    }
}

} // namespace elg::detail
