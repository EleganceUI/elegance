#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
# If a copy of the MPL was not distributed with this file, You can obtain one at
# https://mozilla.org/MPL/2.0/.

# Checks that the static library, built with the option ELG_INSPECTOR off, has no function or datum of the inspector
# (ELGSPEC-0044.R1): none of its window (Inspector), its views (InspectorView), or what only they use. It lists the
# library's symbols with nm and fails if one has the name of the inspector's, or if nm lists none (a check that sees
# nothing passes anything).
#
#   python3 tools/inspector-symbols-check.py <nm> <path of libelegance.a>
#
# The names are those declared in src/app/inspector.h, which only the inspector's window and the app's handling of
# its keys and pointer use.

import re
import subprocess
import sys

# C++ names, as `nm --demangle` prints them: the class, and the functions of src/app/inspector.h.
INSPECTOR_NAMES = (
    "elg::detail::Inspector",
    "elg::detail::InspectorView",
    "elg::detail::InspectRow",
    "elg::detail::FrameStats",
    "elg::detail::inspect_tree",
    "elg::detail::count_frame",
    "elg::detail::reveal_in_inspector",
    "elg::detail::paint_inspector_overlay",
)
NAME = re.compile("|".join(re.escape(name) + r"\b" for name in INSPECTOR_NAMES))
# What a library has when it has symbols at all.
SOME_SYMBOL = "elg::App::run"


def main():
    if len(sys.argv) != 3:
        print("usage: python3 tools/inspector-symbols-check.py <nm> <libelegance.a>")
        return 2
    nm, library = sys.argv[1:]
    run = subprocess.run([nm, "--demangle", "--defined-only", library], capture_output=True, text=True, check=False)
    if run.returncode != 0:
        print(f"{library}: {nm} failed: {run.stderr.strip()[:300]}")
        return 1
    symbols = run.stdout
    if SOME_SYMBOL not in symbols:
        print(f"{library}: nm lists no {SOME_SYMBOL}, so it shows nothing about the library")
        return 1
    found = sorted({line.split(maxsplit=2)[-1] for line in symbols.splitlines() if NAME.search(line)})
    for symbol in found[:20]:
        print(f"{library}: the inspector's symbol {symbol}")
    if found:
        print(f"{library}: {len(found)} symbols of the inspector in a library built without it")
        return 1
    print(f"{library}: no symbol of the inspector")
    return 0


if __name__ == "__main__":
    sys.exit(main())
