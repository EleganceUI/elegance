// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "render/render_session.h"

#include "core/profile.h"
#include "core/scope_exit.h"
#include "gpu/atlas_texture.h"
#include "gpu/blur_renderer.h"
#include "gpu/device.h"
#include "gpu/instance.h"
#include "gpu/path_renderer.h"
#include "gpu/shared_image_presenter.h"
#include "gpu/quad_renderer.h"
#include "gpu/texture_cache.h"
#include "gpu/webgpu.h"
#include "media/image_decode.h"
#include "media/video_source.h"
#include "render/gpu_image.h"
#include "render/video_textures.h"
#include "render/window_target.h"
#include "text/atlas.h"

#include <webgpu/webgpu_cpp.h>

#include <functional>
#include <numeric>
#include <unordered_set>
#include <variant>

namespace elg::detail {

namespace {

template <class... Fs>
struct Overloaded : Fs... {
    using Fs::operator()...;
};

} // namespace

// Declaration order is destruction order in reverse: windows, then pipelines and the atlas, then the device.
struct RenderSession::Impl {
    Impl(const gpu::Instance& instance, const std::shared_ptr<gpu::PipelineCache>& cache, RenderKept& kept_,
         std::atomic<int>& frames_drawn_)
        : kept(kept_), frames_drawn(frames_drawn_), device(instance, cache),
          image_layout(gpu::create_image_layout(device.handle())), atlas(device, image_layout, kAtlasSize),
          quads(device, image_layout), blur(device, image_layout), paths(device),
          textures(device, image_layout), // outlives the windows drawing with it
          videos(device, image_layout), resources{quads, textures, videos, blur, paths, image_layout, atlas.group()} {
        set_max_texture_side(device.max_texture_side()); // images decode to fit this device's textures
        for (const GlyphUpload& glyphs : kept.atlas) {
            atlas.upload(glyphs.x, glyphs.y, glyphs.width, glyphs.height, glyphs.rgba);
        }
        // Video decoders share frames with this device: they must run on the same GPU.
        if (const auto luid = device.luid()) {
            set_render_adapter({*luid, device.has_feature(wgpu::FeatureName::SharedTextureMemoryDXGISharedHandle)});
        }
        for (const auto& entry : kept.windows) {
            add_window(entry.second);
        }
    }

    void add_window(const AddWindowCommand& add) {
        windows.insert_or_assign(add.window_id, std::make_unique<WindowTarget>(device, add.surface, add.transparent,
                                                                               add.native_window));
    }

    // Renders the frame in its window. Returns false when the window is gone. `report` is false for a frame that is
    // drawn again for the sources it shows: the UI thread built that one before, and has its result.
    bool render(const WindowFrame& frame, std::vector<FrameResult>& results, bool report = true) {
        const auto it = windows.find(frame.window_id);
        if (it == windows.end()) {
            return false;
        }
        std::optional<FrameOutcome> outcome = it->second->render(frame, resources);
        frames_drawn.fetch_add(1);
        if (outcome != FrameOutcome::no_damage && !kept.sources.visible(frame.window_id)) {
            outcome = FrameOutcome::hidden; // drawn or not, nobody sees it
        }
        if (report && outcome && frame.sequence != 0) {
            results.push_back({frame.window_id, frame.sequence, *outcome});
        }
        return true;
    }

    // Runs the commands of a batch.
    void apply_commands(RenderBatch& batch) {
        removed.clear();
        for (RenderCommand& command : batch.commands) {
            std::visit(Overloaded{
                           [&](const AddWindowCommand& add) {
                               kept.windows.insert_or_assign(add.window_id, add);
                               add_window(add);
                           },
                           [&](const RemoveWindowCommand& remove) {
                               removed.insert(remove.window_id);
                               windows.erase(remove.window_id);
                               embedded.erase(remove.window_id);
                               kept.windows.erase(remove.window_id);
                               kept.last_frames.erase(remove.window_id);
                               kept.sources.remove(remove.window_id);
                           },
                           [&](AtlasUploadCommand& upload) {
                               ELG_ZONE("Atlas upload");
                               if (upload.layout != kept.atlas_layout) {
                                   kept.atlas.clear(); // the glyphs of the layout before
                                   kept.atlas_layout = upload.layout;
                               }
                               // The windows' next frames draw the glyphs that show what is new in the atlas.
                               for (auto& window : windows) {
                                   window.second->atlas_uploaded(upload.uploads);
                               }
                               for (GlyphUpload& glyphs : upload.uploads) {
                                   atlas.upload(glyphs.x, glyphs.y, glyphs.width, glyphs.height, glyphs.rgba);
                                   kept.atlas.push_back(std::move(glyphs));
                               }
                           },
                           [&](const WindowVisibilityCommand& visibility) {
                               kept.sources.set_visible(visibility.window_id, visibility.visible);
                           },
                       },
                       command);
        }
    }

