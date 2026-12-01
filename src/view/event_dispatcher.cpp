// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "view/event_dispatcher.h"

#include "view/window_drag.h"

#include "core/app_errors.h"

#include <algorithm>
#include <chrono>
#include <cmath>
#include <functional>
#include <ranges>
#include <unordered_set>

namespace elg::detail {

// --- FocusManager ---

bool FocusManager::focus(Element* element, bool visible, bool navigated) {
    if (element && !element->event_handler()) {
        return false; // only elements with a handler can hold focus
    }
    navigated_ = navigated;
    if (element == focused_) {
        if (std::exchange(visible_, visible) == visible) {
            return false;
        }
        if (element) {
            element->invalidate_paint(); // its ring shows or goes
        }
        return true;
    }
    Element* const previous = std::exchange(focused_, element);
    // Both draw their focus rings, or not, again.
    if (previous) {
        previous->invalidate_paint();
    }
    if (element) {
        element->invalidate_paint();
    }
    visible_ = visible;
    set_text_input(element && element->event_handler()->accepts_text_input(),
                   element && element->secure_text_input());
    // focused_ is already updated, so handlers (e.g. a .focused binding) see the new focus.
    if (previous) {
        previous->event_handler()->focus(false);
    }
    if (element) {
        element->event_handler()->focus(true);
    }
    notify_watches();
    return true;
}

bool FocusManager::contains_focus(const Element* scope) const noexcept {
    for (const Element* element = focused_; element; element = element->parent()) {
        if (element == scope) {
            return true;
        }
    }
    return false;
}

Element* FocusManager::first_focusable(Element& scope) {
    Element* found = nullptr;
    std::function<void(Element&)> walk = [&](Element& element) {
        if (found || blocks_focus(element)) {
            return;
        }
        if (EventHandler* handler = element.event_handler(); handler && handler->focusable()) {
            found = &element;
            return;
        }
        element.for_each_child(walk);
    };
    scope.for_each_child(walk);
    if (!found) {
        if (EventHandler* handler = scope.event_handler(); handler && handler->focusable()) {
            found = &scope;
        }
    }
    return found;
}

void FocusManager::watch(Element* scope, std::function<void(bool)> changed) {
    watches_.push_back({scope, std::move(changed), contains_focus(scope)});
}

void FocusManager::notify_watches() {
    // Copied first: a callback's state change may add or remove watches.
    std::vector<std::pair<std::function<void(bool)>, bool>> calls;
    for (Watch& watch : watches_) {
        const bool within = contains_focus(watch.scope);
        if (within != watch.within) {
            watch.within = within;
            calls.emplace_back(watch.changed, within);
        }
    }
    for (const auto& [changed, within] : calls) {
        changed(within);
    }
}

void FocusManager::select_text(TextElement* text) {
    if (selected_text_ && selected_text_ != text) {
        std::exchange(selected_text_, nullptr)->clear_selection();
    }
    selected_text_ = text;
}

void FocusManager::forget(const Element* element) noexcept {
    std::erase_if(watches_, [&](const Watch& watch) { return watch.scope == element; });
    if (focused_ == element) {
        focused_ = nullptr;
        set_text_input(false, false);
        try {
            notify_watches();
        } catch (...) {
            // Swallowed: a binding that throws while the tree is torn down has nowhere to report to.
        }
    }
}

// --- EventDispatcher ---

std::vector<Element*> EventDispatcher::path_at(Point location) {
    std::vector<Element*> path;
    root_->hit_test(location, path);
    return path;
}

namespace {

// The focus stops in tree pre-order, appended to `order`, in one walk of the tree. A
// `.focused(binding)` scope is a stop only when nothing inside it is focusable, which the walk
// learns from the scope's children rather than from the scope's focusable(), which would walk them
// again for every scope. Inside a `.focusable(false)` scope nothing is a stop, but what's focusable
// there still counts for the scopes around it, as it does for focusable().
// Returns whether `element` or something inside it is focusable, as a scope around it counts it.
bool collect_focus_order(Element& element, bool blocked, std::vector<Element*>& order) {
    blocked = blocked || blocks_focus(element);
    EventHandler* const handler = element.event_handler();
    const bool scope = handler && is_focus_scope(*handler);
    const bool focusable = handler && !scope && handler->focusable();
    if (focusable && !blocked) {
        order.push_back(&element);
    }
    bool inner = false;
    element.for_each_child([&](Element& child) {
        if (collect_focus_order(child, blocked, order)) {
            inner = true;
        }
    });
    if (scope && !inner && !blocked) {
        order.push_back(&element); // nothing inside was a stop, so this is its pre-order place
    }
    return focusable || scope || inner;
}


// The event as `element` sees it: in its layout's coordinates. Content inside .offset is drawn
// (and hit) away from where it's laid out, so the pointer is moved back by those offsets.
PointerEvent local_event(PointerEvent event, const Element& element) {
    const Rect drawn = element.drawn_frame();
    const Rect laid_out = element.frame();
    event.location.x -= drawn.x - laid_out.x;
    event.location.y -= drawn.y - laid_out.y;
    return event;
}

// Delivers `event` to `element`'s handler, in its coordinates.
// A handler that asks for a redraw changed what its element draws: the element paints again.
EventResult drawn(Element& element, EventResult result) {
    if (result.redraw) {
        element.invalidate_paint();
    }
    return result;
}

EventResult deliver(const PointerEvent& event, Element& element) {
    return drawn(element, element.event_handler()->pointer(local_event(event, element), element.frame()));
}

double now_seconds() {
    return std::chrono::duration<double>(std::chrono::steady_clock::now().time_since_epoch()).count();
}

} // namespace

bool EventDispatcher::update_hover(const std::vector<Element*>& path) {
    const double now = now_seconds();
    const auto under_pointer = [&](const Element* element) { return std::ranges::find(path, element) != path.end(); };
    // Schedules telling the handler about a change, or cancels a pending one that was undone
    // (e.g. the pointer left before the enter delay passed).
    const auto schedule = [&](Hover& hover) {
        if (hover.over == hover.reported) {
            hover.due = -1;
        } else if (hover.due < 0) {
            const HoverDelay delay = hover.element->effective_hover_delay();
            hover.due = now + (hover.over ? delay.enter : delay.exit);
        }
    };

    for (Hover& hover : hovers_) {
        hover.over = under_pointer(hover.element);
        schedule(hover);
    }
    for (Element* element : path) {
        if (element->event_handler() &&
            std::ranges::find(hovers_, element, &Hover::element) == hovers_.end()) {
            Hover hover{element, true, false, -1};
            schedule(hover);
            hovers_.push_back(hover);
        }
    }
    return tick();
}

bool EventDispatcher::tick_unguarded() {
    const DeferEffects defer;
    const double now = now_seconds();
    bool redraw = expire_watchers();
    // Leaves innermost first, then enters outermost first, like the DOM's mouseleave/enter.
    for (auto& hover : std::ranges::reverse_view(hovers_)) {
        if (hover.due >= 0 && hover.due <= now && !hover.over) {
            hover.reported = false;
            hover.due = -1;
            redraw |= drawn(*hover.element, hover.element->event_handler()->hover(false)).redraw;
        }
    }
    for (Hover& hover : hovers_) {
        if (hover.due >= 0 && hover.due <= now && hover.over) {
            hover.reported = true;
            hover.due = -1;
            redraw |= drawn(*hover.element, hover.element->event_handler()->hover(true)).redraw;
        }
    }
    // Forget elements the pointer is off that have nothing left to hear.
    std::erase_if(hovers_, [](const Hover& hover) { return !hover.over && !hover.reported && hover.due < 0; });
    return redraw;
}

std::optional<double> EventDispatcher::next_deadline() const {
    std::optional<double> next;
    for (const Watcher& watcher : watchers_) {
        if (const auto due = watcher.recognizer->deadline(); due && (!next || *due < *next)) {
            next = due;
        }
    }
    for (const Companion& companion : companions_) {
        if (const auto due = companion.recognizer->deadline(); due && (!next || *due < *next)) {
            next = due;
        }
    }
    for (const Hover& hover : hovers_) {
        if (hover.due >= 0 && (!next || hover.due < *next)) {
            next = hover.due;
        }
    }
    return next;
}

bool EventDispatcher::bubble(const std::vector<Element*>& path, const PointerEvent& event) {
    bool redraw = false;
    // Offers the event to `element` if its handler hears this phase; true if it consumed it.
    const auto offer = [&](Element* element, EventPhase phase) {
        EventHandler* handler = element->event_handler();
        if (!handler || handler->phase() != phase) {
            return false;
        }
        const EventResult result = deliver(event, *element);
        redraw |= result.redraw;
        if (!result.consumed) {
            return false;
        }
        consumed_ = true;
        if (event.kind == PointerEvent::Kind::down) {
            // A second press taken while another view holds the pointer: that view hears
            // that its press is over first.
            if (Element* previous = std::exchange(captured_, nullptr); previous && previous != element) {
                redraw |= deliver(PointerEvent{.kind = PointerEvent::Kind::cancel, .location = event.location,
                                               .window_location = event.window_location},
                                  *previous)
                              .redraw;
            }
            captured_ = element;
            captured_cancellable_ = result.cancellable;
        }
        return true;
    };
    // The capture phase, outermost first, then the bubble phase, innermost first.
    for (Element* element : path) {
        if (offer(element, EventPhase::capture)) {
            return redraw;
        }
    }
    for (Element* element : std::ranges::reverse_view(path)) {
        if (offer(element, EventPhase::bubble)) {
            return redraw;
        }
    }
    return redraw;
}

bool EventDispatcher::pointer_moved_unguarded(Point location) {
    const DeferEffects defer;
    // Moving the mouse ends a wheel gesture, so the next one goes to what's under it. Ignored
    // right after a wheel event, when a hand on the wheel jiggles the mouse.
    constexpr double kWheelMoveGrace = 0.1;
    constexpr float kWheelMoveSlop = 4;
    if (wheel_latched_ && !wheel_phased_ && now_seconds() - last_wheel_ > kWheelMoveGrace &&
        std::hypot(location.x - last_wheel_location_.x, location.y - last_wheel_location_.y) > kWheelMoveSlop) {
        wheel_latched_ = nullptr;
    }
    last_location_ = location;
    pointer_inside_ = true;
    const std::vector<Element*> path = path_at(location);
    bool redraw = update_hover(path);
    if (press_dead_) {
        return redraw; // a press a handler threw in: the rest of it goes to no handler
    }
    redraw |= expire_watchers();
    const PointerEvent move{.kind = PointerEvent::Kind::move, .location = location, .window_location = location};
    if (captured_) {
        const EventResult result = deliver(move, *captured_);
        redraw |= result.redraw;
        consumed_ |= result.consumed;
    } else {
        redraw |= bubble(path, PointerEvent{.kind = PointerEvent::Kind::hover, .location = location, .window_location = location});
    }
    return redraw | watch(move);
}

bool EventDispatcher::pointer_button_unguarded(PointerEvent::Kind kind, Point location, MouseButton button,
                                     int click_count, KeyModifiers modifiers) {
    const DeferEffects defer;
    last_location_ = location;
    pointer_inside_ = true;
    if (kind == PointerEvent::Kind::down) {
        press_dead_ = false; // a new press
    }
    const PointerEvent event{.kind = kind,
                             .location = location,
                             .button = button,
                             .click_count = click_count,
                             .modifiers = modifiers,
                             .window_location = location};
    const std::vector<Element*> path = path_at(location);
    bool redraw = update_hover(path);
    // A press a handler threw in: the rest of it goes to no handler.
    if (kind == PointerEvent::Kind::up && std::exchange(press_dead_, false)) {
        return redraw;
    }

    if (kind == PointerEvent::Kind::down) {
        // A press anywhere but on the selected Text clears its selection (ELGSPEC-0030.R6).
        if (TextElement* selected = focus_->selected_text(); selected && std::ranges::find(path, selected) == path.end()) {
            selected->clear_selection();
            redraw = true;
        }
        // Clicking focuses what was clicked (without a ring) or, on nothing focusable, clears focus.
        Element* target = nullptr;
        for (auto element : std::ranges::reverse_view(path)) {
            if (EventHandler* handler = element->event_handler(); handler && handler->focusable()) {
                target = element;
                break;
            }
        }
        // Inside a .focusable(false) scope (e.g. caption buttons) a click leaves focus alone.
        if (!std::ranges::any_of(path, [](Element* element) { return blocks_focus(*element); })) {
            redraw |= focus_->focus(target, false);
        }
    }
    if (kind == PointerEvent::Kind::up) {
        // A long press that came due before the release takes it.
        redraw |= expire_watchers();
        if (Element* target = std::exchange(captured_, nullptr)) {
            const EventResult result = deliver(event, *target);
            redraw |= result.redraw;
            consumed_ |= result.consumed;
        } else {
            redraw |= bubble(path, event);
        }
        redraw |= watch(event);
        watchers_.clear();
        return redraw;
    }
    redraw |= bubble(path, event);
    if (kind == PointerEvent::Kind::down) {
        // Recognizers under the press watch it: those inside the handler that took it, and those
        // around it if it lets them.
        for (const Watcher& watcher : watchers_) {
            watcher.recognizer->reset();
        }
        watchers_.clear();
        for (const Companion& companion : companions_) {
            companion.recognizer->reset();
        }
        companions_.clear();
        // High-priority gestures go first, and may take presses from any handler; simultaneous
        // ones only watch.
        std::vector<Watcher> high;
        bool inside_captor = true; // innermost first: until passing captured_
        for (auto element : std::ranges::reverse_view(path)) {
            if (element == captured_) {
                inside_captor = false;
            }
            auto* recognizer = dynamic_cast<GestureRecognizer*>(element->event_handler());
            if (!recognizer) {
                continue;
            }
            if (recognizer->gesture_options.simultaneous) {
                companions_.push_back({element, recognizer});
            } else if (recognizer->gesture_options.priority == GesturePriority::high) {
                high.push_back({element, recognizer});
            } else if (inside_captor || captured_cancellable_) {
                watchers_.push_back({element, recognizer});
            }
        }
        watchers_.insert(watchers_.begin(), high.begin(), high.end());
        redraw |= watch(event);
    }
    return redraw;
}

bool EventDispatcher::watch(const PointerEvent& event) {
    bool redraw = false;
    for (Companion& companion : companions_) {
        if (companion.active) {
            redraw |= deliver(event, *companion.element).redraw;
        } else if (companion.recognizer->observe(local_event(event, *companion.element),
                                                 companion.element->frame())) {
            companion.active = true;
            redraw = true;
        }
    }
    if (event.kind == PointerEvent::Kind::up || event.kind == PointerEvent::Kind::cancel) {
        companions_.clear(); // the press is over; those still watching reset on it
    }
    for (const Watcher& watcher : watchers_) {
        if (watcher.recognizer->observe(local_event(event, *watcher.element), watcher.element->frame())) {
            return take_press(watcher);
        }
    }
    return redraw;
}

bool EventDispatcher::expire_watchers() {
    bool redraw = false;
    for (Companion& companion : companions_) {
        if (const auto due = companion.recognizer->deadline();
            !companion.active && due && *due <= now_seconds() && companion.recognizer->expire()) {
            companion.active = true;
            redraw = true;
        }
    }
    if (watchers_.empty()) {
        return redraw;
    }
    const double now = now_seconds();
    for (const Watcher& watcher : watchers_) {
        if (const auto due = watcher.recognizer->deadline(); due && *due <= now && watcher.recognizer->expire()) {
            return take_press(watcher);
        }
    }
    return redraw;
}

bool EventDispatcher::take_press(const Watcher& winner) {
    const Watcher taken = winner; // watchers_ is cleared below
    if (Element* previous = std::exchange(captured_, taken.element); previous && previous != taken.element) {
        deliver(PointerEvent{.kind = PointerEvent::Kind::cancel, .location = last_location_, .window_location = last_location_},
                *previous);
    }
    for (const Watcher& watcher : watchers_) {
        if (watcher.element != taken.element) {
            watcher.recognizer->reset();
        }
    }
    watchers_.clear();
    captured_cancellable_ = false;
    return true;
}

bool EventDispatcher::pointer_left_unguarded() {
    const DeferEffects defer;
    // While a button is held the platform keeps the pointer captured, so leaving only matters
    // for hover.
    pointer_inside_ = false;
    return update_hover({});
}

bool EventDispatcher::key_unguarded(const KeyEvent& event) {
    const DeferEffects defer;
    bool redraw = false;
    // The focused element and its ancestors; with nothing focused, the root alone (a window's
    // floating layer closes its floating content on Esc). Capture handlers from the root in,
    // then bubble handlers from the focused element out.
    std::vector<Element*> route;
    for (Element* element = focus_->focused() ? focus_->focused() : root_; element; element = element->parent()) {
        route.push_back(element);
    }
    const auto offer = [&](Element* element, EventPhase phase) {
        EventHandler* handler = element->event_handler();
        if (!handler || handler->phase() != phase) {
            return false;
        }
        const EventResult result = drawn(*element, handler->key(event));
        redraw |= result.redraw;
        consumed_ |= result.consumed;
        return result.consumed;
    };
    for (Element* element : std::ranges::reverse_view(route)) {
        if (offer(element, EventPhase::capture)) {
            return redraw;
        }
    }
    for (Element* element : route) {
        if (offer(element, EventPhase::bubble)) {
            return redraw;
        }
    }
    // Copy and Select All for the window's selected Text, after every handler, as the root's
    // would (ELGSPEC-0030.R8, R10): Edit menu items send the same keys.
    if (TextElement* selected = focus_->selected_text();
        selected && event.kind == KeyEvent::Kind::down && event.modifiers == primary_modifier()) {
        if (event.key == Key::c && selected->selection_start() != selected->selection_end()) {
            if (WindowServices* services = focus_->services()) {
                services->set_clipboard_text(selected->selected_text());
            }
            consumed_ = true;
            return true;
        }
        if (event.key == Key::a) {
            selected->select_all();
            consumed_ = true;
            return true;
        }
    }
    const bool plain_tab = event.kind == KeyEvent::Kind::down && event.key == Key::tab &&
                           !has(event.modifiers, KeyModifiers::control | KeyModifiers::alt | KeyModifiers::super);
    if (plain_tab) {
        redraw |= move_focus(!has(event.modifiers, KeyModifiers::shift));
    }
    if (menu_navigation_ && event.kind == KeyEvent::Kind::down) {
        switch (event.key) {
        case Key::down: redraw |= move_focus(true); break;
        case Key::up: redraw |= move_focus(false); break;
        case Key::home: redraw |= focus_edge(true); break;
        case Key::end: redraw |= focus_edge(false); break;
        default: break;
        }
    }
    return redraw;
}

bool EventDispatcher::focus_edge(bool first) {
    if (!root_) {
        return false;
    }
    std::vector<Element*> order;
    collect_focus_order(*root_, false, order);
    if (order.empty()) {
        return false;
    }
    consumed_ = true; // Elegance moved focus on its own
    return focus_->focus(first ? order.front() : order.back(), true, true);
}

bool EventDispatcher::move_focus(bool forward) {
    if (!root_) {
        return false;
    }
    std::vector<Element*> order;
    collect_focus_order(*root_, false, order);
    if (order.empty()) {
        return false;
    }
    const auto current = std::ranges::find(order, focus_->focused());
    Element* next = nullptr;
    if (current == order.end()) {
        next = forward ? order.front() : order.back();
    } else {
        const std::size_t index = static_cast<std::size_t>(current - order.begin());
        next = order[(index + (forward ? 1 : order.size() - 1)) % order.size()];
    }
    consumed_ = true; // Elegance moved focus on its own
    const bool redraw = focus_->focus(next, true, true);
    for (Element* ancestor = next->parent(); ancestor; ancestor = ancestor->parent()) {
        ancestor->reveal(next->frame());
    }
    return redraw;
}

bool EventDispatcher::scroll_unguarded(ScrollEvent event) {
    const DeferEffects defer;
    // A wheel gesture ends after this long without wheel events.
    constexpr double kWheelGesturePause = 0.5;
    const Point location = event.location;
    event.window_location = location;
    last_location_ = location;
    pointer_inside_ = true;
    const double now = now_seconds();
    const bool phased = event.phase != GesturePhase::none;
    // Fingers touching down start a new gesture; until they move, every scroll view under them
    // hears it (to stop a bounce), and the first to take a delta keeps the gesture.
    if (phased ? event.phase == GesturePhase::began && !event.momentum
               : wheel_phased_ || now - last_wheel_ > kWheelGesturePause) {
        wheel_latched_ = nullptr;
    }
    wheel_phased_ = phased;
    last_wheel_ = now;
    last_wheel_location_ = location;

    // Latched: to that element and its ancestors, whatever is under the pointer now. Otherwise
    // the innermost element under the pointer first, and whichever takes it is latched.
    std::vector<Element*> path;
    if (wheel_latched_) {
        for (Element* element = wheel_latched_; element; element = element->parent()) {
            path.insert(path.begin(), element);
        }
    } else {
        path = path_at(location);
    }
    bool redraw = false;
    // Capture handlers from the outermost in, then bubble handlers from the innermost out.
    const auto offer = [&](Element* element, EventPhase phase) {
        EventHandler* handler = element->event_handler();
        if (!handler || handler->phase() != phase) {
            return false;
        }
        const EventResult result = drawn(*element, handler->scroll(event, element->frame()));
        redraw |= result.redraw;
        if (result.consumed && !wheel_latched_) {
            wheel_latched_ = element;
        }
        consumed_ |= result.consumed;
        return result.consumed;
    };
    for (Element* element : path) {
        if (offer(element, EventPhase::capture)) {
            return redraw;
        }
    }
    for (Element* element : std::ranges::reverse_view(path)) {
        if (offer(element, EventPhase::bubble)) {
            return redraw;
        }
    }
    return redraw;
}

namespace {

// Pinch and rotate: `began` goes to the innermost handler under the pointer that takes it, the rest
// of the gesture to that one.
template <class Event, class Deliver>
bool gesture(Element*& latched, const std::vector<Element*>& path, const Event& event, Deliver deliver) {
    bool redraw = false;
    if (event.phase == GesturePhase::began || event.phase == GesturePhase::none) {
        latched = nullptr;
        for (auto element : std::ranges::reverse_view(path)) {
            if (EventHandler* handler = element->event_handler()) {
                const EventResult result = drawn(*element, deliver(*handler, event));
                redraw |= result.redraw;
                if (result.consumed) {
                    latched = element;
                    break;
                }
            }
        }
    } else if (latched) {
        if (EventHandler* handler = latched->event_handler()) {
            redraw = drawn(*latched, deliver(*handler, event)).redraw;
        }
    }
    if (event.phase == GesturePhase::ended || event.phase == GesturePhase::cancelled) {
        latched = nullptr;
    }
    return redraw;
}

} // namespace

bool EventDispatcher::magnify_unguarded(MagnifyEvent event) {
    const DeferEffects defer;
    magnify_scale_ = event.phase == GesturePhase::began ? event.delta : magnify_scale_ * event.delta;
    event.scale = magnify_scale_;
    return gesture(magnify_latched_, path_at(event.location), event,
                   [](EventHandler& handler, const MagnifyEvent& e) { return handler.magnify(e); });
}

bool EventDispatcher::rotate_unguarded(RotateEvent event) {
    const DeferEffects defer;
    rotate_degrees_ = event.phase == GesturePhase::began ? event.delta : rotate_degrees_ + event.delta;
    event.degrees = rotate_degrees_;
    return gesture(rotate_latched_, path_at(event.location), event,
                   [](EventHandler& handler, const RotateEvent& e) { return handler.rotate(e); });
}

bool EventDispatcher::two_finger_double_tap_unguarded(Point location) {
    const DeferEffects defer;
    bool redraw = false;
    const std::vector<Element*> path = path_at(location);
    for (auto element : std::ranges::reverse_view(path)) {
        if (EventHandler* handler = element->event_handler()) {
            const EventResult result = drawn(*element, handler->two_finger_double_tap(location));
            redraw |= result.redraw;
            if (result.consumed) {
                break;
            }
        }
    }
    return redraw;
}

bool EventDispatcher::text_input_unguarded(const TextInputEvent& event) {
    const DeferEffects defer;
    bool redraw = false;
    // The focused element and its ancestors (none when nothing is focused): capture handlers from
    // the root in, then bubble handlers from the focused element out.
    std::vector<Element*> route;
    for (Element* element = focus_->focused(); element; element = element->parent()) {
        route.push_back(element);
    }
    const auto offer = [&](Element* element, EventPhase phase) {
        EventHandler* handler = element->event_handler();
        if (!handler || handler->phase() != phase) {
            return false;
        }
        const EventResult result = drawn(*element, handler->text_input(event));
        redraw |= result.redraw;
        consumed_ |= result.consumed;
        return result.consumed;
    };
    for (Element* element : std::ranges::reverse_view(route)) {
        if (offer(element, EventPhase::capture)) {
            return redraw;
        }
    }
    for (Element* element : route) {
        if (offer(element, EventPhase::bubble)) {
            return redraw;
        }
    }
    return redraw;
}

bool EventDispatcher::drags_window_at(Point location) {
    const std::vector<Element*> path = path_at(location);
    for (auto element : std::ranges::reverse_view(path)) {
        if (EventHandler* handler = element->event_handler()) {
            const auto* drag = dynamic_cast<const WindowDragHandler*>(handler);
            return drag && drag->enabled();
        }
    }
    return false;
}

PointerStyle EventDispatcher::pointer_style() {
    std::vector<Element*> path;
    if (captured_) {
        for (Element* element = captured_; element; element = element->parent()) {
            path.insert(path.begin(), element);
        }
    } else {
        path = path_at(last_location_);
    }
    for (auto& element : std::ranges::reverse_view(path)) {
        if (const EventHandler* handler = element->event_handler()) {
            if (const PointerStyle style = handler->pointer_style(last_location_); style != PointerStyle::automatic) {
                return style;
            }
        }
    }
    return PointerStyle::arrow;
}

bool EventDispatcher::refresh_hover_unguarded() {
    const DeferEffects defer;
    return pointer_inside_ && update_hover(path_at(last_location_));
}

bool EventDispatcher::revalidate_unguarded() {
    const DeferEffects defer;
    return pointer_inside_ ? update_hover(path_at(last_location_)) : false;
}

namespace {

// The dispatchers of the windows open now (UI thread).
std::vector<EventDispatcher*>& dispatchers() {
    static std::vector<EventDispatcher*> all;
    return all;
}

bool inside(const Element* element, const Element& subtree) {
    for (; element; element = element->parent()) {
        if (element == &subtree) {
            return true;
        }
    }
    return false;
}

} // namespace

EventDispatcher::EventDispatcher(Element& root, FocusManager& focus) : root_(&root), focus_(&focus) {
    dispatchers().push_back(this);
}

EventDispatcher::~EventDispatcher() {
    std::erase(dispatchers(), this);
}

void EventDispatcher::leaving_unguarded(Element& subtree) {
    const DeferEffects defer;
    const auto in = [&](const Element* element) { return element && inside(element, subtree); };
    const PointerEvent cancel{.kind = PointerEvent::Kind::cancel, .location = last_location_,
                              .window_location = last_location_};
    if (in(captured_)) {
        deliver(cancel, *std::exchange(captured_, nullptr));
    }
    if (TextElement* selected = focus_->selected_text(); in(selected)) {
        selected->clear_selection(); // ELGSPEC-0030.R7
    }
    std::erase_if(watchers_, [&](const Watcher& watcher) {
        if (!in(watcher.element)) {
            return false;
        }
        watcher.recognizer->reset();
        return true;
    });
    std::erase_if(companions_, [&](const Companion& companion) {
        if (!in(companion.element)) {
            return false;
        }
        if (companion.active) {
            deliver(cancel, *companion.element);
        } else {
            companion.recognizer->reset();
        }
        return true;
    });
    if (in(magnify_latched_)) {
        Element& latched = *std::exchange(magnify_latched_, nullptr);
        drawn(latched, latched.event_handler()->magnify({.phase = GesturePhase::cancelled}));
    }
    if (in(rotate_latched_)) {
        Element& latched = *std::exchange(rotate_latched_, nullptr);
        drawn(latched, latched.event_handler()->rotate({.phase = GesturePhase::cancelled}));
    }
    if (in(wheel_latched_)) {
        wheel_latched_ = nullptr;
    }
    std::erase_if(hovers_, [&](const Hover& hover) {
        if (!in(hover.element)) {
            return false;
        }
        if (hover.reported) {
            drawn(*hover.element, hover.element->event_handler()->hover(false));
        }
        return true;
    });
    if (in(focus_->focused())) {
        focus_->focus(nullptr, false);
    }
}

void EventDispatcher::forget(const Element* element) noexcept {
    std::erase_if(hovers_, [&](const Hover& hover) { return hover.element == element; });
    if (captured_ == element) {
        captured_ = nullptr;
    }
    std::erase_if(watchers_, [&](const Watcher& watcher) { return watcher.element == element; });
    std::erase_if(companions_, [&](const Companion& companion) { return companion.element == element; });
    for (Element** latched : {&wheel_latched_, &magnify_latched_, &rotate_latched_}) {
        if (*latched == element) {
            *latched = nullptr;
        }
    }
}

void element_leaving(Element& subtree) {
    for (EventDispatcher* dispatcher : std::vector(dispatchers())) {
        dispatcher->leaving(subtree);
    }
}

void element_destroyed(const Element* element) noexcept {
    for (EventDispatcher* dispatcher : dispatchers()) {
        dispatcher->forget(element);
    }
}

bool EventDispatcher::release_disabled_unguarded() {
    const DeferEffects defer;
    const auto disabled = [](Element* element) { return element->disabled_handler() != nullptr; };
    const PointerEvent cancel{.kind = PointerEvent::Kind::cancel, .location = last_location_,
                              .window_location = last_location_};
    bool redraw = false;
    if (captured_ && disabled(captured_)) {
        redraw |= deliver(cancel, *std::exchange(captured_, nullptr)).redraw; // the stand-in passes cancel on
    }
    std::erase_if(watchers_, [&](const Watcher& watcher) {
        if (disabled(watcher.element)) {
            watcher.recognizer->reset();
            return true;
        }
        return false;
    });
    std::erase_if(companions_, [&](const Companion& companion) {
        if (!disabled(companion.element)) {
            return false;
        }
        if (companion.active) {
            redraw |= deliver(cancel, *companion.element).redraw;
        } else {
            companion.recognizer->reset();
        }
        return true;
    });
    if (magnify_latched_ && disabled(magnify_latched_)) {
        redraw |= drawn(*magnify_latched_,
                        magnify_latched_->disabled_handler()->magnify({.phase = GesturePhase::cancelled}))
                      .redraw;
        magnify_latched_ = nullptr;
    }
    if (rotate_latched_ && disabled(rotate_latched_)) {
        redraw |= drawn(*rotate_latched_,
                        rotate_latched_->disabled_handler()->rotate({.phase = GesturePhase::cancelled}))
                      .redraw;
        rotate_latched_ = nullptr;
    }
    // Focus leaves a view that can't take it any more (disabled, or a control in a disabled view).
    if (Element* focused = focus_->focused(); focused && !focused->event_handler()->focusable()) {
        redraw |= focus_->focus(nullptr, false);
    }
    return redraw;
}

bool EventDispatcher::in_press() const noexcept {
    return captured_ || !watchers_.empty() || !companions_.empty();
}

// Runs an entry point's work. A handler that throws ends the event there: the exception is
// reported (outside a run, it goes on), and the event counts as handled, so Elegance takes no
// action of its own for it (Tab, a menu shortcut). During a press, the press ends too.
template <class F>
bool EventDispatcher::guarded(bool press, F&& work) {
    consumed_ = false;
    try {
        return std::forward<F>(work)();
    } catch (...) {
        report_app_exception(std::current_exception(), AppCode::event_handler);
        if (press) {
            end_press();
        }
        consumed_ = true;
        return true;
    }
}

// The rest of the press goes to no handler: its captor hears it's cancelled, its gestures reset.
void EventDispatcher::end_press() {
    press_dead_ = true;
    const PointerEvent cancel{.kind = PointerEvent::Kind::cancel, .location = last_location_,
                              .window_location = last_location_};
    if (Element* captor = std::exchange(captured_, nullptr)) {
        run_app_code(AppCode::event_handler, [&] { deliver(cancel, *captor); });
    }
    for (const Watcher& watcher : std::exchange(watchers_, {})) {
        run_app_code(AppCode::event_handler, [&] { watcher.recognizer->reset(); });
    }
    for (const Companion& companion : std::exchange(companions_, {})) {
        run_app_code(AppCode::event_handler, [&] { companion.recognizer->reset(); });
    }
}

// --- Entry points: their work, guarded (see guarded()) ---

bool EventDispatcher::tick() {
    const DeferEffects defer;
    return guarded(in_press(), [&] { return tick_unguarded(); });
}

bool EventDispatcher::pointer_moved(Point location) {
    const DeferEffects defer;
    return guarded(in_press(), [&] { return pointer_moved_unguarded(location); });
}

bool EventDispatcher::pointer_button(PointerEvent::Kind kind, Point location, MouseButton button, int click_count,
                                     KeyModifiers modifiers) {
    const DeferEffects defer;
    return guarded(true, [&] { return pointer_button_unguarded(kind, location, button, click_count, modifiers); });
}

bool EventDispatcher::pointer_left() {
    const DeferEffects defer;
    return guarded(false, [&] { return pointer_left_unguarded(); });
}

bool EventDispatcher::key(const KeyEvent& event) {
    const DeferEffects defer;
    return guarded(false, [&] { return key_unguarded(event); });
}

bool EventDispatcher::scroll(ScrollEvent event) {
    const DeferEffects defer;
    return guarded(false, [&] { return scroll_unguarded(event); });
}

bool EventDispatcher::magnify(MagnifyEvent event) {
    const DeferEffects defer;
    return guarded(false, [&] { return magnify_unguarded(event); });
}

bool EventDispatcher::rotate(RotateEvent event) {
    const DeferEffects defer;
    return guarded(false, [&] { return rotate_unguarded(event); });
}

bool EventDispatcher::two_finger_double_tap(Point location) {
    const DeferEffects defer;
    return guarded(false, [&] { return two_finger_double_tap_unguarded(location); });
}

bool EventDispatcher::text_input(const TextInputEvent& event) {
    const DeferEffects defer;
    return guarded(false, [&] { return text_input_unguarded(event); });
}

bool EventDispatcher::refresh_hover() {
    const DeferEffects defer;
    return guarded(false, [&] { return refresh_hover_unguarded(); });
}

bool EventDispatcher::revalidate() {
    const DeferEffects defer;
    return guarded(false, [&] { return revalidate_unguarded(); });
}

void EventDispatcher::leaving(Element& subtree) {
    const DeferEffects defer;
    guarded(in_press(), [&] {
        leaving_unguarded(subtree);
        return false;
    });
}

bool EventDispatcher::release_disabled() {
    const DeferEffects defer;
    return guarded(in_press(), [&] { return release_disabled_unguarded(); });
}

} // namespace elg::detail
