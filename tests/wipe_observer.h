// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_TESTS_WIPE_OBSERVER_H
#define ELG_TESTS_WIPE_OBSERVER_H

// For tests of ELGSPEC-0043: what the library overwrote while an object of this class lives. Memory that was
// freed can't be read, so they look at what core/secret.h's observer was shown before each overwrite.

#include "core/secret.h"

#include <algorithm>
#include <cstddef>
#include <string>
#include <string_view>
#include <vector>

namespace elg_tests {

class Wiped {
public:
    Wiped() {
        current() = this;
        elg::detail::set_wipe_observer(&record);
    }
    ~Wiped() {
        elg::detail::set_wipe_observer(nullptr);
        current() = nullptr;
    }
    Wiped(const Wiped&) = delete;
    Wiped& operator=(const Wiped&) = delete;
    Wiped(Wiped&&) = delete;
    Wiped& operator=(Wiped&&) = delete;

    // What was overwritten, in order: the field's text and the copies of it, each as it was.
    std::vector<std::string> seen;

    [[nodiscard]] bool has(const std::string& text) const { return count(text) > 0; }
    // How many times `text` was overwritten, as the field's text or as a copy of it.
    [[nodiscard]] std::ptrdiff_t count(const std::string& text) const { return std::ranges::count(seen, text); }

private:
    static Wiped*& current() {
        static Wiped* wiped = nullptr;
        return wiped;
    }
    static void record(std::string_view overwritten) {
        if (current()) {
            current()->seen.emplace_back(overwritten);
        }
    }
};

} // namespace elg_tests

#endif // ELG_TESTS_WIPE_OBSERVER_H
