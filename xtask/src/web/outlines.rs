//! The complete Latin fonts that a page fetches: the program has them without their outlines, and
//! `fonts/` beside the page has the files they came from, named with a hash of their content
//! (`Inter.0123456789.ttf`) and kept for a year, as `gpu/` and `webgl/` are: no other rule of the headers
//! covers them. The program is told the names when it is
//! built (the variable `ELG_FONT_OUTLINES`), and the page starts the fetch of the upright Inter itself,
//! while the program loads.

use super::dist;
use std::fs;
use std::path::{Path, PathBuf};

/// The folder of the page that has the complete fonts.
pub const FONTS: &str = "fonts";

/// Where the fonts of the program are.
const FOLDER: &str = "crates/elg-ui/assets/fonts";

/// The files, by the name they have in the folder above: the stem and whether the page asks for
/// the font before the program has started (the font that nearly every text uses).
const FILES: [(&str, bool); 3] = [
    ("Inter", true),
    ("InterItalic", false),
    ("JetBrainsMono", false),
];

/// A complete font file and the name it has beside the page.
pub struct Outline {
    pub file: String,
    pub name: String,
    from: PathBuf,
    preload: bool,
}

/// The three files with their names, or `None` when one cannot be read.
pub fn outlines() -> Option<Vec<Outline>> {
    outlines_in(Path::new(FOLDER))
}

fn outlines_in(folder: &Path) -> Option<Vec<Outline>> {
    FILES
        .iter()
        .map(|(stem, preload)| {
            let from = folder.join(format!("{stem}.ttf"));
            let content = fs::read(&from).ok()?;

            Some(Outline {
                file: format!("{stem}.ttf"),
                name: dist::hashed_name(stem, ".ttf", &content),
                from,
                preload: *preload,
            })
        })
        .collect()
}

/// The value of `ELG_FONT_OUTLINES`: `Inter.ttf=Inter.0123456789.ttf;...`.
pub fn environment(outlines: &[Outline]) -> String {
    outlines
        .iter()
        .map(|outline| format!("{}={FONTS}/{}", outline.file, outline.name))
        .collect::<Vec<_>>()
        .join(";")
}

/// Puts the files in `folder/fonts/`, and gives their paths from the folder.
pub fn copy(folder: &Path, outlines: &[Outline]) -> Option<Vec<String>> {
    let to = folder.join(FONTS);

    fs::create_dir_all(&to).ok()?;

    outlines
        .iter()
        .map(|outline| {
            fs::copy(&outline.from, to.join(&outline.name)).ok()?;

            Some(format!("{FONTS}/{}", outline.name))
        })
        .collect()
}

/// The paths of the files that the page asks for at once.
pub fn preloaded(outlines: &[Outline]) -> Vec<String> {
    outlines
        .iter()
        .filter(|outline| outline.preload)
        .map(|outline| format!("{FONTS}/{}", outline.name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_are_named_by_their_content_and_the_program_is_told_the_names() {
        let folder = std::env::temp_dir().join(format!("elg-outlines-{}", std::process::id()));

        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();

        for (stem, _) in FILES {
            fs::write(folder.join(format!("{stem}.ttf")), stem.as_bytes()).unwrap();
        }

        let found = outlines_in(&folder).expect("the files");
        let names = environment(&found);

        assert_eq!(found.len(), 3);
        assert!(names.starts_with("Inter.ttf=fonts/Inter."), "{names}");
        assert!(
            names.contains(";InterItalic.ttf=fonts/InterItalic."),
            "{names}"
        );
        assert!(names.ends_with(".ttf") && names.split(';').count() == 3);

        // Only the upright Inter is asked for before the program starts.
        let wanted = preloaded(&found);

        assert_eq!(wanted.len(), 1);
        assert!(
            wanted[0].starts_with("fonts/Inter.")
                && wanted[0].len() == "fonts/Inter.0123456789.ttf".len()
        );

        // A file that changes has another name.
        fs::write(folder.join("Inter.ttf"), b"changed").unwrap();

        assert_ne!(environment(&outlines_in(&folder).unwrap()), names);

        let copied = copy(&folder, &found).expect("a copy");

        assert!(folder.join(&copied[0]).is_file());

        let _ = fs::remove_dir_all(&folder);
    }
}
