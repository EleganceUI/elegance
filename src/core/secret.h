// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Overwriting the memory of a secret, a password in a secure text field (ELGSPEC-0043), with zeros that the
// compiler keeps. A std::string that held a secret has to be wiped before it is replaced, moved from or
// destroyed: its storage is freed or reused as it is, and a short string keeps its bytes in the object, which
// stay there after a move.

#ifndef ELG_CORE_SECRET_H
#define ELG_CORE_SECRET_H

#include <string>
#include <string_view>

namespace elg::detail {

// Overwrites the whole storage of `text` with zeros, then empties it. Allocates nothing.
void wipe(std::string& text) noexcept;

// What `make_valid_utf8` does to `text`, with the malformed text it replaces wiped.
void make_valid_utf8_secret(std::string& text);

// Calls `observer` before each wipe with the characters that are about to be overwritten (null: no observer).
// For tests, which can't see freed memory: they check what the library wiped.
using WipeObserver = void (*)(std::string_view overwritten);
void set_wipe_observer(WipeObserver observer) noexcept;

// Wipes a string when it goes out of scope, when `active`.
class WipeAtExit {
public:
    WipeAtExit(std::string& text, bool active) noexcept : text_(text), active_(active) {}
    ~WipeAtExit() {
        if (active_) {
            wipe(text_);
        }
    }
    WipeAtExit(const WipeAtExit&) = delete;
    WipeAtExit& operator=(const WipeAtExit&) = delete;
    WipeAtExit(WipeAtExit&&) = delete;
    WipeAtExit& operator=(WipeAtExit&&) = delete;

private:
    std::string& text_;
    bool active_;
};

} // namespace elg::detail

#endif // ELG_CORE_SECRET_H
