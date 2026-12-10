//! Colour glyphs: glyphs that a font draws as layers of flat colours (the COLR and CPAL tables).
//!
//! Each layer is the outline of a glyph of the font and a colour, drawn from the bottom up, so a
//! colour glyph is drawn as the glyph runs of its layers. What is read here is the layers of solid
//! colours: version 0 of the table, and what version 1 has in the same form. Gradients, transforms
//! and compositing of version 1 are not drawn, and a glyph that has them is not taken for a colour
//! glyph: the font does not draw that character.

use crate::{FontId, FontLibrary};
use ttf_parser::colr::{ClipBox, CompositeMode, Paint, Painter};
use ttf_parser::{GlyphId, RgbaColor, Transform};

/// One layer of a colour glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColourLayer {
    /// The glyph whose outline the layer fills.
    pub glyph: u32,
    /// The colour as red, green, blue and alpha, or `None` for the colour of the text.
    pub color: Option<[u8; 4]>,
}

/// What stands for the colour of the text while a glyph is painted: a palette cannot hold it, since
/// the layers that take the text colour are told apart from the ones that hold a colour of their
/// own by it.
const TEXT_COLOUR: RgbaColor = RgbaColor {
    red: 1,
    green: 2,
    blue: 3,
    alpha: 4,
};

#[derive(Default)]
struct Layers {
    layers: Vec<ColourLayer>,
    outline: Option<GlyphId>,
    clipped: bool,
    /// Whether something was painted that is not a flat colour fill of an outline.
    unsupported: bool,
}

impl<'a> Painter<'a> for Layers {
    fn outline_glyph(&mut self, glyph_id: GlyphId) {
        self.outline = Some(glyph_id);
    }

    fn paint(&mut self, paint: Paint<'a>) {
        let (Paint::Solid(color), Some(glyph)) = (paint, self.outline) else {
            self.unsupported = true;

            return;
        };

        let color =
            (color != TEXT_COLOUR).then_some([color.red, color.green, color.blue, color.alpha]);

        self.layers.push(ColourLayer {
            glyph: u32::from(glyph.0),
            color,
        });
    }

    // A clip of the outline that is painted next is the same as painting the outline.
    fn push_clip(&mut self) {
        if self.clipped {
            self.unsupported = true;
        }

        self.clipped = true;
    }

    fn pop_clip(&mut self) {
        self.clipped = false;
    }

    fn push_clip_box(&mut self, _: ClipBox) {}

    fn push_layer(&mut self, _: CompositeMode) {
        self.unsupported = true;
    }

    fn pop_layer(&mut self) {}

    fn push_transform(&mut self, _: Transform) {
        self.unsupported = true;
    }

    fn pop_transform(&mut self) {}
}

impl FontLibrary {
    /// The layers that draw `glyph` of `font` in colour, bottom first, or `None` when it is not a
    /// colour glyph or has more than layers of flat colour.
    pub fn colour_layers(&self, font: FontId, glyph: u32) -> Option<Vec<ColourLayer>> {
        let entry = self.fonts.get(font.0 as usize)?;
        let loaded = entry.loaded()?;

        if !loaded.has_colour {
            return None;
        }

        let face = ttf_parser::Face::parse(&loaded.data, entry.index).ok()?;
        let id = GlyphId(u16::try_from(glyph).ok()?);
        let mut painter = Layers::default();

        face.paint_color_glyph(id, 0, TEXT_COLOUR, &mut painter)?;

        (!painter.unsupported && !painter.layers.is_empty()).then_some(painter.layers)
    }
}