    RenderKept& kept;
    std::atomic<int>& frames_drawn;
    gpu::Device device;
    wgpu::BindGroupLayout image_layout;
    gpu::AtlasTexture atlas;
    gpu::QuadRenderer quads;
    gpu::BlurRenderer blur;
    gpu::PathRenderer paths;
    gpu::TextureCache textures;
    VideoTextures videos;
    RenderResources resources;
    std::unordered_map<std::uint32_t, std::unique_ptr<WindowTarget>> windows;
    // The windows that the commands of the batch last run removed: a frame of the batch for one is dropped.
    std::unordered_set<std::uint32_t> removed;
    // The presenters of the windows of embedded UIs, which the windows own.
    std::unordered_map<std::uint32_t, gpu::SharedImagePresenter*> embedded;
};

RenderSession::RenderSession(const gpu::Instance& instance, const std::shared_ptr<gpu::PipelineCache>& cache,
                             RenderKept& kept, std::atomic<int>& frames_drawn)
    : impl_(std::make_unique<Impl>(instance, cache, kept, frames_drawn)) {}

RenderSession::~RenderSession() = default;

void RenderSession::redraw_all(std::vector<FrameResult>& results) {
    // A new device: every window again, from its last frame. GPU images the app published on the device before are
    // another device's: they draw nothing until published again.
    for (const auto& entry : impl_->kept.last_frames) {
        impl_->render(entry.second, results);
    }
}

void RenderSession::run(RenderBatch& batch, std::vector<FrameResult>& results) {
    ELG_ZONE("Render batch");
    Impl& s = *impl_;
    RenderKept& kept = s.kept;
    kept.unfinished = batch.sequence;
    s.apply_commands(batch);
    // New frames of the sources shown, taken once for all windows; then the new frames from the UI thread, and every
    // other window showing a source that has a new frame.
    kept.sources.update(batch.frames);
    for (WindowFrame& frame : batch.frames) {
        // Frames for windows removed in the meantime are dropped.
        if (!s.windows.contains(frame.window_id)) {
            continue;
        }
        const std::uint32_t id = frame.window_id;
        WindowFrame& last = kept.last_frames.insert_or_assign(id, std::move(frame)).first->second;
        s.render(last, results);
        last.show_again = false; // the frames kept for replays don't show the window again
        kept.sources.drew(last);
    }
    for (const std::uint32_t id : kept.sources.stale()) {
        if (s.render(*kept.sources.frame(id), results, false)) {
            kept.sources.redrew(id);
        }
    }
    ELG_PLOT("Decoded image bytes", s.textures.bytes());
    ELG_PLOT("Video texture bytes", s.videos.bytes());
    ELG_PLOT("Intermediate image bytes",
             std::transform_reduce(s.windows.begin(), s.windows.end(), std::size_t{0}, std::plus<>(),
                                   [](const auto& entry) { return entry.second->intermediate_bytes(); }));
    ELG_FRAME_NAMED("Render");
}

void RenderSession::prepare_embedded() {
    for (const wgpu::TextureFormat format :
         {wgpu::TextureFormat::RGBA8UnormSrgb, wgpu::TextureFormat::BGRA8UnormSrgb}) {
        impl_->quads.prepare(format);
    }
}

gpu::SharedImagePresenter& RenderSession::add_embedded(std::uint32_t id) {
    Impl& s = *impl_;
    auto presenter = std::make_unique<gpu::SharedImagePresenter>();
    gpu::SharedImagePresenter& result = *presenter;
    s.windows.insert_or_assign(id, std::make_unique<WindowTarget>(s.device, std::move(presenter)));
    s.embedded.insert_or_assign(id, &result);
    return result;
}

void RenderSession::stage(RenderBatch& batch) {
    Impl& s = *impl_;
    s.apply_commands(batch);
    for (WindowFrame& frame : batch.frames) {
        // A frame for a UI that was removed in the meantime is dropped. The others are kept, also those of UIs that
        // have no target yet: a host renders its UIs one after the other.
        if (s.removed.contains(frame.window_id)) {
            continue;
        }
        const std::uint32_t id = frame.window_id;
        frame.show_again = true; // a frame with no damage still fills the image that the host shares
        s.kept.last_frames.insert_or_assign(id, std::move(frame));
    }
}

std::optional<FrameOutcome> RenderSession::draw_embedded(std::uint32_t id, const wgpu::Texture& backdrop) {
    Impl& s = *impl_;
    const auto frame = s.kept.last_frames.find(id);
    const auto window = s.windows.find(id);
    if (frame == s.kept.last_frames.end() || window == s.windows.end() || !s.embedded.contains(id)) {
        return std::nullopt;
    }
    s.frames_drawn.fetch_add(1);
    window->second->set_backdrop_source(true, backdrop);
    // The host may free its image after the render: it isn't kept alive until the UI is drawn again.
    const ScopeExit forget([&] { window->second->set_backdrop_source(true, wgpu::Texture()); });
    return window->second->render(frame->second, s.resources);
}

const WindowFrame* RenderSession::last_frame(std::uint32_t id) const {
    const auto frame = impl_->kept.last_frames.find(id);
    return frame == impl_->kept.last_frames.end() ? nullptr : &frame->second;
}

const gpu::Device& RenderSession::device() const {
    return impl_->device;
}

} // namespace elg::detail
