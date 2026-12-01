// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Embedded UIs: UIs that a host program lays out and paints without a window system.

#include "shim.h"

#include <elg/embedded_host.h>

#include <algorithm>
#include <chrono>
#include <memory>
#include <mutex>
#include <vector>

using namespace elg;
using namespace elg_shim;

namespace {

using detail::EmbeddedHost;
using detail::EmbeddedUi;
using detail::EmbeddedUiChange;

} // namespace

struct EmbedHost;
struct EmbedUi;
struct EmbedImage;
struct EmbedTimeline;

/// What a host gives Elegance when it is made.
struct ElgEmbedHostDesc {
    /// Called on any thread when the host should call elg_embed_update(): after a task was posted, a timer or delay
    /// came due, an effect was scheduled, glyphs finished, or a UI changed. It runs inside Elegance calls too. It
    /// must only signal (wake the host's own loop) and not call Elegance. Args: null, ret: null. Required.
    ElgClosure wake;
    /// Called on the UI thread when a view reads the clipboard; args: null, ret: `ElgCppString*` (set it with
    /// elg_string_assign()). A null `call`: there is no clipboard, and reading it gives the empty text.
    ElgClosure clipboard_get;
    /// Called on the UI thread when a view writes the clipboard; args: `ElgStr*` (valid during the call), ret: null.
    /// A null `call`: writing does nothing.
    ElgClosure clipboard_set;
    /// The GPU the host's images are on, by its PCI ids; 0 and 0: any. elg_embed_render_begin() makes its device on the
    /// adapter with these ids, or fails when there is none. After a lost device it makes the new one on the same
    /// adapter as the first.
    uint32_t adapter_vendor_id;
    uint32_t adapter_device_id; ///< Its device id, with the vendor id above.
};

/// What the device that elg_embed_render_begin() made can share with the host, and the adapter it is on.
struct ElgEmbedCaps {
    /// Bit (kind - 1) is set for each kind of image the device imports: bit 0, kind 1, is a memory object of the Mikros
    /// kernel (ElgEmbedImageDesc::memory_handle).
    uint32_t image_kinds;
    /// Bit (kind - 1) is set for each kind of timeline: bit 0, kind 1, is a timeline of the Mikros kernel.
    uint32_t sync_kinds;
    uint32_t max_texture_side;   ///< The longest side of an image, in pixels.
    uint32_t adapter_vendor_id;  ///< The adapter the device is on.
    uint32_t adapter_device_id;  ///< Its device id.
};

/// An image to share, for elg_embed_image_share().
struct ElgEmbedImageDesc {
    uint32_t kind;                    ///< 1: a memory object of the Mikros kernel.
    uint32_t format;                  ///< 1: RGBA8, 2: BGRA8; the UNORM format, drawn through its sRGB view.
    uint32_t width;                   ///< In pixels; the size of the UI's frame, from ElgEmbedUiChange.
    uint32_t height;                  ///< In pixels.
    uint32_t memory_handle;           ///< The kernel handle of the memory object; Elegance duplicates it.
    /// The VkImageCreateInfo of the image the memory is bound to, as for a GPU image's frame (ElgGpuImageFrame): with
    /// COLOR_ATTACHMENT usage, the memory-object handle type, the mutable-format bit and a format list that names the
    /// UNORM and sRGB formats. Borrowed for the call.
    const void* vk_image_create_info;
    uint32_t vk_memory_type_index;    ///< The allocation's memory type index.
    uint32_t vk_dedicated_allocation; ///< 0 or 1.
    uint64_t vk_allocation_size;      ///< The allocation's size in bytes; not 0.
};

/// A point on a timeline that Elegance waits for before it writes an image.
struct ElgEmbedPoint {
    EmbedTimeline* timeline;  ///< A timeline from elg_embed_timeline_share(), or null: the point has been reached.
    uint64_t value;           ///< The value that the host signals on it.
    int32_t vk_old_layout;    ///< The old layout of the host's release of the image to Elegance.
    int32_t vk_new_layout;    ///< The new layout.
};

