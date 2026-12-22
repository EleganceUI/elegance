//! The fonts an app is given when it brings none: the system font, read from the files the system
//! has it in.

use elg_core::log_warning;
use elg_platform::{
    emoji_font_candidates, fallback_font_candidates, system_font_candidates, warn_no_system_font,
};
use elg_text::{FontDescription, FontLibrary, Weight};
use elg_ui::Fonts;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The family the faces of the system font are registered as.
const SYSTEM_FAMILY: &str = "System";

/// The weights that get a face of their own; the nearest of them draws the weights between.
const WEIGHTS: [u16; 4] = [300, 400, 600, 700];

/// The family the fonts that draw what the system font has no glyph for are registered as. Text is
/// never set in it by name: they are in the chain of fallbacks.
const FALLBACK_FAMILY: &str = "Fallback";

/// The system font at each weight where the system has one that can be read, its fallbacks, the
/// fonts of the icon sets and the bundled Inter and JetBrains Mono. Where the system has no font
/// the platform font is Inter.
pub(crate) fn platform_fonts() -> Fonts {
    let mut library = FontLibrary::new();

    register_faces(&mut library, |weight| system_font_candidates(weight, false));

    if library.is_empty() {
        warn_no_system_font();

        return Fonts::bundled(library, None);
    }

    register_italic_faces(&mut library, |weight| system_font_candidates(weight, true));

    register_fallbacks(&mut library, emoji_font_candidates(), true);
    register_fallbacks(&mut library, fallback_font_candidates(), false);

    Fonts::bundled(library, Some(SYSTEM_FAMILY))
}

/// Adds the fonts that exist among `candidates`, in order, as the fallbacks of the library, or as
/// its emoji fonts. Their files are not read until some text has a glyph that no font before them
/// has, since a file for the characters of several scripts is large.
fn register_fallbacks(library: &mut FontLibrary, candidates: Vec<PathBuf>, emoji: bool) {
    for path in candidates.into_iter().filter(|path| path.is_file()) {
        let description = FontDescription {
            family: FALLBACK_FAMILY.to_owned(),
            weight: Weight::REGULAR,
            italic: false,
        };

        let font = library.register_file(path, 0, description);

        if emoji {
            library.add_emoji_font(font);
        } else {
            library.add_fallback(font);
        }
    }
}

/// Registers a face for each weight: the first of its candidates that is a font that can be read.
/// The bytes of a file that is a face of several weights are shared.
fn register_faces(library: &mut FontLibrary, candidates: impl Fn(u16) -> Vec<PathBuf>) {
    let mut read: HashMap<PathBuf, Arc<[u8]>> = HashMap::new();

    for weight in WEIGHTS {
        for path in candidates(weight) {
            let Some(data) = read_font(&mut read, &path) else {
                continue;
            };
            let description = FontDescription {
                family: SYSTEM_FAMILY.to_owned(),
                weight: Weight(weight),
                italic: false,
            };

            match library.register(data, 0, description) {
                Ok(_) => break,
                Err(error) => log_warning(&format!("{}: {error}", path.display())),
            }
        }
    }
}

/// Lazily registers italic system faces for each weight from the first existing candidate file,
/// avoiding startup disk reads until italic text is actually laid out.
fn register_italic_faces(library: &mut FontLibrary, candidates: impl Fn(u16) -> Vec<PathBuf>) {
    for weight in WEIGHTS {
        if let Some(path) = candidates(weight).into_iter().find(|path| path.is_file()) {
            let description = FontDescription {
                family: SYSTEM_FAMILY.to_owned(),
                weight: Weight(weight),
                italic: true,
            };

            library.register_file(path, 0, description);
        }
    }
}

