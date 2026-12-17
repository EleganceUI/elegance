# Test fonts

`NotoSans-Regular-golden.ttf` and `NotoSans-Bold-golden.ttf` are subsets of Noto Sans 2.015 covering
U+0020-007E, U+00A0, U+2013, U+2014, U+2022 and U+2026, with `kern` and `liga`. They are licensed under the
SIL Open Font License 1.1 (`OFL.txt`) and are copied unchanged from the original Elegance repository, so
the tests do not depend on fonts installed on the machine.

`Primary.ttf`, `Fallback.ttf`, `Colour.ttf`, `Colour1.ttf`, `Bitmap.ttf`, `Bitmaps.ttf`, `Variable.ttf` and `VariableManyTuples.ttf` are made by `make_test_fonts.py` and are not from anywhere
else: they draw a few characters as squares, and `Colour.ttf` has COLR/CPAL layers (a face of two layers, a
heart of two with one in the colour of the text). They test glyph fallback and colour glyphs; run the script
to make them again.
`Variable.ttf` has a weight axis (100 to 900, 400 by default) that makes the square of `a` 200, 300 or 500 units wide.
`VariableManyTuples.ttf` is `Variable.ttf` with 40 tuple variation tables in the data of `a` (the 38 that are added change nothing): `ttf-parser` reads a glyph with more than 32 only with its `gvar-alloc` feature.
`Colour1.ttf` has COLR version 1: a glyph for each kind of paint (alpha, the colour of the text, a moved fill, linear, radial and sweep gradients, a list of layers).
`Bitmap.ttf` has an `sbix` picture (16 by 8 pixels, red then blue) for U+1F600; `Bitmaps.ttf` has 300 glyphs of pictures, for the limit on what is kept of them.

`Slanted.ttf` is `NotoSans-Regular-golden.ttf` with its names changed to "Test Slanted" and its OS/2 weight class set to 300, and marked italic (post `italicAngle`, OS/2 `fsSelection`, head `macStyle`), made with fonttools. It tests that a font says what it is: family, slant, weight.

`NotoSans-Regular-metrics.ttf` is `NotoSans-Regular-golden.ttf` without its outlines (the tables `glyf` and `loca` are removed, nothing else), made with fonttools (`TTFont(...)`, `del font["glyf"]`, `del font["loca"]`, `save`). It is a font that is registered before its outlines are there (`register_described_without_outlines`): it has the same glyphs, advances and shaping tables as the file it was made from.
