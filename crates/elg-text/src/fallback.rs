//! Glyph fallback: drawing, from other fonts, what the font of a text has no glyph for.
//!
//! The text is shaped in its own font first. The characters whose glyphs are missing, and the ones
//! that ask to be emoji where the font cannot draw colour, are shaped again in the first font of
//! the chain that has them, and their glyphs replace the first ones.

use crate::FontLibrary;
use crate::emoji::{is_joiner, wants_emoji};
use crate::font::FontId;
use crate::shape::{ShapedGlyph, ShapedRun};
use std::ops::Range;

/// The fonts that draw what a text's own font cannot, and what is known of who draws what.
#[derive(Default)]
pub(crate) struct Fallbacks {
    /// Fonts tried in order for any character.
    pub(crate) chain: Vec<FontId>,
    /// Fonts the app asked to have tried first for emoji.
    pub(crate) emoji: Vec<FontId>,
    /// Fonts that never fall back: their glyphs are icons, not text.
    pub(crate) icons: Vec<FontId>,
    /// The font for a character and whether it is wanted as emoji, once it was looked for.
    pub(crate) found: std::sync::Mutex<std::collections::HashMap<(char, bool), Option<FontId>>>,
}

impl FontLibrary {
    /// Adds a font to the chain tried, after the ones before it, for characters that the font of a
    /// text does not have.
    pub fn add_fallback(&mut self, font: FontId) {
        self.fallbacks.chain.push(font);
        self.forget_found();
    }

    /// Adds a font to try before the chain for emoji.
    pub fn add_emoji_font(&mut self, font: FontId) {
        self.fallbacks.emoji.push(font);
        self.forget_found();
    }

    /// Says that the glyphs of `font` are icons: text in it never falls back to another font.
    pub fn mark_icon_font(&mut self, font: FontId) {
        self.fallbacks.icons.push(font);
    }

    fn forget_found(&mut self) {
        if let Ok(mut found) = self.fallbacks.found.lock() {
            found.clear();
        }
    }

    /// Shapes `text` in `font`, and the characters it has no glyph for in the fonts that were added
    /// as fallbacks. Each glyph says the font it is from.
    pub fn shape_with_fallback(&self, font: FontId, text: &str, size: f32) -> Option<ShapedRun> {
        let mut run = self.shape(font, text, size)?;
        let has_chain = !self.fallbacks.chain.is_empty() || !self.fallbacks.emoji.is_empty();

        if !has_chain || self.fallbacks.icons.contains(&font) {
            return Some(run);
        }

        let ranges = self.replaced_ranges(font, text, &run.glyphs);

        if ranges.is_empty() {
            return Some(run);
        }

        run.glyphs = self.spliced(text, size, &run.glyphs, &ranges);

        Some(run)
    }

    /// The byte ranges of the text to shape again: where a glyph is missing, and where a character
    /// asks to be emoji that the font cannot draw in colour.
    fn replaced_ranges(
        &self,
        font: FontId,
        text: &str,
        glyphs: &[ShapedGlyph],
    ) -> Vec<Range<usize>> {
        let colour = self.has_color_glyphs(font);
        let mut starts: Vec<usize> = glyphs.iter().map(|g| g.cluster).collect();

        starts.sort_unstable();
        starts.dedup();

        let mut ranges: Vec<Range<usize>> = Vec::new();

        for (position, &start) in starts.iter().enumerate() {
            let end = starts.get(position + 1).copied().unwrap_or(text.len());
            let missing = glyphs.iter().any(|g| g.cluster == start && g.glyph == 0);
            let emoji = !colour && self.asks_for_colour(text, start);

            if !missing && !emoji {
                continue;
            }

            match ranges.last_mut() {
                Some(last) if last.end == start => last.end = end,
                _ => ranges.push(start..end),
            }
        }

        ranges
    }

    /// Whether the character at `at` is to be drawn as emoji and a font of the chain draws it in
    /// colour, so that a plain glyph of the text's own font is worth replacing.
    fn asks_for_colour(&self, text: &str, at: usize) -> bool {
        let mut chars = text[at..].chars();
        let (Some(c), next) = (chars.next(), chars.next()) else {
            return false;
        };

        wants_emoji(c, next)
            && self
                .font_for(c, true)
                .is_some_and(|found| self.has_color_glyphs(found))
    }