/// The bytes of the file, read once.
fn read_font(read: &mut HashMap<PathBuf, Arc<[u8]>>, path: &Path) -> Option<Arc<[u8]>> {
    if let Some(data) = read.get(path) {
        return Some(data.clone());
    }

    if !path.is_file() {
        return None;
    }

    match std::fs::read(path) {
        Ok(bytes) => {
            let data: Arc<[u8]> = bytes.into();

            read.insert(path.to_owned(), data.clone());

            Some(data)
        }
        Err(error) => {
            log_warning(&format!(
                "the font {} cannot be read: {error}",
                path.display()
            ));

            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_core::Os;
    use elg_platform::system_font_file;
    use elg_ui::Font;

    #[test]
    fn the_system_font_has_a_face_for_text_where_the_system_has_one() {
        let Some(file) = system_font_file(400, false) else {
            return;
        };

        assert!(file.is_file());

        let fonts = platform_fonts();
        let body = fonts.resolve(&Font::body());
        let bold = fonts.resolve(&Font::headline());

        assert!(body.is_some() && bold.is_some());

        // Where the system has a bold face of its own, it is another file; macOS has one variable
        // file for all the weights.
        if let Some(heavy) = system_font_file(700, false).filter(|_| Os::current() != Os::MacOs) {
            assert_ne!(
                heavy, file,
                "a bold face was asked for and the regular one came"
            );
        }
    }

    #[test]
    fn a_candidate_that_is_not_a_font_is_passed_over_for_the_next() {
        let folder = std::env::temp_dir().join(format!("elg-fonts-{}", std::process::id()));
        let garbage = folder.join("not-a-font.ttf");
        let real = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../elg-text/tests/data/NotoSans-Regular-golden.ttf");

        std::fs::create_dir_all(&folder).expect("a temporary folder");
        std::fs::write(&garbage, b"this is not a font").expect("a temporary file");

        let mut library = FontLibrary::new();

        register_faces(&mut library, |_| vec![garbage.clone(), real.clone()]);

        let _ = std::fs::remove_dir_all(&folder);

        // A face for each weight, from the second candidate.
        assert_eq!(library.len(), WEIGHTS.len());
    }

    #[test]
    fn text_in_the_system_font_is_drawn_with_glyphs() {
        use elg_geometry::{Point, ProposedSize};
        use elg_render::display::Command;
        use elg_ui::{EnvironmentValues, FontsKey, IntoView, Mount, Text, TreeRef};

        // Inter would draw it where the system has no font; this is about the system's.
        if system_font_file(400, false).is_none() {
            return;
        }

        let fonts = platform_fonts();
        let mut environment = EnvironmentValues::new();

        environment.set::<FontsKey>(Some(fonts));

        let tree = TreeRef::new();
        let mount = Mount::new(&tree, &Text::new("Hello").into_view(), environment);
        let proposal = ProposedSize {
            width: Some(200.0),
            height: Some(100.0),
        };

        tree.place_settled(mount.root(), Point::default(), proposal);

        let commands = tree.paint(mount.root(), 1.0).commands;
        let drawn = commands.iter().any(|command| match command {
            Command::Glyphs(run) => !run.glyphs.is_empty(),
            _ => false,
        });

        assert!(
            drawn,
            "no glyphs: the file is {:?}; {}; commands {commands:?}",
            system_font_file(400, false),
            describe_body_font(&platform_fonts()),
        );
    }

    /// What the library knows of the body font, for the message of a test that finds text drawn
    /// with nothing: whether the face can be shaped, what its glyphs are and whether they have ink.
    fn describe_body_font(fonts: &Fonts) -> String {
        let Some(id) = fonts.resolve(&Font::body()) else {
            return "the body font resolves to no face".to_owned();
        };
        let library = fonts.library();
        let shaped = library.shape(id, "Hello", 40.0);
        let glyphs: Vec<_> = shaped
            .iter()
            .flat_map(|run| run.glyphs.iter())
            .map(|glyph| {
                (
                    glyph.glyph,
                    glyph.advance,
                    library.ink_bounds(id, glyph.glyph, 40.0),
                )
            })
            .collect();

        // The layout the Text view asks for, at its size and in 200 points of width.
        let mut options = elg_text::LayoutOptions::new(id, Font::body().size());

        options.max_width = Some(200.0);

        let laid_out = library.layout("Hello", &options).map(|layout| {
            let lines = layout.lines();

            (
                lines.len(),
                lines.iter().map(|line| line.glyphs.len()).sum::<usize>(),
                layout.size(),
            )
        });

        format!(
            "face {id:?} is {:?} with {:?}, draws H: {}, shaped to {} (glyph, advance, ink): {glyphs:?}; \
             the layout of the view has (lines, glyphs, size): {laid_out:?}; the face: {}",
            library.description(id),
            library.metrics(id),
            library.draws(id, 'H'),
            if shaped.is_some() { "a run" } else { "nothing" },
            library.describe_face(id, glyphs.first().map_or(0, |glyph| glyph.0)),
        )
    }

    #[test]
    fn text_with_a_character_the_system_font_lacks_is_drawn_in_a_run_of_a_fallback_font() {
        use elg_geometry::{Point, ProposedSize};
        use elg_render::display::Command;
        use elg_ui::{EnvironmentValues, FontsKey, IntoView, Mount, Text, TreeRef};

        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../elg-text/tests/data");
        let mut library = FontLibrary::new();
        let description = FontDescription {
            family: SYSTEM_FAMILY.to_owned(),
            weight: Weight::REGULAR,
            italic: false,
        };
        let bytes = std::fs::read(data.join("Primary.ttf")).expect("the test font");

        library.register(bytes, 0, description).unwrap();
        register_fallbacks(
            &mut library,
            vec![data.join("Missing.ttf"), data.join("Fallback.ttf")],
            false,
        );

        // The one that is not there is passed over; the other is registered.
        assert_eq!(library.len(), 2);

        let mut environment = EnvironmentValues::new();

        environment.set::<FontsKey>(Some(Fonts::new(Arc::new(library), SYSTEM_FAMILY)));

        let tree = TreeRef::new();
        let mount = Mount::new(&tree, &Text::new("acb").into_view(), environment);
        let proposal = ProposedSize {
            width: Some(200.0),
            height: Some(100.0),
        };

        tree.place_settled(mount.root(), Point::default(), proposal);

        let runs: Vec<_> = tree
            .paint(mount.root(), 1.0)
            .commands
            .into_iter()
            .filter_map(|command| match command {
                Command::Glyphs(run) => Some(run),
                _ => None,
            })
            .collect();

        // a and b from the system font in one run, c from the fallback in another.
        let sizes: Vec<usize> = runs.iter().map(|run| run.glyphs.len()).collect();

        assert_eq!(sizes, [2, 1]);
        assert_ne!(runs[0].font, runs[1].font);
    }

    #[test]
    fn an_emoji_in_text_is_drawn_in_colour_by_the_layers_of_an_emoji_font() {
        use elg_geometry::{Point, ProposedSize};
        use elg_render::display::Command;
        use elg_text::FieldKind;
        use elg_ui::{EnvironmentValues, FontsKey, IntoView, Mount, Text, TreeRef};

        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../elg-text/tests/data");
        let mut library = FontLibrary::new();
        let description = FontDescription {
            family: SYSTEM_FAMILY.to_owned(),
            weight: Weight::REGULAR,
            italic: false,
        };
        let bytes = std::fs::read(data.join("Primary.ttf")).expect("the test font");

        library.register(bytes, 0, description).unwrap();
        register_fallbacks(&mut library, vec![data.join("Colour.ttf")], true);

        let mut environment = EnvironmentValues::new();

        environment.set::<FontsKey>(Some(Fonts::new(Arc::new(library), SYSTEM_FAMILY)));

        let tree = TreeRef::new();
        let mount = Mount::new(&tree, &Text::new("a\u{1F600}").into_view(), environment);
        let proposal = ProposedSize {
            width: Some(200.0),
            height: Some(100.0),
        };

        tree.place_settled(mount.root(), Point::default(), proposal);

        let kinds: Vec<FieldKind> = tree
            .paint(mount.root(), 1.0)
            .commands
            .into_iter()
            .filter_map(|command| match command {
                Command::Glyphs(run) => Some(run.kind),
                _ => None,
            })
            .collect();

        // The letter, then the two layers of the face, which are drawn from single channel fields.
        assert_eq!(
            kinds,
            [FieldKind::Multi, FieldKind::Single, FieldKind::Single]
        );
    }

    #[test]
    fn a_variable_system_font_is_a_face_of_its_own_weight_for_each_weight_that_is_registered() {
        let variable = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../elg-text/tests/data/Variable.ttf");
        let mut library = FontLibrary::new();

        register_faces(&mut library, |_| vec![variable.clone()]);

        assert_eq!(library.len(), WEIGHTS.len());

        // Each draws its own weight: their glyph caches are told apart.
        let hashes: std::collections::HashSet<u64> = (0..library.len() as u64)
            .map(|id| library.data_hash(elg_text::FontId(id)).unwrap())
            .collect();

        assert_eq!(hashes.len(), WEIGHTS.len());
    }

    #[test]
    fn the_emoji_font_of_pictures_of_the_system_draws_an_emoji_as_a_picture_of_the_size_of_the_text()
     {
        use elg_geometry::{Point, ProposedSize};
        use elg_render::display::Command;
        use elg_ui::{EnvironmentValues, FontsKey, IntoView, Mount, Text, TreeRef};

        // Noto Color Emoji and Apple Color Emoji have a picture for each emoji (Apple's is read with
        // one of its strikes, as it is larger than a font is read whole); Windows' is drawn in layers
        // of colour.
        let Some(path) = emoji_font_candidates().into_iter().find(|path| {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());

            path.is_file()
                && name.is_some_and(|name| {
                    name.contains("NotoColorEmoji") || name.contains("Apple Color Emoji")
                })
        }) else {
            return;
        };
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../elg-text/tests/data");
        let mut library = FontLibrary::new();
        let description = FontDescription {
            family: SYSTEM_FAMILY.to_owned(),
            weight: Weight::REGULAR,
            italic: false,
        };

        library
            .register(
                std::fs::read(data.join("Primary.ttf")).unwrap(),
                0,
                description,
            )
            .unwrap();
        register_fallbacks(&mut library, vec![path], true);

        let mut environment = EnvironmentValues::new();

        environment.set::<FontsKey>(Some(Fonts::new(Arc::new(library), SYSTEM_FAMILY)));

        let tree = TreeRef::new();
        // A smile, and a family: three emoji joined into one picture by the font.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let text =
            Text::new(format!("a\u{1F600}{family}")).font(elg_ui::Font::platform(40.0, 400_u16));
        let mount = Mount::new(&tree, &text.into_view(), environment);
        let proposal = ProposedSize {
            width: Some(300.0),
            height: Some(100.0),
        };

        tree.place_settled(mount.root(), Point::default(), proposal);

        let commands = tree.paint(mount.root(), 1.0).commands;
        let pictures: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                Command::Image(image) => Some(image),
                _ => None,
            })
            .collect();

        // The letter is a glyph of the first font, and each emoji a picture about as high as the
        // text is, drawn at the opacity of the text.
        assert_eq!(pictures.len(), 2, "{commands:?}");
        assert!(pictures[0].rect.height > 30.0 && pictures[0].rect.height < 60.0);
        assert!((pictures[0].rect.width - pictures[0].rect.height).abs() < 10.0);
        assert_eq!(pictures[0].opacity, 1.0);
    }
}