/// What elg_embed_render() draws, and where.
struct ElgEmbedRender {
    EmbedImage* target;       ///< The image to draw the UI's latest frame into; of the size of that frame.
    ElgEmbedPoint acquire;    ///< Elegance's GPU work waits for it before it writes the image.
    /// An image of what lies behind the UI, of the target's size and scale, or null: the UI's backdrop blurs show it,
    /// blurred, under the content drawn before them, and Elegance does not draw it into the target. Without one they
    /// see the UI's background color under the content.
    EmbedImage* backdrop;
    ElgEmbedPoint backdrop_acquire; ///< Elegance's GPU work waits for it before it reads the backdrop.
};

/// What the host waits for before it reads the image after elg_embed_render().
struct ElgEmbedRelease {
    uint32_t kind;            ///< 0: nothing to wait for; 1: a timeline of the Mikros kernel.
    uint32_t handle;          ///< Kind 1: the timeline's kernel handle, borrowed: valid until the image's next render or its free; duplicate it to keep it.
    uint64_t value;           ///< The timeline value that Elegance's GPU work signals when the image holds the whole frame.
    int32_t vk_old_layout;    ///< The old layout of the image's release back to the host.
    int32_t vk_new_layout;    ///< The new layout.
};

/// The answer of elg_embed_render().
struct ElgEmbedRendered {
    ElgEmbedRelease target;   ///< Valid when the status is 0.
    ElgEmbedRelease backdrop; ///< Valid when the status is 0 and a backdrop was given.
};

/// How an embedded UI is made.
struct ElgEmbedUiDesc {
    float scale;       ///< Pixels per point; above 0.
    uint32_t has_size; ///< 0: the UI is as big as its root view asks, and elg_embed_frame() reports the size.
    ElgSize size;      ///< The UI's size in points, if `has_size`.
    uint32_t dark;     ///< 1: the dark color scheme; 0: the light one.
};

/// What elg_embed_update() found.
struct ElgEmbedUpdate {
    uint64_t next_due_in_ns; ///< If `has_next_due`: when to call elg_embed_update() again if nothing wakes the host first.
    uint32_t has_next_due;   ///< 1 when `next_due_in_ns` is set.
    uint32_t frame_needed;   ///< 1 when a UI needs elg_embed_frame().
};

/// A UI that elg_embed_frame() laid out and painted.
struct ElgEmbedUiChange {
    EmbedUi* ui;               ///< The UI (borrowed).
    ElgSize size;              ///< Its size in points.
    uint32_t pixel_width;      ///< Its size in pixels at its scale.
    uint32_t pixel_height;     ///< Its height in pixels.
    uint32_t flags;            ///< Bit 0: its first frame. Bit 1: its size changed since the frame before.
};

/// What an embedded UI answers to an input event.
struct ElgEmbedInputResult {
    uint32_t handled;       ///< 1 when a handler took the event or Elegance acted on it (Tab moving focus, Copy).
    /// The pointer's style that the UI wants over the pointer after the event, as an elg::PointerStyle: 1 arrow, 2
    /// pointer (a hand), 3 text (the I-beam), 4 crosshair, 5 move, 6 wait, 7 progress, 8 resize horizontal, 9 resize
    /// vertical, 10 resize top-left to bottom-right, 11 resize top-right to bottom-left, 12 not allowed. The arrow
    /// when the pointer isn't inside the UI; never 0.
    uint32_t pointer_style;
};

// What the C API hands out for an embedded UI. It belongs to its host's list: freeing the host frees it.
struct EmbedUi {
    EmbedUi(EmbedHost& owner, EmbeddedUi& made) noexcept : host(&owner), ui(&made) {}
    ~EmbedUi();
    EmbedUi(const EmbedUi&) = delete;
    EmbedUi& operator=(const EmbedUi&) = delete;
    EmbedUi(EmbedUi&&) = delete;
    EmbedUi& operator=(EmbedUi&&) = delete;

    EmbedHost* host;
    EmbeddedUi* ui;
};

struct EmbedHost {
    EmbedHost() = default;
    ~EmbedHost();
    EmbedHost(const EmbedHost&) = delete;
    EmbedHost& operator=(const EmbedHost&) = delete;
    EmbedHost(EmbedHost&&) = delete;
    EmbedHost& operator=(EmbedHost&&) = delete;

