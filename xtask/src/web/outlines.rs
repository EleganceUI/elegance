//! The complete Latin fonts that a page fetches: the program has them without their outlines, and
//! `fonts/` beside the page has the files they came from, named with a hash of their content
//! (`Inter.0123456789.ttf`) and kept for a year, as `gpu/` and `webgl/` are: no other rule of the headers
//! covers them. The program is told the names when it is built (the variable `ELG_FONT_OUTLINES`). The page
//! starts the fetch of the fonts that its example asks for (`early-fonts`; all three without the key) while the
//! program loads, so that no text in them waits for the network; the program fetches the others when it starts.

use super::dist;
use std::fs;
use std::path::{Path, PathBuf};

/// The folder of the page that has the complete fonts.
pub const FONTS: &str = "fonts";

/// Where the fonts of the program are.
const FOLDER: &str = "crates/elg-ui/assets/fonts";

/// The files, by the stem of the name they have in the folder above. A font that the page fetches before the
/// program has started has its text laid out and drawn in the first frame, at the price of its bytes on the link
/// that the program downloads on (italic and mono together are about 124 KB gzipped).
const FILES: [&str; 3] = ["Inter", "InterItalic", "JetBrainsMono"];

/// A complete font file and the name it has beside the page.
pub struct Outline {
    pub file: String,
    pub name: String,
    from: PathBuf,
}

/// The three files with their names, or `None` when one cannot be read.
pub fn outlines() -> Option<Vec<Outline>> {
    outlines_in(Path::new(FOLDER))
}

fn outlines_in(folder: &Path) -> Option<Vec<Outline>> {
    FILES
        .iter()
        .map(|stem| {
            let from = folder.join(format!("{stem}.ttf"));
            let content = fs::read(&from).ok()?;

            Some(Outline {
                file: format!("{stem}.ttf"),
                name: dist::hashed_name(stem, ".ttf", &content),
                from,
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

/// The paths of the files that the page fetches at once: those of the fonts `named` (by the stem of the file,
/// `Inter`), or all of them when the example has no `early-fonts` key (an empty list names none). A name that is
/// not one of the fonts is said, and ignored.
pub fn early(outlines: &[Outline], named: Option<&[String]>) -> Vec<String> {
    if let Some(named) = named {
        for name in named.iter().filter(|name| !FILES.contains(&name.as_str())) {
            eprintln!("xtask: `early-fonts` names {name}, which is not one of {FILES:?}");
        }
    }

    outlines
        .iter()
        .filter(|outline| {
            named.is_none_or(|named| {
                named
                    .iter()
                    .any(|name| format!("{name}.ttf") == outline.file)
            })
        })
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

        for stem in FILES {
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

        // The page fetches all three before the program starts.
        let wanted = early(&found, None);

        assert_eq!(wanted.len(), 3);
        assert!(
            wanted
                .iter()
                .all(|path| path.starts_with("fonts/") && path.ends_with(".ttf"))
        );
        assert!(wanted[1].starts_with("fonts/InterItalic."));

        // An example can name the ones it wants at once: the page of the counter has the upright Inter only.
        let upright = early(&found, Some(&["Inter".to_owned()]));

        assert_eq!(upright.len(), 1);
        assert!(upright[0].starts_with("fonts/Inter."));
        assert!(early(&found, Some(&[])).is_empty());

        // A file that changes has another name.
        fs::write(folder.join("Inter.ttf"), b"changed").unwrap();

        assert_ne!(environment(&outlines_in(&folder).unwrap()), names);

        let copied = copy(&folder, &found).expect("a copy");

        assert!(folder.join(&copied[0]).is_file());

        let _ = fs::remove_dir_all(&folder);
    }
}
