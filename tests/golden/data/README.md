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

`reference/` holds the recorded dumps. Record them again by running the tests with `ELG_GOLDEN_RECORD` set.

## The drawings

`reference/` holds the display lists as text (one file for each scene and color scheme, `<scene>.<scheme>.txt`) and
`images/` the pictures the GPU draws of the same scenes (`<scene>.<scheme>.png`).

- The pictures are the drawings of one rasterizer: Mesa's lavapipe, in the Linux GPU job (`golden images` step of
  `.github/workflows/linux.yml`, which runs the golden tests with `ELG_GOLDEN_PIXELS` set). Another rasterizer (SwiftShader,
  for one) draws a few pixels differently, more than the tolerance allows, so never commit an image that was drawn anywhere
  else. The job prints the version of Mesa (`dpkg-query` in the step) and, when it ends, how close the images came to
  the tolerance (`golden images: ...` on the standard error); a run of the same pictures on a newer Mesa may differ.
- To record the picture of a scene again, delete its PNG files, push, and copy only the PNG files that the step uploads (the
  artifact `golden-actual-linux-<runner>`, which holds the drawings that differ or have no image) into `images/`.
- `ELG_GOLDEN_RECORD` writes the dumps in `reference/` only.
- The caption buttons are drawn from another font on Windows, so Windows has dumps of its own for them
  (`window_controls.caption.windows*`), made from the dumps in the artifact `golden-actual-windows`
  (`ELG_GOLDEN_ACTUAL_DIR`, in the Windows workflow). They have no images.
- Without `ELG_GOLDEN_PIXELS` only the dumps are compared; with it, a GPU that draws is needed.
