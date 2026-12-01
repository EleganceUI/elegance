// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "app/run_state.h"

#include <atomic>

namespace elg::detail {

namespace {

std::atomic<RunKind> g_run{RunKind::none};

} // namespace

bool try_begin_run(RunKind kind) noexcept {
    RunKind expected = RunKind::none;
    return g_run.compare_exchange_strong(expected, kind);
}

void end_run() noexcept {
    g_run = RunKind::none;
}

RunKind current_run() noexcept {
    return g_run.load();
}

} // namespace elg::detail
