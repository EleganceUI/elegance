// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_APP_EMBEDDED_HOST_H
#define ELG_APP_EMBEDDED_HOST_H

// Embedded UIs (ELGSPEC-0038): root views that Elegance lays out and draws for a host program, which drives them from its own
// threads, without App::run, windows or a swapchain.

#include <elg/events.h>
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

// What the host gives Elegance, once.
struct EmbeddedHostDesc {
    // Called on any thread when the UI thread has work: a posted task, a timer that is due, an effect to run, or a frame
    // to draw (ELGSPEC-0038.R6). It must only signal; it must not call Elegance.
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

struct EmbeddedUpdate {
    std::optional<double> next_due; // steady clock seconds: when to call update() again if nothing wakes the host first
    bool frame_needed = false;      // an embedded UI needs a frame
};

// The embedded UIs of a process: they share the UI thread, the glyph atlas and, later, the GPU device. A process has
// at most one host at a time. From the creation of its first UI to the destruction of its last, the process is as while
// App::run runs (ELGSPEC-0038.R5), with update() in place of the event loop.
class EmbeddedHost {
public:
    explicit EmbeddedHost(EmbeddedHostDesc desc);
    ~EmbeddedHost(); // destroys every UI left
    EmbeddedHost(const EmbeddedHost&) = delete;
    EmbeddedHost& operator=(const EmbeddedHost&) = delete;
    EmbeddedHost(EmbeddedHost&&) = delete;
    EmbeddedHost& operator=(EmbeddedHost&&) = delete;

    // UI thread: the thread that creates the first UI, until the last is destroyed (ELGSPEC-0038.R4). Throws UsageError
    // when an App runs, or when called from another thread than the UI thread while UIs exist.
    EmbeddedUi& create_ui(EmbeddedUiDesc desc);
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
    // The pointer's style over the UI after the last event (the arrow when it isn't inside).
    [[nodiscard]] PointerStyle pointer_style(EmbeddedUi& ui);

    void set_scale(EmbeddedUi& ui, float scale);
    void set_size(EmbeddedUi& ui, std::optional<Size> size);
    void set_dark(EmbeddedUi& ui, bool dark);

private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
};

} // namespace elg::detail

#endif // ELG_APP_EMBEDDED_HOST_H
