// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_APP_RUN_STATE_H
#define ELG_APP_RUN_STATE_H

namespace elg::detail {

// What the process runs: an App (App::run), or the embedded UIs of a host (ELGSPEC-0038.R2). The two exclude each
// other, and each of them runs once at a time, so the UI thread can't change while one does.
enum class RunKind { none, app, embedded };

// Starts a run of `kind` and returns true, or returns false when the process runs one already. Any thread.
bool try_begin_run(RunKind kind) noexcept;
// Ends the run that try_begin_run() started.
void end_run() noexcept;
// What runs now.
RunKind current_run() noexcept;

} // namespace elg::detail

#endif // ELG_APP_RUN_STATE_H
