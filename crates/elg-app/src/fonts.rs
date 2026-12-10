//! The fonts an app is given when it brings none: the system font, read from the files the system
//! has it in.

use elg_core::log_warning;
use elg_platform::{system_font_file, warn_no_system_font};
use elg_text::{FontDescription, FontLibrary, Weight};
use elg_ui::Fonts;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// The family the faces of the system font are registered as.
const SYSTEM_FAMILY: &str = "System";

/// The weights that get a face of their own; the nearest of them draws the weights between.
const WEIGHTS: [u16; 5] = [300, 400, 500, 600, 700];

/// The system font at each weight, and the fonts of the icon sets. None where the system has no
/// font that can be read.
pub(crate) fn system_fonts() -> Option<Fonts> {
    let mut library = FontLibrary::new();
    let mut read: HashMap<PathBuf, Arc<[u8]>> = HashMap::new();

    for weight in WEIGHTS {
        let Some(path) = system_font_file(weight, false) else {
            continue;
        };
        let data = match read.get(&path) {
            Some(data) => data.clone(),
            None => match std::fs::read(&path) {
                Ok(bytes) => {
                    let data: Arc<[u8]> = bytes.into();

                    read.insert(path.clone(), data.clone());

                    data
                }
                Err(error) => {
                    log_warning(&format!(
                        "the font {} cannot be read: {error}",
                        path.display()
                    ));

                    continue;
                }
            },
        };
        let description = FontDescription {
            family: SYSTEM_FAMILY.to_owned(),
            weight: Weight(weight),
            italic: false,
        };

        if let Err(error) = library.register(data, 0, description) {
            log_warning(&error.to_string());
        }
    }

    if library.is_empty() {
        warn_no_system_font();

        return None;
    }

    Some(Fonts::with_icons(library, SYSTEM_FAMILY))
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_ui::Font;

    #[test]
    fn the_system_font_has_a_face_for_text_where_the_system_has_one() {
        let Some(file) = system_font_file(400, false) else {
            return;
        };

        assert!(file.is_file());

        let fonts = system_fonts().expect("a system with a font file has fonts");
        let body = fonts.resolve(&Font::body());
        let bold = fonts.resolve(&Font::headline());

        assert!(body.is_some() && bold.is_some());
    }
}
