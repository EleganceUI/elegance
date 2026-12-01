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
    uint32_t pixel_height;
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
    ~EmbedHost() {
        while (!uis.empty()) {
            delete uis.back(); // removes itself
        }
    }
    EmbedHost(const EmbedHost&) = delete;
    EmbedHost& operator=(const EmbedHost&) = delete;
    EmbedHost(EmbedHost&&) = delete;
    EmbedHost& operator=(EmbedHost&&) = delete;

    SharedFn wake;
    SharedFn clipboard_get;
    SharedFn clipboard_set;
    std::unique_ptr<EmbeddedHost> host;
    std::vector<EmbedUi*> uis;
};

EmbedUi::~EmbedUi() {
    std::erase(host->uis, this);
    try {
        host->host->destroy_ui(*ui);
    } catch (...) { // off the UI thread: Consumed hands the free to the UI thread, so this is a UI that is gone already
    }
}

namespace {

// Hosts and UIs that another thread than the UI thread freed: they are freed at the end of the next update on the UI
// thread, not inside it, because update() itself runs what other threads hand to the UI thread.
std::mutex g_freed_mutex;
std::vector<EmbedHost*> g_freed_hosts;
std::vector<EmbedUi*> g_freed_uis;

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
    EmbeddedUi& made = host->host->create_ui(std::move(ui));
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
/// another thread than the UI thread, the UI is freed at the end of the next elg_embed_update().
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

// --- ABI layout ---

/// Describes the layout of this file's structs, for a binding's layout test: one line per struct,
/// "name size align", then " field:offset" for each of its fields, in order.
///
/// @param out Receives each line.
/// @param ctx Passed to `out`.
ELG_EXPORT void elg_layouts_embed(ElgStrSink out, void* ctx) {
    ELG_TRY
    ELG_LAYOUT(ElgEmbedHostDesc);
    ELG_LAYOUT(ElgEmbedUiDesc);
    ELG_LAYOUT(ElgEmbedUpdate);
    ELG_LAYOUT(ElgEmbedUiChange);
    ELG_LAYOUT(ElgEmbedInputResult);
    ELG_CATCH_VOID
}
