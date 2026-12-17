#!/bin/bash
# Makes the fonts of `metrics/` from the bundled ones (see README.md). Needs fonttools (`pip install fonttools`).
#   metrics.sh IN OUT
# The same file without its outlines: `glyf`, `loca` and `gvar` are removed, nothing else, so the glyphs,
# their order, the character map, the advances (`hmtx`, `HVAR`) and the tables of shaping stay as they are.
# Run it for each of Inter.ttf, InterItalic.ttf and JetBrainsMono.ttf when one of them is made again;
# a test of `text/bundled.rs` fails when a metrics file does not shape as the font it was made from.
python3 - "$1" "$2" <<'PY'
import sys
from fontTools.ttLib import TTFont

font = TTFont(sys.argv[1])
for table in ("glyf", "loca", "gvar"):
    if table in font:
        del font[table]
font.save(sys.argv[2])
PY