    SharedFn wake;
    SharedFn clipboard_get;
    SharedFn clipboard_set;
    uint32_t adapter_vendor_id = 0;
    uint32_t adapter_device_id = 0;
    std::unique_ptr<EmbeddedHost> host;
    std::vector<EmbedUi*> uis;
    std::vector<EmbedImage*> images;
    std::vector<EmbedTimeline*> timelines;
};

// What the host shared, which its device frees.
struct EmbedImage {
    EmbedHost* host;
    detail::EmbeddedImage* image;
};

struct EmbedTimeline {
    EmbedHost* host;
    detail::EmbeddedTimeline* timeline;
};

// Hosts and UIs that another thread than the UI thread freed: they are freed at the end of the next update on the UI
// thread, not inside it, because update() itself runs what other threads hand to the UI thread and would otherwise free
// the host it is running in.
std::mutex g_freed_mutex;
std::vector<EmbedHost*> g_freed_hosts;
std::vector<EmbedUi*> g_freed_uis;

EmbedHost::~EmbedHost() {
    {
        // A UI queued for freeing is freed with its host, not again.
        const std::lock_guard lock(g_freed_mutex);
        std::erase_if(g_freed_uis, [this](const EmbedUi* queued) {
            return std::ranges::find(uis, queued) != uis.end();
        });
    }
    while (!uis.empty()) {
        delete uis.back(); // removes itself
    }
    for (EmbedImage* shared : images) {
        host->free_image(shared->image);
        delete shared;
    }
    for (EmbedTimeline* shared : timelines) {
        host->free_timeline(shared->timeline);
        delete shared;
    }
}

EmbedUi::~EmbedUi() {
    std::erase(host->uis, this);
    try {
        host->host->destroy_ui(*ui);
    } catch (...) {
        // Swallowed: a UI that is gone already (freed again), and a destructor can't say so.
    }
}

namespace {

// Frees what was queued. UI thread, with no call into a host going on.
void free_queued() noexcept {
    std::vector<EmbedHost*> hosts;
    std::vector<EmbedUi*> uis;
    {
        const std::lock_guard lock(g_freed_mutex);
        hosts.swap(g_freed_hosts);
        uis.swap(g_freed_uis);
    }
    for (EmbedUi* ui : uis) {
        // Not if its host went first: the host freed it.
        const bool host_gone = std::ranges::any_of(hosts, [&](const EmbedHost* host) {
            return std::ranges::find(host->uis, ui) != host->uis.end();
        });
        if (!host_gone) {
            delete ui;
        }
    }
    for (EmbedHost* host : hosts) {
        delete host;
    }
}

EmbedUi* find(EmbedHost& host, const EmbeddedUi* ui) {
    const auto found = std::ranges::find_if(host.uis, [&](const EmbedUi* entry) { return entry->ui == ui; });
    return found == host.uis.end() ? nullptr : *found;
}

KeyModifiers modifiers(uint32_t bits) {
    return static_cast<KeyModifiers>(bits);
}

ElgEmbedInputResult result(EmbedUi& ui, bool handled) {
    PointerStyle style = ui.host->host->pointer_style(*ui.ui);
    if (style == PointerStyle::automatic) {
        style = PointerStyle::arrow;
    }
    return {handled ? 1u : 0u, static_cast<uint32_t>(style)};
}

} // namespace

