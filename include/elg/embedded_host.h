// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_EMBEDDED_HOST_H
#define ELG_EMBEDDED_HOST_H

// The bridge that the C API reaches embedded UIs through, as gpu_image.h is for GPU images; not part of the public C++
// API. Embedded UIs (ELGSPEC-0038): UIs that a host program lays out and paints through this class, from threads of its own,
// without App::run, platform windows or swapchains.

#include <elg/events.h>
#include <elg/export.h>
#include <elg/geometry.h>
#include <elg/view.h>

#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace elg::detail {

class EmbeddedUi;
class FrameMailbox;
struct RenderKept;

// What the host gives Elegance, once.
struct EmbeddedHostDesc {
    // Called, on any thread, when update() or frame() has something to do: after a task was posted, a timer or delay
    // came due, an effect was scheduled, glyphs finished, or a UI changed. It must only signal, not call Elegance.
    std::function<void()> wake;
    // The clipboard, through the host (ELGSPEC-0038.R12). With none, reading it gives the empty text and writing it does
    // nothing.
    std::function<std::string()> clipboard_get;
    std::function<void(const std::string&)> clipboard_set;
};

struct EmbeddedUiDesc {
    // Builds the root view, on the UI thread, in the UI's scope and environment.
    std::function<View()> content;
    float scale = 1; // pixels per point
    std::optional<Size> size; // in points; none: the size that the root view asks for (ELGSPEC-0038.R16)
    bool dark = false;
};

// What changed in an embedded UI's frame (EmbeddedHost::frame()).
struct EmbeddedUiChange {
    static constexpr std::uint32_t first = 1;        // its first frame
    static constexpr std::uint32_t size_changed = 2; // its size changed since the frame before
    EmbeddedUi* ui = nullptr;
    Size size;                  // in points
    std::uint32_t pixel_width = 0;
    std::uint32_t pixel_height = 0;
    std::uint32_t flags = 0;
};

// What the device can share with the host (ELGSPEC-0038.R10), and the adapter it is on.
struct EmbeddedRenderCaps {
    std::uint32_t image_kinds = 0; // bit (kind - 1) for each kind of image it imports
    std::uint32_t sync_kinds = 0;  // bit (kind - 1) for each kind of timeline
    std::uint32_t max_texture_side = 0;
    std::uint32_t adapter_vendor_id = 0;
    std::uint32_t adapter_device_id = 0;
};

class EmbeddedImage;    // an image the host shared; made and freed by the host object, for its current device
class EmbeddedTimeline; // a timeline the host shared

struct EmbeddedImageDesc {
    std::uint32_t kind = 0;
    std::uint32_t format = 0; // 1: RGBA8, 2: BGRA8
    std::uint32_t width = 0;
    std::uint32_t height = 0;
    std::uint32_t memory_handle = 0;
    const void* vk_image_create_info = nullptr; // read during the call
    std::uint32_t vk_memory_type_index = 0;
    std::uint32_t vk_dedicated_allocation = 0;
    std::uint64_t vk_allocation_size = 0;
};

struct EmbeddedPoint {
    const EmbeddedTimeline* timeline = nullptr; // none: already reached
    std::uint64_t value = 0;
    std::int32_t vk_old_layout = 0; // for the acquire point of an image: the layouts of its ownership transfer
    std::int32_t vk_new_layout = 0;
};

struct EmbeddedRenderRequest {
    EmbeddedUi* ui = nullptr;
    EmbeddedImage* target = nullptr;
    EmbeddedPoint acquire;
    // What the UI's backdrop blurs see under the content drawn before them (ELGSPEC-0038.R15): an image of the target's
    // size with its own acquire point, or none.
    EmbeddedImage* backdrop = nullptr;
    EmbeddedPoint backdrop_acquire;
};

enum class EmbeddedRenderStatus : std::uint8_t {
    ok,
    device_lost,   // the device is lost: render_begin() again, share the images again, render again
    size_mismatch, // the target is not the size of the UI's last frame
    stale_handle,  // an image or timeline of a device before the current one
    no_frame,      // the UI has no frame yet
};

struct EmbeddedRelease {
    std::uint32_t kind = 0; // 0: nothing to wait for
    std::uint32_t handle = 0;
    std::uint64_t value = 0;
    std::int32_t vk_old_layout = 0;
    std::int32_t vk_new_layout = 0;
};

struct EmbeddedRenderResult {
    EmbeddedRenderStatus status = EmbeddedRenderStatus::ok;
    EmbeddedRelease target;
    EmbeddedRelease backdrop; // when a backdrop was given
};

struct EmbeddedUpdate {
    std::optional<double> next_due; // steady clock seconds: when to call update() again if nothing wakes the host first
    bool frame_needed = false;      // an embedded UI needs a frame
};

