//! What a font file says of itself: its family, whether it is slanted, and the weights it can be
//! drawn at. An app that brings a font needs to say nothing more than where it is.

use elg_core::Error;

/// The weights that a variable font gets an entry for, where its axis has them: each is a face of
/// the library over the same data.
const WEIGHT_STEPS: [u16; 9] = [100, 200, 300, 400, 500, 600, 700, 800, 900];

/// How many entries a font can have, which is how many a font to be fetched is given room for.
pub const MOST_WEIGHTS: usize = WEIGHT_STEPS.len();

/// A font file as the library registers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFace {
    /// The family name of the font (the typographic one where it has one).
    pub family: String,
    /// Whether the font is slanted.
    pub italic: bool,
    /// The weights to register it for: the one it is, or for a font with a weight axis each hundred
    /// that the axis has.
    pub weights: Vec<u16>,
}

/// Reads what the font at `index` of `data` says of itself. An error when it is not a font or has
/// no family name.
pub fn describe_font(data: &[u8], index: u32) -> Result<FontFace, Error> {
    // The files that web fonts come in, which this does not read: say so, and not "not a font".
    if matches!(data.get(..4), Some(b"wOFF" | b"wOF2")) {
        return Err(Error::resource(
            "the font is a WOFF or WOFF2 file, which cannot be read: give a TrueType or OpenType file (.ttf, .otf)",
        ));
    }

    let face = ttf_parser::Face::parse(data, index)
        .map_err(|e| Error::resource(format!("the font data cannot be read: {e}")))?;

    let family = name_of(&face, ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
        .or_else(|| name_of(&face, ttf_parser::name_id::FAMILY))
        .ok_or_else(|| Error::resource("the font has no family name"))?;
    let italic = face.is_italic() || face.is_oblique();
    let weights = match face
        .variation_axes()
        .into_iter()
        .find(|axis| axis.tag == ttf_parser::Tag::from_bytes(b"wght"))
    {
        Some(axis) => weights_of_axis(axis.min_value, axis.max_value, axis.def_value),
        None => vec![face.weight().to_number()],
    };

    Ok(FontFace {
        family,
        italic,
        weights,
    })
}

fn name_of(face: &ttf_parser::Face<'_>, id: u16) -> Option<String> {
    face.names()
        .into_iter()
        .filter(|name| name.name_id == id && name.is_unicode())
        .find_map(|name| name.to_string())
        .filter(|name| !name.is_empty())
}

/// The hundreds that the axis has, or its default held to the axis when it has none.
fn weights_of_axis(min: f32, max: f32, default: f32) -> Vec<u16> {
    let steps: Vec<u16> = WEIGHT_STEPS
        .into_iter()
        .filter(|weight| (min..=max).contains(&f32::from(*weight)))
        .collect();

    if steps.is_empty() {
        vec![default.clamp(min, max).round() as u16]
    } else {
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_axis_gives_each_hundred_it_has_and_its_default_where_it_has_none() {
        assert_eq!(weights_of_axis(100.0, 900.0, 400.0).len(), 9);
        assert_eq!(weights_of_axis(300.0, 600.0, 400.0), [300, 400, 500, 600]);
        assert_eq!(weights_of_axis(350.0, 450.0, 400.0), [400]);
        assert_eq!(weights_of_axis(410.0, 430.0, 400.0), [410]);
    }
}