/// Makes the host of a process's embedded UIs, which is where UIs are made, updated and framed. The thread that
/// makes the first UI is the UI thread until the last one is freed. Only one host at a time can have UIs, and none
/// can while an app runs. Callable from any thread.
///
/// @param desc The host's functions (borrowed); their closures are consumed.
/// @return The host, owned by the caller (elg_embed_host_free()), or nullptr with a UsageError if `desc` is null or
///   `wake` has no call.
ELG_EXPORT EmbedHost* elg_embed_host_new(const ElgEmbedHostDesc* desc) {
    ElgClosure wake = desc ? desc->wake : ElgClosure{};
    ElgClosure get = desc ? desc->clipboard_get : ElgClosure{};
    ElgClosure set = desc ? desc->clipboard_set : ElgClosure{};
    const Consumed consumed(wake, get, set);
    ELG_TRY_ANY_THREAD
    if (desc == nullptr) {
        throw UsageError("elg_embed_host_new(): desc is null");
    }
    auto result = std::make_unique<EmbedHost>();
    result->wake = required(wake, "wake");
    result->clipboard_get = share(get);
    result->clipboard_set = share(set);
    result->adapter_vendor_id = desc->adapter_vendor_id;
    result->adapter_device_id = desc->adapter_device_id;
    EmbedHost& host = *result;
    detail::EmbeddedHostDesc embedded;
    embedded.wake = [&host] {
        host.wake->call(nullptr, nullptr); // a failure (a panic) is delivered to the UI thread by the library
    };
    if (result->clipboard_get) {
        embedded.clipboard_get = producer<std::string>(result->clipboard_get);
    }
    if (result->clipboard_set) {
        const SharedFn f = result->clipboard_set;
        embedded.clipboard_set = [f](const std::string& text) {
            ElgStr arg = c_str(text);
            f->call(&arg, nullptr);
        };
    }
    result->host = std::make_unique<EmbeddedHost>(std::move(embedded));
    return result.release();
    ELG_CATCH(nullptr)
}

/// Frees a host and every UI that is left. Call it on the UI thread, once the render side is done. Callable from any
/// thread: from another thread than the UI thread, the host is freed at the end of the next elg_embed_update().
///
/// @param take_host The host (consumed); may be null.
ELG_EXPORT void elg_embed_host_free(EmbedHost* take_host) {
    const Consumed consumed(take_host);
    ELG_TRY_ANY_THREAD
    if (take_host != nullptr && off_ui_thread()) {
        const std::lock_guard lock(g_freed_mutex);
        g_freed_hosts.push_back(std::exchange(take_host, nullptr));
    }
    ELG_CATCH_VOID
}

/// Makes an embedded UI, the first of them starting what the host's update and frame calls need. The calling thread
/// becomes the UI thread, and every later call except the render ones must come from it.
///
/// @param host The host (borrowed).
/// @param desc The UI's scale, size and color scheme (borrowed).
/// @param content Consumed closure, called once on the UI thread before this returns; args: null, ret: `View*` (set
///   it with elg_view_move_into()). Required: none is a usage error.
/// @return The UI, owned by the host and freed by elg_embed_ui_free() or with the host, or nullptr with a
///   UsageError (an app runs, another thread is the UI thread, a bad scale, no content).
ELG_EXPORT EmbedUi* elg_embed_ui_new(EmbedHost* host, const ElgEmbedUiDesc* desc, ElgClosure content) {
    const Consumed consumed(content);
    ELG_TRY
    detail::EmbeddedUiDesc ui;
    ui.content = view_builder(required(content, "content"));
    ui.scale = desc->scale;
    if (desc->has_size != 0) {
        ui.size = size(desc->size);
    }
    ui.dark = desc->dark != 0;
    EmbeddedUi& made = host->host->create_ui(ui);
    try {
        auto wrapper = std::make_unique<EmbedUi>(*host, made);
        host->uis.push_back(wrapper.get());
        return wrapper.release();
    } catch (...) {
        host->host->destroy_ui(made);
        throw;
    }
    ELG_CATCH(nullptr)
}

/// Frees an embedded UI. The last one's freeing ends what the first one started. Callable from any thread: from
/// another thread than the UI thread, the UI is freed at the end of the next elg_embed_update(). Don't free a UI, or
/// its host, while elg_embed_render() draws it on the render thread: the host orders the two.
///
/// @param take_ui The UI (consumed); may be null.
ELG_EXPORT void elg_embed_ui_free(EmbedUi* take_ui) {
    const Consumed consumed(take_ui);
    ELG_TRY_ANY_THREAD
    if (take_ui != nullptr && off_ui_thread()) {
        const std::lock_guard lock(g_freed_mutex);
        g_freed_uis.push_back(std::exchange(take_ui, nullptr));
    }
    ELG_CATCH_VOID
}