    /// The glyphs with those of each range of the text taken from fallback fonts.
    fn spliced(
        &self,
        text: &str,
        size: f32,
        glyphs: &[ShapedGlyph],
        ranges: &[Range<usize>],
    ) -> Vec<ShapedGlyph> {
        let mut out = Vec::with_capacity(glyphs.len());
        let mut done: Vec<bool> = vec![false; ranges.len()];

        for glyph in glyphs {
            let Some(index) = ranges.iter().position(|r| r.contains(&glyph.cluster)) else {
                out.push(*glyph);

                continue;
            };

            if done[index] {
                continue;
            }

            done[index] = true;

            let range = &ranges[index];
            let descending = glyphs
                .iter()
                .filter(|g| range.contains(&g.cluster))
                .map(|g| g.cluster)
                .next_back()
                .is_some_and(|last| last < glyph.cluster);

            out.extend(self.replacement(text, size, range, glyph, descending));
        }

        out
    }

    /// The glyphs for the text in `range`: from the fallback font of each character, and the first
    /// glyph the text's own font gave for a character that no font has.
    fn replacement(
        &self,
        text: &str,
        size: f32,
        range: &Range<usize>,
        first: &ShapedGlyph,
        descending: bool,
    ) -> Vec<ShapedGlyph> {
        let pieces = self.pieces(text, range);
        let mut glyphs = Vec::new();

        for (font, bytes) in pieces {
            let piece_text = &text[bytes.clone()];

            match font {
                Some(font) => {
                    let Some(shaped) = self.shape(font, piece_text, size) else {
                        continue;
                    };

                    glyphs.extend(shaped.glyphs.into_iter().map(|mut g| {
                        g.cluster += bytes.start;

                        g
                    }));
                }
                None => glyphs.extend(self.unknown(piece_text, bytes.start, first)),
            }
        }

        if descending {
            glyphs.reverse();
        }

        glyphs
    }

    /// The text of `range` split into pieces by the font that draws them: `None` for characters
    /// that no font has. A joiner stays with the character before it, and is dropped when it is
    /// the first of the range and has no font.
    fn pieces(&self, text: &str, range: &Range<usize>) -> Vec<(Option<FontId>, Range<usize>)> {
        let mut pieces: Vec<(Option<FontId>, Range<usize>)> = Vec::new();
        let mut chars = text[range.clone()].char_indices().peekable();

        while let Some((offset, c)) = chars.next() {
            let at = range.start + offset;
            let next = chars.peek().map(|&(_, next)| next);
            let end = at + c.len_utf8();

            if is_joiner(c)
                && let Some(last) = pieces.last_mut()
            {
                last.1.end = end;

                continue;
            }

            let font = self.font_for_shaping(c, next);

            match pieces.last_mut() {
                Some(last) if last.0 == font => last.1.end = end,
                _ => pieces.push((font, at..end)),
            }
        }

        pieces
            .retain(|(font, bytes)| font.is_some() || !text[bytes.clone()].chars().all(is_joiner));

        pieces
    }

    fn font_for_shaping(&self, c: char, next: Option<char>) -> Option<FontId> {
        self.font_for(c, wants_emoji(c, next))
    }

    /// The glyphs that the text's own font made for the characters of a piece no font has: its
    /// glyph 0 for each, which draws as that font's missing glyph.
    fn unknown(&self, piece: &str, start: usize, first: &ShapedGlyph) -> Vec<ShapedGlyph> {
        piece
            .char_indices()
            .map(|(offset, _)| ShapedGlyph {
                cluster: start + offset,
                glyph: 0,
                ..*first
            })
            .collect()
    }

    /// The first font that draws `c`: for emoji, the emoji fonts and then the chain, one that draws
    /// it in colour before any that draws it plain. `None` when no font has it.
    pub(crate) fn font_for(&self, c: char, emoji: bool) -> Option<FontId> {
        if let Ok(found) = self.fallbacks.found.lock()
            && let Some(known) = found.get(&(c, emoji))
        {
            return *known;
        }

        let found = self.search(c, emoji);

        if let Ok(mut cache) = self.fallbacks.found.lock() {
            cache.insert((c, emoji), found);
        }

        found
    }

    fn search(&self, c: char, emoji: bool) -> Option<FontId> {
        let all = || {
            self.fallbacks
                .emoji
                .iter()
                .chain(&self.fallbacks.chain)
                .copied()
        };

        if emoji {
            let coloured = all().find(|&f| self.has_color_glyphs(f) && self.draws(f, c));

            if coloured.is_some() {
                return coloured;
            }
        }

        all().find(|&f| self.draws(f, c))
    }
}
