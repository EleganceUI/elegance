// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_VIEW_EVENT_DISPATCHER_H
#define ELG_VIEW_EVENT_DISPATCHER_H

#include "view/element.h"
#include "view/focus.h"
#include "view/gestures.h"

#include <elg/events.h>
#include <elg/reactive.h>

#include <optional>
#include <vector>

namespace elg::detail {

// Routes one window's pointer input into its element tree (design.md §10):
// - down/up go to the handlers under the pointer, innermost first, until one consumes it;
//   consuming a down captures the pointer until the up;
// - gesture recognizers under a down watch the press; the innermost one that recognizes it takes
//   it over (the handler that had it gets cancel), unless that handler kept it (not cancellable)
//   and the recognizer is outside it;
// - hover enter/leave go to every handler under the pointer, after each one's hover delay
//   (tick() delivers them when due).
// - keys go to the focused element's handler, then bubble out through its ancestors until
//   consumed; an unconsumed Tab / Shift+Tab moves focus through the focusable elements in tree
//   order; pressing the pointer focuses the innermost focusable element under it (or clears focus).
// Handlers run inside a DeferEffects: what they write takes effect at the next flush after the
// method returns, so the tree doesn't change while events are being delivered.
// Each method returns true when the window needs a new frame.
class EventDispatcher {
public:
    EventDispatcher(Element& root, FocusManager& focus);
    ~EventDispatcher();
    EventDispatcher(const EventDispatcher&) = delete;
    EventDispatcher& operator=(const EventDispatcher&) = delete;
    EventDispatcher(EventDispatcher&&) = delete;
    EventDispatcher& operator=(EventDispatcher&&) = delete;

    bool pointer_moved(Point location);
    bool pointer_button(PointerEvent::Kind kind, Point location, MouseButton button, int click_count,
                        KeyModifiers modifiers);
    bool pointer_left();
    // Whether the pointer is over this window, and its shape there: the innermost style under it
    // (or along the view a press is captured by), else the arrow.
    [[nodiscard]] bool pointer_inside() const noexcept { return pointer_inside_; }
    PointerStyle pointer_style();
    // Whether the event of the last call of an entry point that delivers one (pointer, key, text input or scroll) was
    // handled: a handler took it, or Elegance acted on it itself (Tab moving focus, Copy and Select All on selected
    // text, menu navigation). False when nothing heard it. A call that ends in an exception from a handler counts as
    // handled.
    [[nodiscard]] bool consumed() const noexcept { return consumed_; }
    bool key(const KeyEvent& event);
    // Menus: unhandled Up/Down move focus like Shift+Tab/Tab, Home/End to the first/last item.
    void set_menu_navigation(bool enabled) noexcept { menu_navigation_ = enabled; }
    // Focuses an element (no ring), e.g. a menu item under the pointer.
    bool focus(Element* element) {
        const DeferEffects defer;
        return focus_->focus(element, false);
    }
    bool text_input(const TextInputEvent& event);
    bool scroll(ScrollEvent event);
    // Trackpad gestures. MagnifyEvent::scale and RotateEvent::degrees are filled in here, from the
    // deltas since `began`.
    bool magnify(MagnifyEvent event);
    bool rotate(RotateEvent event);
    bool two_finger_double_tap(Point location);
    // Whether pressing at `location` should move the window: the innermost handler there is a
    // .window_drag_area() (controls inside one take their clicks).
    bool drags_window_at(Point location);
    // Re-evaluates hover at the last pointer position (content may have moved under it, e.g.
    // scrolled).
    bool refresh_hover();
    // Call after If/ForEach removed elements: re-evaluates hover at the last pointer position.
    // (Elements tell the dispatcher themselves when they go: element_leaving() and
    // element_destroyed().)
    bool revalidate();
    // `subtree` is being unmounted or starts leaving: what it had going ends, as if it had ended
    // normally (a cancel, a hover exit, a cancelled pinch or rotate), and focus leaves it.
    void leaving(Element& subtree);
    // `element` is being destroyed: nothing here refers to it any more.
    void forget(const Element* element) noexcept;
    // Call each frame, after effects: cancels the press and gestures of views that became
    // .disabled(), and moves focus off a view that can't take it any more.
    bool release_disabled();
    // Delivers hover changes whose delay has passed, and long presses held long enough.
    bool tick();
    // When the next pending hover change or long press is due (steady clock seconds), if any.
    [[nodiscard]] std::optional<double> next_deadline() const;

private:
    // A handler-bearing element the pointer is over, or that still has to hear that it left.
    struct Hover {
        Element* element;
        bool over;      // the pointer is over it now
        bool reported;  // what its handler was last told
        double due;     // when to tell it `over`; < 0 when nothing is pending
    };

