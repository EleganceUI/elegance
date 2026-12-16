# Bundled fonts

`Inter.ttf` and `JetBrainsMono.ttf` are in every app: they are the fonts that text falls back to for a
glyph its font has not, and for a font that has not come yet. Both are under the SIL Open Font
License 1.1 (`LICENSE-Inter.txt`, `OFL-JetBrainsMono.txt`) and are variable fonts with a weight axis
(Inter 100 to 900, JetBrains Mono 100 to 800).

They are subsets of the releases Inter 4.1 (`InterVariable.ttf`) and JetBrains Mono 2.304
(`JetBrainsMono[wght].ttf`), made with fonttools:

1. Inter: the optical-size axis is pinned to its default, 14 (`fonttools varLib.instancer
   InterVariable.ttf opsz=14`), and the family and style names are set to "Inter" and "Regular".
2. `subset.sh IN OUT` keeps Basic Latin, Latin-1, Latin Extended, Greek, Cyrillic, general
   punctuation, currency, arrows, mathematical and technical symbols, geometric shapes and a few
   dingbats, the features that text uses (kerning, ligatures, contextual alternates, case, tabular
   figures, slashed zero), and the weight axis; hinting is dropped.

The italic of Inter is not bundled: an italic is drawn upright until a font with one is loaded.
