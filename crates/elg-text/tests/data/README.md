# Test fonts

`NotoSans-Regular-golden.ttf` and `NotoSans-Bold-golden.ttf` are subsets of Noto Sans 2.015 covering
U+0020-007E, U+00A0, U+2013, U+2014, U+2022 and U+2026, with `kern` and `liga`. They are licensed under the
SIL Open Font License 1.1 (`OFL.txt`) and are copied unchanged from the original Elegance repository, so
the tests do not depend on fonts installed on the machine.

`Primary.ttf`, `Fallback.ttf` and `Colour.ttf` are made by `make_test_fonts.py` and are not from anywhere
else: they draw a few characters as squares, and `Colour.ttf` has COLR/CPAL layers (a face of two layers, a
heart of two with one in the colour of the text). They test glyph fallback and colour glyphs; run the script
to make them again.
