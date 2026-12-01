// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// EventDispatcher::consumed(): whether a handler took the event of the last call.

#include "view/event_dispatcher.h"
#include "view/focus.h"
#include "view/view_node.h"

#include <elg/events.h>
#include <elg/reactive.h>
#include <elg/shapes.h>
#include <elg/styles.h>
#include <elg/views.h>

#include <catch2/catch_test_macros.hpp>

#include <memory>

using namespace elg;

namespace {

// A 100 x 100 window with `view` at (25, 25), 50 x 50, over a view that hears nothing.
struct Window {
    detail::FocusManager focus; // outlives the tree: its elements let go of it when destroyed
    std::unique_ptr<detail::Element> root;
    std::unique_ptr<detail::EventDispatcher> events;

    explicit Window(const View& view) {
        root = detail::lower(ZStack(Rectangle().fill(Color::white), view.frame(50, 50)), {});
        root->size_that_fits({100.f, 100.f});
        root->place({}, {100.f, 100.f});
        events = std::make_unique<detail::EventDispatcher>(*root, focus);
    }
};

const View kSquare = Rectangle().fill(Color::black);

} // namespace

TEST_CASE("a pointer press is consumed by the handler under it, and not by nothing", "[events]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    int clicks = 0;
    const Window window(kSquare.on_click([&] { ++clicks; }));

    window.events->pointer_moved({50, 50});
    window.events->pointer_button(PointerEvent::Kind::down, {50, 50}, MouseButton::left, 1, KeyModifiers::none);
    CHECK(window.events->consumed());
    window.events->pointer_button(PointerEvent::Kind::up, {50, 50}, MouseButton::left, 1, KeyModifiers::none);
    CHECK(window.events->consumed());
    CHECK(clicks == 1);

    window.events->pointer_moved({90, 90});
    window.events->pointer_button(PointerEvent::Kind::down, {90, 90}, MouseButton::left, 1, KeyModifiers::none);
    CHECK_FALSE(window.events->consumed());
    window.events->pointer_button(PointerEvent::Kind::up, {90, 90}, MouseButton::left, 1, KeyModifiers::none);
    CHECK_FALSE(window.events->consumed());
}

TEST_CASE("a key is consumed only when a handler takes it", "[events]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    const Window window(kSquare.focusable().on_key([](const KeyEvent& event) { return event.key == Key::a; }));
    window.events->pointer_moved({50, 50});
    window.events->pointer_button(PointerEvent::Kind::down, {50, 50}, MouseButton::left, 1, KeyModifiers::none);
    window.events->pointer_button(PointerEvent::Kind::up, {50, 50}, MouseButton::left, 1, KeyModifiers::none);

    window.events->key({.kind = KeyEvent::Kind::down, .key = Key::a});
    CHECK(window.events->consumed());
    window.events->key({.kind = KeyEvent::Kind::down, .key = Key::b});
    CHECK_FALSE(window.events->consumed());
}

TEST_CASE("Elegance's own action on a key counts as handling it", "[events]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    const Window window(kSquare.focusable());

    window.events->key({.kind = KeyEvent::Kind::down, .key = Key::tab});
    CHECK(window.events->consumed()); // moved focus to the square
    window.events->key({.kind = KeyEvent::Kind::down, .key = Key::b});
    CHECK_FALSE(window.events->consumed());
}
