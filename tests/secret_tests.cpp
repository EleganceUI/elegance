// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Overwriting the memory of a secret (ELGSPEC-0043): what the wipe helpers do, seen through the observer that
// tests use, since memory that has been freed can't be read.

#include "core/secret.h"

#include <catch2/catch_test_macros.hpp>

#include <string>
#include <vector>

using namespace elg::detail;

namespace {

std::vector<std::string>* g_seen = nullptr;

void record(std::string_view overwritten) {
    if (g_seen) {
        g_seen->emplace_back(overwritten);
    }
}

// Collects what is wiped while it lives.
struct Observed {
    std::vector<std::string> seen;
    Observed() {
        g_seen = &seen;
        set_wipe_observer(&record);
    }
    ~Observed() {
        set_wipe_observer(nullptr);
        g_seen = nullptr;
    }
    Observed(const Observed&) = delete;
    Observed& operator=(const Observed&) = delete;
    Observed(Observed&&) = delete;
    Observed& operator=(Observed&&) = delete;
};

} // namespace

TEST_CASE("wiping a string empties it and shows the observer what it held", "[secret]") {
    const Observed observed;
    std::string short_text = "hunter2";
    std::string long_text(200, 'x');
    wipe(short_text);
    wipe(long_text);
    CHECK(short_text.empty());
    CHECK(long_text.empty());
    REQUIRE(observed.seen.size() == 2);
    CHECK(observed.seen[0] == "hunter2");
    CHECK(observed.seen[1] == std::string(200, 'x'));
}

TEST_CASE("a string can be used again after it was wiped", "[secret]") {
    std::string text(100, 'a');
    wipe(text);
    text += "again";
    CHECK(text == "again");
}

TEST_CASE("a guard wipes its string when it goes out of scope, if active", "[secret]") {
    const Observed observed;
    std::string kept = "kept";
    std::string wiped = "wiped";
    {
        const WipeAtExit keep(kept, false);
        const WipeAtExit wipe_it(wiped, true);
    }
    CHECK(kept == "kept");
    CHECK(wiped.empty());
    REQUIRE(observed.seen.size() == 1);
    CHECK(observed.seen[0] == "wiped");
}

TEST_CASE("malformed text is replaced and the text it replaced is wiped", "[secret]") {
    const Observed observed;
    std::string valid = "pass\xC3\xA9word";
    make_valid_utf8_secret(valid);
    CHECK(valid == "pass\xC3\xA9word");
    CHECK(observed.seen.empty()); // nothing was replaced, so nothing was wiped

    std::string bad = "ab\xFF" "cd";
    make_valid_utf8_secret(bad);
    CHECK(bad == "ab\xEF\xBF\xBD" "cd");
    REQUIRE(observed.seen.size() == 2);
    CHECK(observed.seen[0] == "ab\xFF" "cd"); // the original, before it was released
    CHECK(observed.seen[1].empty()); // the copy the new text was moved from: its storage, not its characters, was wiped
}
