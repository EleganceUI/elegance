# Bundled fonts

Every app has Inter (upright and italic) and JetBrains Mono: they are what text falls back to for a
glyph its font has not, and for a font that has not come yet. They are under the SIL Open Font
License 1.1 (`LICENSE-Inter.txt`, `OFL-JetBrainsMono.txt`), and are variable fonts with a weight axis
(Inter 100 to 900, JetBrains Mono 100 to 800).

What is in the program (`Inter.ttf`, `InterItalic.ttf`, `JetBrainsMono.ttf`, 433 KB in all) is the
Latin part: Basic Latin, Latin-1 and Latin Extended-A, general punctuation, the euro sign, a few
arrows and mathematical signs. The rest is in `extended/` (Inter and JetBrains Mono, upright only:
Latin Extended-B, Greek, Cyrillic, Vietnamese, symbols), which is not in the program: on the web the
page fetches a file when the first text needs a glyph that the Latin fonts lack (`cargo xtask web`
puts them in `assets/fonts/` beside the page); on a desktop the system's fallback fonts cover those.

They are subsets of the releases Inter 4.1 (`InterVariable.ttf`, `InterVariable-Italic.ttf`) and
JetBrains Mono 2.304 (`JetBrainsMono[wght].ttf`), made with fonttools by `subset.sh`. The optical-size
axis of Inter is pinned to its default, 14, and the family names are set to "Inter" ("Regular",
"Italic"), "JetBrains Mono", "Inter Extended" and "JetBrains Mono Extended" (so that an extended font
is never taken for a font of the Latin family).
