# Font of the golden tests

`NotoSans-Regular-golden.ttf` and `NotoSans-Bold-golden.ttf` are subsets of Noto Sans (version 2.015), made so that
the text of the reference drawings is set in the same font on every machine. They are licensed under the SIL Open Font
License 1.1 (`OFL.txt`); the copyright line of that license names no Reserved Font Name.

Source: https://github.com/google/fonts/blob/main/ofl/notosans/NotoSans%5Bwdth%2Cwght%5D.ttf (the variable font,
downloaded on 2026-12-01), license https://github.com/google/fonts/blob/main/ofl/notosans/OFL.txt.

Rebuilding them (fontTools in a virtual environment):

```
fonttools varLib.instancer NotoSans[wdth,wght].ttf wght=400 wdth=100 -o NotoSans-Regular-static.ttf
fonttools varLib.instancer NotoSans[wdth,wght].ttf wght=700 wdth=100 -o NotoSans-Bold-static.ttf
pyftsubset NotoSans-Regular-static.ttf --unicodes=U+0020-007E,U+00A0,U+2013,U+2014,U+2022,U+2026 \
    --layout-features='kern,liga' --no-hinting --desubroutinize --output-file=NotoSans-Regular-golden.ttf
pyftsubset NotoSans-Bold-static.ttf --unicodes=U+0020-007E,U+00A0,U+2013,U+2014,U+2022,U+2026 \
    --layout-features='kern,liga' --no-hinting --desubroutinize --output-file=NotoSans-Bold-golden.ttf
```

Glyphs outside that range come from the system's fallback fonts, so the scenes only use text in it.

`reference/` holds the recorded drawings. Record them again by running the tests with `ELG_GOLDEN_RECORD` set.