// The embedded UIs of a process: they share the UI thread and the glyph atlas. A process has at most one host at a
// time. Making the first UI starts what App::run starts for the UI thread (posted tasks, app errors, releases) and a
// thread that wakes the host for timers; destroying the last UI stops them.
class ELG_API EmbeddedHost {
public:
    explicit EmbeddedHost(EmbeddedHostDesc desc);
    ~EmbeddedHost(); // destroys every UI left
    EmbeddedHost(const EmbeddedHost&) = delete;
    EmbeddedHost& operator=(const EmbeddedHost&) = delete;
    EmbeddedHost(EmbeddedHost&&) = delete;
    EmbeddedHost& operator=(EmbeddedHost&&) = delete;

    // UI thread: the thread that creates the first UI, until the last is destroyed (ELGSPEC-0038.R4). Throws UsageError
    // when an App runs, or when called from another thread than the UI thread while UIs exist.
    EmbeddedUi& create_ui(const EmbeddedUiDesc& desc);
    void destroy_ui(EmbeddedUi& ui);

    // UI thread. Runs the work that the host was woken for; never waits for the render thread or the GPU
    // (ELGSPEC-0038.R6).
    EmbeddedUpdate update();
    // UI thread. Lays out and paints every UI that needs it; returns those that changed (ELGSPEC-0038.R7).
    std::vector<EmbeddedUiChange> frame();

    // UI thread. Input, in the UI's points; each tells whether the event was handled (EventDispatcher::consumed()).
    bool pointer_moved(EmbeddedUi& ui, Point location);
    bool pointer_button(EmbeddedUi& ui, PointerEvent::Kind kind, Point location, MouseButton button, int click_count,
                        KeyModifiers modifiers);
    bool pointer_left(EmbeddedUi& ui);
    bool scroll(EmbeddedUi& ui, const ScrollEvent& event);
    bool key(EmbeddedUi& ui, const KeyEvent& event);
    bool text_input(EmbeddedUi& ui, const TextInputEvent& event);
    // The UI's keyboard focus: the host's focus moved to another UI or program (false), which takes focus from the
    // view that has it, or came back to this one (true), which gives it to no view.
    bool focus(EmbeddedUi& ui, bool focused);
    // The pointer's style over the UI after the last event (the arrow when it isn't inside).
    [[nodiscard]] PointerStyle pointer_style(EmbeddedUi& ui);

    // The render side, on one thread of the host's that is not the UI thread: the first call of render_begin() names
    // it, and the others must come from it. They never wait for the UI thread.
    // Makes the GPU device, on a thread of Elegance's that ends with the call, and blocks until it exists, on the adapter
    // with the PCI ids named (0: any); a new device after a lost one is on the same adapter as the first. Again after the device was lost, which ends the one before and every image and
    // timeline shared with it. Throws elg::GpuError when no device can be made, or the adapter isn't the one named.
    EmbeddedRenderCaps render_begin(std::uint32_t adapter_vendor_id, std::uint32_t adapter_device_id);
    // Ends the device, and the threads it started. Images and timelines of it are stale after.
    void render_end();
    // Imports an image or a timeline of the host's into the device; blocks until the device accepted it.
    [[nodiscard]] EmbeddedImage* share_image(const EmbeddedImageDesc& desc);
    [[nodiscard]] EmbeddedTimeline* share_timeline(std::uint32_t kind, std::uint32_t handle);
    static void free_image(EmbeddedImage* image) noexcept;
    static void free_timeline(EmbeddedTimeline* timeline) noexcept;
    // Draws the latest frame of a UI into an image, once the acquire point is reached, and returns when the GPU work is
    // submitted, with the point to wait for before reading the image. It does not wait for the GPU.
    EmbeddedRenderResult render(const EmbeddedRenderRequest& request);

    // The identity of a UI among the frames that the host posts to the render side.
    [[nodiscard]] static std::uint32_t id(const EmbeddedUi& ui) noexcept;
    // Where frame() posts the UIs' frames, and what a new GPU device starts from: for the render side.
    [[nodiscard]] FrameMailbox& frame_mailbox() noexcept;
    [[nodiscard]] RenderKept& render_kept() noexcept;

    void set_scale(EmbeddedUi& ui, float scale);
    void set_size(EmbeddedUi& ui, std::optional<Size> size);
    void set_dark(EmbeddedUi& ui, bool dark);

private:
    struct Impl;
    ELG_PRIVATE_MEMBERS_BEGIN
    std::unique_ptr<Impl> impl_;
    ELG_PRIVATE_MEMBERS_END
};

} // namespace elg::detail

#endif // ELG_EMBEDDED_HOST_H
