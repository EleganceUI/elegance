// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_APP_WINDOW_FULLSCREEN_H
#define ELG_APP_WINDOW_FULLSCREEN_H

#include <elg/reactive.h>

#include <functional>
#include <optional>

namespace elg::detail {

// Whether a window is fullscreen, and the requests that an app made to change it (WindowHandle::is_fullscreen and its
// requests, ELGSPEC-0051). UI thread only; knows nothing of the platform, which it is given a function to ask and the
// reports of, so its rules can be tried with plain calls.
//
// What the read gives is what the platform last reported, whoever changed it, and is false before any report. A request
// is pending from when it is made until the platform reports a change of whether the window is fullscreen, or until a
// later request replaces it.
class WindowFullscreen {
public:
    // Passes a request to the platform: true to enter fullscreen, false to leave it. It doesn't wait for the platform,
    // and what the platform does with it doesn't come back through it.
    using Ask = std::function<void(bool enter)>;

    WindowFullscreen() = default;

    // The read: a read of a signal, which an effect or a computed value that read it runs again for when it changes.
    [[nodiscard]] bool read() const { return fullscreen_.get(); }

    // A request to enter, one to leave, and one that does the other of the two: the opposite of the pending request when
    // there is one, else of what the read gives. Each is passed to `ask`, whatever the read gives, so that an app can ask
    // again after a refusal; each replaces the pending request.
    void enter(const Ask& ask);
    void leave(const Ask& ask);
    void toggle(const Ask& ask);

    // The platform reported whether the window is fullscreen. A report that differs from the read is a change, and ends
    // the pending request.
    void reported(bool fullscreen);
    // The window is gone: the read is false and nothing is pending.
    void gone();

    // The pending request: true to enter, false to leave, or none.
    [[nodiscard]] std::optional<bool> pending() const noexcept { return pending_; }

private:
    void request(bool enter, const Ask& ask);

    State<bool> fullscreen_{false};
    std::optional<bool> pending_;
};

} // namespace elg::detail

#endif // ELG_APP_WINDOW_FULLSCREEN_H