/// Changes a UI's scale.
///
/// @param ui The UI (borrowed).
/// @param scale Pixels per point; above 0, else a usage error.
ELG_EXPORT void elg_embed_ui_set_scale(EmbedUi* ui, float scale) {
    ELG_TRY
    ui->host->host->set_scale(*ui->ui, scale);
    ELG_CATCH_VOID
}

/// Changes a UI's size.
///
/// @param ui The UI (borrowed).
/// @param has_size 0: the UI is as big as its root view asks.
/// @param size The size in points, if `has_size`.
ELG_EXPORT void elg_embed_ui_set_size(EmbedUi* ui, uint32_t has_size, ElgSize size) {
    ELG_TRY
    ui->host->host->set_size(*ui->ui, has_size != 0 ? std::optional<Size>(elg_shim::size(size)) : std::nullopt);
    ELG_CATCH_VOID
}

/// Changes a UI's color scheme.
///
/// @param ui The UI (borrowed).
/// @param dark 1: the dark color scheme; 0: the light one.
ELG_EXPORT void elg_embed_ui_set_dark(EmbedUi* ui, uint32_t dark) {
    ELG_TRY
    ui->host->host->set_dark(*ui->ui, dark != 0);
    ELG_CATCH_VOID
}

/// Runs the work that the host was woken for: posted tasks, timers that are due, effects, and what the UIs' views
/// started. It never waits for the GPU or the render side.
///
/// @param host The host (borrowed).
/// @param out Receives whether a frame is needed and when to come back; may be null.
ELG_EXPORT void elg_embed_update(EmbedHost* host, ElgEmbedUpdate* out) {
    ELG_TRY
    const detail::EmbeddedUpdate update = host->host->update();
    if (out != nullptr) {
        *out = {};
        out->frame_needed = update.frame_needed ? 1 : 0;
        if (update.next_due) {
            const double now = std::chrono::duration<double>(std::chrono::steady_clock::now().time_since_epoch()).count();
            out->has_next_due = 1;
            out->next_due_in_ns = static_cast<uint64_t>(std::max(0.0, (*update.next_due - now) * 1e9));
        }
    }
    free_queued();
    ELG_CATCH_VOID
}

/// Lays out and paints each UI that needs it, and reports it with its size, which for a UI without one is the size
/// its root view asks for.
///
/// @param host The host (borrowed).
/// @param changed Consumed closure, called once for each UI before this returns; args: `ElgEmbedUiChange*` (valid
///   during the call), ret: null. Required: none is a usage error.
ELG_EXPORT void elg_embed_frame(EmbedHost* host, ElgClosure changed) {
    const Consumed consumed(changed);
    ELG_TRY
    const SharedFn f = required(changed, "changed");
    for (const EmbeddedUiChange& change : host->host->frame()) {
        EmbedUi* wrapper = find(*host, change.ui);
        if (wrapper == nullptr) {
            continue;
        }
        ElgEmbedUiChange arg{wrapper, {change.size.width, change.size.height}, change.pixel_width, change.pixel_height,
                             change.flags};
        f->call(&arg, nullptr);
    }
    ELG_CATCH_VOID
}

/// Gives a UI a pointer event, in the UI's points: a press or release (kinds 0 and 1), a move (2 or 4), or the pointer
/// leaving (3, cancel). A press on a `.window_drag_area()` is not handled, so the host can move its window.
///
/// @param ui The UI (borrowed).
/// @param event The event (borrowed).
/// @param out Receives the answer; may be null.
ELG_EXPORT void elg_embed_pointer(EmbedUi* ui, const ElgPointerEvent* event, ElgEmbedInputResult* out) {
    ELG_TRY
    detail::EmbeddedHost& host = *ui->host->host;
    bool handled = false;
    switch (event->kind) {
    case 0:
    case 1:
        handled = host.pointer_button(*ui->ui, event->kind == 0 ? PointerEvent::Kind::down : PointerEvent::Kind::up,
                                      point(event->location), static_cast<MouseButton>(event->button),
                                      event->click_count, modifiers(event->modifiers));
        break;
    case 3: handled = host.pointer_left(*ui->ui); break;
    default: handled = host.pointer_moved(*ui->ui, point(event->location)); break;
    }
    if (out != nullptr) {
        *out = result(*ui, handled);
    }
    ELG_CATCH_VOID
}

