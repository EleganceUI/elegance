// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "core/secret.h"

#include "core/utf8.h"

#include <atomic>
#include <cstddef>

namespace elg::detail {

namespace {

std::atomic<WipeObserver> g_observer{nullptr};

} // namespace

void set_wipe_observer(WipeObserver observer) noexcept {
    g_observer.store(observer, std::memory_order_relaxed);
}

void wipe(std::string& text) noexcept {
    if (const WipeObserver observer = g_observer.load(std::memory_order_relaxed)) {
        observer(text);
    }
    // The characters past size() are inside the storage but not the string's: resizing to the capacity (which
    // allocates nothing) brings them in, without writing past what the string owns.
    text.resize(text.capacity());
    // Volatile writes: the compiler may not drop them, as it does a memset of memory that is freed next.
    volatile unsigned char* bytes = reinterpret_cast<volatile unsigned char*>(text.data());
    for (std::size_t i = 0; i < text.size(); ++i) {
        bytes[i] = 0;
    }
    std::atomic_signal_fence(std::memory_order_seq_cst);
    text.clear();
}

void make_valid_utf8_secret(std::string& text) {
    if (is_valid_utf8(text)) {
        return;
    }
    // Each malformed byte becomes three, so this storage is big enough: growing it would release the part built so
    // far as it is.
    std::string fixed;
    fixed.reserve(text.size() * 3);
    valid_utf8_into(text, fixed);
    wipe(text);
    text.assign(fixed); // copied, not moved: a string moved from keeps its characters
    wipe(fixed);
}

} // namespace elg::detail
