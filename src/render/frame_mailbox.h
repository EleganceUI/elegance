// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_RENDER_FRAME_MAILBOX_H
#define ELG_RENDER_FRAME_MAILBOX_H

#include "display/display_list.h"
#include "gpu/surface_source.h"
#include "render/frame_outcome.h"
#include "text/atlas.h"

#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <functional>
#include <mutex>
#include <span>
#include <variant>
#include <vector>

namespace elg::detail {

// A frame for one window: everything the render thread needs, owned by value.
struct WindowFrame {
    std::uint32_t window_id = 0;
    int pixel_width = 0;
    int pixel_height = 0;
    float scale = 1; // pixels per logical point
    // Presents the window's kept image again when this frame has no damage (ELGSPEC-0040.R25); one without
    // damage presents nothing otherwise.
    bool show_again = false;
    // Embedded UIs: the color (sRGB) that backdrop blurs see under what was drawn before them when the host shares no
    // backdrop (ThemeColor::background of the UI's color scheme).
    Color background = Color::clear;
    // The sequence number that FrameMailbox::post gave this frame; set by it.
    std::uint64_t sequence = 0;
    DisplayList list;
};

struct AddWindowCommand {
    std::uint32_t window_id = 0;
    gpu::SurfaceSource surface; // the window's; the render thread makes its surface from it
    bool transparent = false;
    void* native_window = nullptr; // HWND on Windows (windows present through the compositor with it)
};

struct RemoveWindowCommand {
    std::uint32_t window_id = 0;
};

// New glyphs for the atlas texture. Posted before any frame that draws them.
struct AtlasUploadCommand {
    std::vector<GlyphUpload> uploads;
    // The atlas's layout they're for (GlyphAtlas::layout()): those of a new one replace the
    // glyphs of the one before.
    std::uint64_t layout = 0;
};

// A window was hidden or minimized (`visible` false), or shown again. Windows start visible.
struct WindowVisibilityCommand {
    std::uint32_t window_id = 0;
    bool visible = true;
};

using RenderCommand = std::variant<AddWindowCommand, RemoveWindowCommand, AtlasUploadCommand, WindowVisibilityCommand>;

// Everything posted since the render thread last took work. Commands run before frames.
struct RenderBatch {
    std::vector<RenderCommand> commands;
    std::vector<WindowFrame> frames;
    std::uint64_t sequence = 0;
};

// The UI → render thread handoff (design.md §15). Frames are coalesced: posting a frame for a
// window replaces that window's pending frame, so a slow GPU never builds up a backlog.
// Every post returns a sequence number that the UI thread can wait on.
class FrameMailbox {
public:
    // --- UI thread ---
    std::uint64_t post(RenderCommand command);
    std::uint64_t post(WindowFrame frame);
    // Waits until the render thread finished everything up to `sequence`.
    // Returns false on timeout.
    bool wait_until_done(std::uint64_t sequence, std::chrono::milliseconds timeout);
    // Takes the results that mark_done() was given since the last call, appended to `out` in the order given, and
    // returns how far the render thread is done, as read together with them. `waiting`: the caller waits for results,
    // so a mark_done() that is given some calls the waker.
    std::uint64_t take_results(std::vector<FrameResult>& out, bool waiting);
    // Called, without any lock held, from the render thread when a mark_done() is given results while
    // take_results() was told that the caller waits. Set it before the render thread starts.
    void set_results_waker(std::function<void()> waker);
    void request_stop();

    // --- Any thread ---
    // Makes the render thread's take() (the current one, or else the next) return, with an empty
    // batch if nothing was posted: to look for new frames of the sources shown.
    void wake();

    // --- Render thread ---
    // Blocks until there is work, or a wake(). Returns false once a stop was requested.
    bool take(RenderBatch& batch);
    // Takes what was posted since the last take, without waiting. Returns false when nothing was posted (then `batch`
    // is empty) or when a stop was requested.
    bool try_take(RenderBatch& batch);
    // Like take(), but gives up after `timeout`: then `batch` is empty. Returns false once a stop
    // was requested.
    bool take_for(RenderBatch& batch, std::chrono::milliseconds timeout);
    // Marks everything up to `sequence` done, with the outcome of the frames rendered for it. The results are queued
    // in the same step, so they are there for whoever sees `sequence` done.
    void mark_done(std::uint64_t sequence, std::span<const FrameResult> results = {});
    // The render thread is exiting: drops pending work and releases all waiters.
    void close();

private:
    std::mutex mutex_;
    std::condition_variable work_ready_;
    std::condition_variable work_done_;
    std::vector<RenderCommand> commands_;
    std::vector<WindowFrame> frames_;
    std::uint64_t posted_ = 0;
    std::uint64_t done_ = 0;
    bool stop_ = false;
    bool closed_ = false;
    bool woken_ = false; // since the last take
    std::vector<FrameResult> results_;
    bool waiting_ = false; // as take_results() was last told
    std::function<void()> results_waker_;
};

} // namespace elg::detail

#endif // ELG_RENDER_FRAME_MAILBOX_H
