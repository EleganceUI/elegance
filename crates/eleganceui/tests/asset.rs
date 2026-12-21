//! An image compiled into the program: `asset!("name")` is the file `assets/name` of the crate, wherever the
//! program is run from. `assets/test-pixel.png` is a picture of 3 by 2 pixels (a row of red, green and
//! blue, twice), which this test is what it is for.

use eleganceui::prelude::*;
use elg_geometry::{Point, ProposedSize};
use elg_ui::{EnvironmentValues, ImageLimits, Mount, TreeRef, decode_image};

#[test]
fn an_asset_is_the_bytes_of_a_file_of_the_assets_folder_and_decodes() {
    let source = asset!("test-pixel.png");
    let pixels = decode_image(&source.read().expect("the bytes"), &ImageLimits::default())
        .expect("a picture");

    // Not square, so that a swap of the two would be seen.
    assert_eq!((pixels.width, pixels.height), (3, 2));
    // Red, then green, then blue, in the first row.
    assert_eq!(
        &pixels.rgba[..12],
        [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255]
    );
}

#[test]
fn an_asset_is_an_image_in_a_view_of_the_dsl() {
    let view = elg! {
        VStack(spacing: 0) {
            Image(asset!("test-pixel.png"))
        }
    };
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view.into_view(), EnvironmentValues::new());

    tree.place_settled(
        mount.root(),
        Point::default(),
        ProposedSize {
            width: Some(100.0),
            height: Some(100.0),
        },
    );

    // The stack has the picture as its one child.
    assert_eq!(tree.children(mount.root()).len(), 1);
    assert!(tree.frame(mount.root()).is_some());
}