/// Gives a UI a scroll event, in the UI's points.
///
/// @param ui The UI (borrowed).
/// @param event The event (borrowed); `location` is where the pointer is.
/// @param out Receives the answer; may be null.
ELG_EXPORT void elg_embed_scroll(EmbedUi* ui, const ElgScrollEvent* event, ElgEmbedInputResult* out) {
    ELG_TRY
    ScrollEvent scroll;
    scroll.location = point(event->location);
    scroll.window_location = point(event->location);
    scroll.dx = event->dx;
    scroll.dy = event->dy;
    scroll.precise = event->precise;
    scroll.modifiers = modifiers(event->modifiers);
    scroll.phase = static_cast<GesturePhase>(event->phase);
    scroll.momentum = event->momentum;
    scroll.time = event->time;
    const bool handled = ui->host->host->scroll(*ui->ui, scroll);
    if (out != nullptr) {
        *out = result(*ui, handled);
    }
    ELG_CATCH_VOID
}

/// Tells a UI that its keyboard focus moved away from it or came back. Moving away takes focus from the view that has
/// it; coming back gives it to no view.
///
/// @param ui The UI (borrowed).
/// @param focused 1: the UI has the host's keyboard focus; 0: it lost it.
/// @param out Receives the answer (handled: 1 when a view lost focus); may be null.
ELG_EXPORT void elg_embed_focus(EmbedUi* ui, uint32_t focused, ElgEmbedInputResult* out) {
    ELG_TRY
    const bool handled = ui->host->host->focus(*ui->ui, focused != 0);
    if (out != nullptr) {
        *out = result(*ui, handled);
    }
    ELG_CATCH_VOID
}

/// Gives a UI a key event.
///
/// @param ui The UI (borrowed).
/// @param event The event (borrowed).
/// @param out Receives the answer; may be null.
ELG_EXPORT void elg_embed_key(EmbedUi* ui, const ElgKeyEvent* event, ElgEmbedInputResult* out) {
    ELG_TRY
    KeyEvent key;
    key.kind = event->kind == 0 ? KeyEvent::Kind::down : KeyEvent::Kind::up;
    key.key = static_cast<Key>(event->key);
    key.modifiers = modifiers(event->modifiers);
    key.repeat = event->repeat;
    const bool handled = ui->host->host->key(*ui->ui, key);
    if (out != nullptr) {
        *out = result(*ui, handled);
    }
    ELG_CATCH_VOID
}

/// Gives a UI text from the keyboard or an input method.
///
/// @param ui The UI (borrowed).
/// @param event The event (borrowed); its text is copied.
/// @param out Receives the answer; may be null.
ELG_EXPORT void elg_embed_text(EmbedUi* ui, const ElgTextInputEvent* event, ElgEmbedInputResult* out) {
    ELG_TRY
    TextInputEvent text;
    text.kind = event->kind == 0 ? TextInputEvent::Kind::commit : TextInputEvent::Kind::composition;
    text.text = str(event->text);
    text.cursor = event->cursor;
    const bool handled = ui->host->host->text_input(*ui->ui, text);
    if (out != nullptr) {
        *out = result(*ui, handled);
    }
    ELG_CATCH_VOID
}

/// The render side starts here: makes the GPU device, on the adapter the host named, on a thread of Elegance's that ends
/// before this returns, and blocks until it exists. Call it on the host's render thread, which can't be the UI thread,
/// and make every other render call from it. Callable from any thread that isn't the UI thread. Again after
/// elg_embed_render() says the device was lost: that ends the device, and the images and timelines shared with it.
///
/// @param host The host (borrowed).
/// @param out Receives what the device shares; may be null.
/// @return 1 on success; 0 with a UsageError (the UI thread, or another render thread) or a GpuError (no device, or not
///   the adapter named).
ELG_EXPORT uint32_t elg_embed_render_begin(EmbedHost* host, ElgEmbedCaps* out) {
    ELG_TRY_ANY_THREAD
    const detail::EmbeddedRenderCaps caps = host->host->render_begin(host->adapter_vendor_id, host->adapter_device_id);
    // What was shared with the device before it is stale: the host frees those handles.
    if (out != nullptr) {
        *out = {caps.image_kinds, caps.sync_kinds, caps.max_texture_side, caps.adapter_vendor_id,
                caps.adapter_device_id};
    }
    return 1;
    ELG_CATCH(0)
}