    // A gesture recognizer watching the press that's down.
    struct Watcher {
        Element* element;
        GestureRecognizer* recognizer;
    };

    std::vector<Element*> path_at(Point location);
    // Shows the watchers a press event; the first to recognize the press takes it. Simultaneous
    // gestures see it too.
    bool watch(const PointerEvent& event);
    // Lets watchers whose deadline passed take the press.
    bool expire_watchers();
    bool take_press(const Watcher& winner);
    bool update_hover(const std::vector<Element*>& path);
    bool bubble(const std::vector<Element*>& path, const PointerEvent& event);
    bool move_focus(bool forward);
    bool focus_edge(bool first);
    // A handler that throws ends the event (and, during a press, the press): see guarded().
    template <class F>
    bool guarded(bool press, F&& work);
    void end_press();
    [[nodiscard]] bool in_press() const noexcept;
    // The entry points' work, which they run through guarded().
    bool tick_unguarded();
    bool pointer_moved_unguarded(Point location);
    bool pointer_button_unguarded(PointerEvent::Kind kind, Point location, MouseButton button, int click_count, KeyModifiers modifiers);
    bool pointer_left_unguarded();
    bool key_unguarded(const KeyEvent& event);
    bool scroll_unguarded(ScrollEvent event);
    bool magnify_unguarded(MagnifyEvent event);
    bool rotate_unguarded(RotateEvent event);
    bool two_finger_double_tap_unguarded(Point location);
    bool text_input_unguarded(const TextInputEvent& event);
    bool refresh_hover_unguarded();
    bool revalidate_unguarded();
    void leaving_unguarded(Element& subtree);
    bool release_disabled_unguarded();

    Element* root_;
    FocusManager* focus_;
    bool consumed_ = false; // see consumed()
    bool menu_navigation_ = false;
    std::vector<Hover> hovers_; // outermost first
    Element* captured_ = nullptr;
    bool press_dead_ = false; // a handler threw during this press: the rest goes to no handler
    bool captured_cancellable_ = false; // gestures around captured_ may take its press
    std::vector<Watcher> watchers_;     // high priority, then normal; each innermost first
    // Simultaneous gestures watching the press: they never take it, and once one recognizes it
    // gets the rest of the press's events beside whatever has it.
    struct Companion {
        Element* element = nullptr;
        GestureRecognizer* recognizer = nullptr;
        bool active = false;
    };
    std::vector<Companion> companions_;
    Point last_location_;
    bool pointer_inside_ = false;
    // Wheel latching: a scroll gesture stays with the element that took its first event (a page
    // scrolled past a horizontal shelf keeps scrolling) until the wheel pauses or the pointer
    // moves. Trackpad gestures with phases stay until the next one begins, momentum included.
    Element* wheel_latched_ = nullptr;
    bool wheel_phased_ = false; // the latched gesture has phases
    double last_wheel_ = 0;     // when the last wheel event came
    Point last_wheel_location_; // where
    // Pinch and rotate gestures go to whoever took their `began`.
    Element* magnify_latched_ = nullptr;
    Element* rotate_latched_ = nullptr;
    float magnify_scale_ = 1;
    float rotate_degrees_ = 0;
};

// Tells every window's dispatcher that `subtree` is being unmounted or starts leaving
// (EventDispatcher::leaving). Dynamic containers call it before a child goes. UI thread.
void element_leaving(Element& subtree);
// Tells every window's dispatcher that `element` is being destroyed (EventDispatcher::forget).
// Element's destructor calls it.
void element_destroyed(const Element* element) noexcept;

} // namespace elg::detail

#endif // ELG_VIEW_EVENT_DISPATCHER_H
