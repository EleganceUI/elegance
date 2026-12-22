//! A button is made by its label and action, or by the names of them, or by a block for the label; a
//! blur radius of the theme is a length; the format of a frame of video has a name for apps.

use eleganceui::prelude::*;
use elg_geometry::{Point, ProposedSize};
use elg_ui::{EnvironmentValues, Mount, TreeRef};

fn size_of(view: View) -> (f32, f32) {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());

    tree.place_settled(mount.root(), Point::default(), ProposedSize::default());

    let frame = tree.frame(mount.root()).expect("it is placed");

    (frame.width, frame.height)
}

#[test]
fn a_button_takes_its_label_and_action_by_name_or_its_label_as_a_block() {
    let clicks = State::new(0);
    let named = elg! { Button(label: "Save", action: move || clicks.set(clicks.get() + 1)) };
    let titled = elg! { Button(title: "Save", action: || {}) };
    let with_block = elg! {
        Button(action: || {}) {
            Rectangle().frame(30, 12)
        }
    };
    let positional = elg! { Button("Save", || {}) };

    let (named, titled, positional) = (
        size_of(named.into_view()),
        size_of(titled.into_view()),
        size_of(positional.into_view()),
    );

    // The same title makes the same button however it is given, and a block is the label.
    assert_eq!(named, positional);
    assert_eq!(titled, positional);
    assert!(named.0 > 0.0);
    assert!(size_of(with_block.into_view()).0 >= 30.0);
}

#[test]
fn a_blur_radius_of_the_theme_is_a_length_and_a_pixel_format_has_a_name() {
    let view =
        elg! { Rectangle().frame(10, 10).backdrop_blur(.xl).backdrop_blur(.xxl, saturation: 1.8) };

    assert_eq!(size_of(view.into_view()), (10.0, 10.0));
    assert_ne!(PixelFormat::Bgra, PixelFormat::Nv12);
}

#[test]
fn match_view_switches_arms_and_resets_branch_state() {
    let tab = State::new(0_u8);
    let tree = TreeRef::new();
    let view = elg! {
        match tab.get() {
            0 => Rectangle().frame(20, 10),
            _ => Rectangle().frame(60, 30),
        }
    };
    let mount = Mount::new(&tree, &view.into_view(), EnvironmentValues::new());

    tree.place_settled(mount.root(), Point::default(), ProposedSize::default());
    assert_eq!(tree.frame(mount.root()).expect("placed").width, 20.0);

    tab.set(1);
    elg_reactive::flush_effects();
    tree.place_settled(mount.root(), Point::default(), ProposedSize::default());
    assert_eq!(tree.frame(mount.root()).expect("placed").width, 60.0);
}