/// Ends the device, and what it started. The images and timelines shared with it are stale: free them. Callable from
/// any thread that isn't the UI thread; the render thread that began.
///
/// @param host The host (borrowed).
ELG_EXPORT void elg_embed_render_end(EmbedHost* host) {
    ELG_TRY_ANY_THREAD
    host->host->render_end();
    ELG_CATCH_VOID
}

/// Shares an image of the host's with the device, which Elegance then draws a UI's frames into. Blocks until the device
/// accepted it. Callable from any thread that isn't the UI thread; the render thread.
///
/// @param host The host (borrowed).
/// @param desc The image (borrowed).
/// @return The image, owned by the host and freed by elg_embed_image_free() or with the host, or nullptr with a
///   UsageError (a kind that isn't offered, a bad description) or a GpuError (the device refused it).
ELG_EXPORT EmbedImage* elg_embed_image_share(EmbedHost* host, const ElgEmbedImageDesc* desc) {
    ELG_TRY_ANY_THREAD
    detail::EmbeddedImageDesc image;
    image.kind = desc->kind;
    image.format = desc->format;
    image.width = desc->width;
    image.height = desc->height;
    image.memory_handle = desc->memory_handle;
    image.vk_image_create_info = desc->vk_image_create_info;
    image.vk_memory_type_index = desc->vk_memory_type_index;
    image.vk_dedicated_allocation = desc->vk_dedicated_allocation;
    image.vk_allocation_size = desc->vk_allocation_size;
    auto shared = std::make_unique<EmbedImage>(EmbedImage{host, host->host->share_image(image)});
    try {
        host->images.push_back(shared.get());
    } catch (...) {
        host->host->free_image(shared->image);
        throw;
    }
    return shared.release();
    ELG_CATCH(nullptr)
}

/// Frees an image shared with the device. Callable from any thread that isn't the UI thread; the render thread.
///
/// @param take_image The image (consumed); may be null.
ELG_EXPORT void elg_embed_image_free(EmbedImage* take_image) {
    ELG_TRY_ANY_THREAD
    std::unique_ptr<EmbedImage> image(std::exchange(take_image, nullptr));
    if (image) {
        std::erase(image->host->images, image.get());
        image->host->host->free_image(image->image);
    }
    ELG_CATCH_VOID
}

/// Shares a timeline of the host's, for the acquire points of its images. Callable from any thread that isn't the UI
/// thread; the render thread.
///
/// @param host The host (borrowed).
/// @param kind The kind of timeline: 1, a timeline of the Mikros kernel.
/// @param handle The kernel handle of the timeline; Elegance duplicates it.
/// @return The timeline, owned by the host and freed by elg_embed_timeline_free() or with the host, or nullptr with a
///   UsageError or a GpuError.
ELG_EXPORT EmbedTimeline* elg_embed_timeline_share(EmbedHost* host, uint32_t kind, uint32_t handle) {
    ELG_TRY_ANY_THREAD
    auto shared = std::make_unique<EmbedTimeline>(EmbedTimeline{host, host->host->share_timeline(kind, handle)});
    try {
        host->timelines.push_back(shared.get());
    } catch (...) {
        host->host->free_timeline(shared->timeline);
        throw;
    }
    return shared.release();
    ELG_CATCH(nullptr)
}

