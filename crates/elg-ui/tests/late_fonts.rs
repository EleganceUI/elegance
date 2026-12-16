//! A font whose data comes after the text was measured: the sizes kept for the text are the sizes
//! without its glyphs, until the window drops them.

use elg_geometry::{ProposedSize, Size};
use elg_text::{FontDescription, FontLibrary, Weight};
use elg_ui::{EnvironmentValues, Fonts, FontsKey, IntoView, Mount, Text, TreeRef};
use std::sync::Arc;

const REGULAR: &[u8] = include_bytes!("../../elg-text/tests/data/NotoSans-Regular-golden.ttf");

fn width_of(tree: &TreeRef, root: elg_ui::ElementId) -> f32 {
    let Size { width, .. } = tree.size_that_fits(root, ProposedSize::default());

    width
}

#[test]
fn text_in_a_font_that_comes_late_is_measured_again_when_the_window_drops_its_sizes() {
    let mut library = FontLibrary::new();
    let font = library.register_pending(FontDescription {
        family: "Late".to_owned(),
        weight: Weight::REGULAR,
        italic: false,
    });
    let library = Arc::new(library);

    let tree = TreeRef::new();
    let mut environment = EnvironmentValues::new();

    environment.set::<FontsKey>(Some(Fonts::new(library.clone(), "Late")));

    let mount = Mount::new(&tree, &Text::new("Hello").into_view(), environment);
    let root = mount.root();

    // Without the font there is nothing to measure.
    assert_eq!(width_of(&tree, root), 0.0);

    library.provide(font, REGULAR).unwrap();

    // What was measured is kept for the same proposal, whatever has come since.
    assert_eq!(width_of(&tree, root), 0.0, "the old size is what is kept");

    tree.invalidate_all_layout();

    assert!(width_of(&tree, root) > 20.0);
}
