// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "app/window_fullscreen.h"

namespace elg::detail {

void WindowFullscreen::request(bool enter, const Ask& ask) {
    // Pending before it is passed on: a platform that answers at once reports as the call returns.
    pending_ = enter;
    if (ask) {
        ask(enter);
    }
}

void WindowFullscreen::enter(const Ask& ask) {
    request(true, ask);
}

void WindowFullscreen::leave(const Ask& ask) {
    request(false, ask);
}

void WindowFullscreen::toggle(const Ask& ask) {
    request(pending_ ? !*pending_ : !fullscreen_.peek(), ask);
}

void WindowFullscreen::reported(bool fullscreen) {
    if (fullscreen == fullscreen_.peek()) {
        return; // not a change: a request that it answers is still pending
    }
    pending_.reset();
    fullscreen_ = fullscreen;
}

void WindowFullscreen::gone() {
    pending_.reset();
    fullscreen_ = false;
}

} // namespace elg::detail