/// Frees a timeline shared with the device. Callable from any thread that isn't the UI thread; the render thread.
///
/// @param take_timeline The timeline (consumed); may be null.
ELG_EXPORT void elg_embed_timeline_free(EmbedTimeline* take_timeline) {
    ELG_TRY_ANY_THREAD
    std::unique_ptr<EmbedTimeline> timeline(std::exchange(take_timeline, nullptr));
    if (timeline) {
        std::erase(timeline->host->timelines, timeline.get());
        timeline->host->host->free_timeline(timeline->timeline);
    }
    ELG_CATCH_VOID
}

/// Draws the latest frame of a UI into an image, once the acquire point is reached. It returns when the GPU work is
/// submitted, and waits for neither the GPU nor the UI thread. Callable from any thread that isn't the UI thread; the
/// render thread.
///
/// @param host The host (borrowed).
/// @param ui The UI to draw (borrowed).
/// @param render The image and its acquire point (borrowed).
/// @param out Receives the release point, when the status is 0; may be null.
/// @return The status: 0 drawn; 1 the device is lost (call elg_embed_render_begin() again, share the images again, and
///   render again); 2 the image is not the size of the UI's last frame; 3 an image or timeline of a device before the
///   current one; 4 the UI has no frame yet. After a status that is not 0, nothing was drawn and the host's image is as
///   it was. A usage error or GPU error records an error and returns 5.
ELG_EXPORT uint32_t elg_embed_render(EmbedHost* host, EmbedUi* ui, const ElgEmbedRender* render, ElgEmbedRendered* out) {
    ELG_TRY_ANY_THREAD
    if (ui == nullptr || render == nullptr) {
        throw UsageError("elg_embed_render(): a UI and what to draw are needed");
    }
    detail::EmbeddedRenderRequest request;
    request.ui = ui->ui;
    request.target = render->target != nullptr ? render->target->image : nullptr;
    if (render->acquire.timeline != nullptr) {
        request.acquire.timeline = render->acquire.timeline->timeline;
    }
    request.acquire.value = render->acquire.value;
    request.acquire.vk_old_layout = render->acquire.vk_old_layout;
    request.acquire.vk_new_layout = render->acquire.vk_new_layout;
    request.backdrop = render->backdrop != nullptr ? render->backdrop->image : nullptr;
    if (render->backdrop_acquire.timeline != nullptr) {
        request.backdrop_acquire.timeline = render->backdrop_acquire.timeline->timeline;
    }
    request.backdrop_acquire.value = render->backdrop_acquire.value;
    request.backdrop_acquire.vk_old_layout = render->backdrop_acquire.vk_old_layout;
    request.backdrop_acquire.vk_new_layout = render->backdrop_acquire.vk_new_layout;
    const detail::EmbeddedRenderResult result = host->host->render(request);
    if (out != nullptr) {
        *out = {};
        out->target = {result.target.kind, result.target.handle, result.target.value, result.target.vk_old_layout,
                       result.target.vk_new_layout};
        out->backdrop = {result.backdrop.kind, result.backdrop.handle, result.backdrop.value,
                         result.backdrop.vk_old_layout, result.backdrop.vk_new_layout};
    }
    return static_cast<uint32_t>(result.status);
    ELG_CATCH(5)
}

// --- ABI layout ---

/// Describes the layout of this file's structs, for a binding's layout test: one line per struct,
/// "name size align", then " field:offset" for each of its fields, in order.
///
/// @param out Receives each line.
/// @param ctx Passed to `out`.
ELG_EXPORT void elg_layouts_embed(ElgStrSink out, void* ctx) {
    ELG_TRY
    ELG_LAYOUT(ElgEmbedHostDesc);
    ELG_LAYOUT(ElgEmbedCaps);
    ELG_LAYOUT(ElgEmbedImageDesc);
    ELG_LAYOUT(ElgEmbedPoint);
    ELG_LAYOUT(ElgEmbedRender);
    ELG_LAYOUT(ElgEmbedRelease);
    ELG_LAYOUT(ElgEmbedRendered);
    ELG_LAYOUT(ElgEmbedUiDesc);
    ELG_LAYOUT(ElgEmbedUpdate);
    ELG_LAYOUT(ElgEmbedUiChange);
    ELG_LAYOUT(ElgEmbedInputResult);
    ELG_CATCH_VOID
}
