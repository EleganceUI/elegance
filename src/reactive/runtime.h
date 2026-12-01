// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_REACTIVE_RUNTIME_H
#define ELG_REACTIVE_RUNTIME_H

#include <functional>
#include <optional>
#include <thread>

namespace elg::detail {

class ReactiveNode;

// Runs `function` with `observer` as the reader: what it reads becomes `observer`'s dependencies,
// in place of the ones it had. For reads made outside a run of the observer, such as a canvas's
// drawing while it paints.
void track_reads(ReactiveNode& observer, const std::function<void()>& function);
// The same, keeping the dependencies `observer` had: what `function` reads is added to them.
void add_reads(ReactiveNode& observer, const std::function<void()>& function);

// Pins reactive state to the App's UI thread while it runs (nullopt: no restriction).
void set_ui_thread(std::optional<std::thread::id> thread) noexcept;

// Called, on the UI thread, when an effect is scheduled while none was, so that a host that has no event loop learns that
// a flush has work (ELGSPEC-0038.R6). It must only signal: it runs inside the write that scheduled the effect, and
// must not call Elegance. An empty function removes it. UI thread.
void set_effects_waker(std::function<void()> waker);

} // namespace elg::detail

#endif // ELG_REACTIVE_RUNTIME_H
