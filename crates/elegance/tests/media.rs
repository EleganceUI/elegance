//! The views of cameras and feeds of frames are made by name in the DSL, and the media types are in
//! the prelude.

use elegance::prelude::*;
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
fn a_feed_of_frames_and_a_camera_are_shown_by_name_with_the_size_of_a_video_before_a_frame() {
    let feed = VideoFeed::new();
    let camera = Camera::new(CameraOptions::default());
    let view = elg! {
        VStack(spacing: 0) {
            VideoFeedView(&feed).content_mode(.fit)
            CameraView(&camera)
        }
    };

    // Two views of 320 by 180 above each other.
    assert_eq!(size_of(view.into_view()), (320.0, 360.0));
}

#[test]
fn a_camera_with_no_backend_says_why_it_cannot_capture() {
    let camera = Camera::new(CameraOptions::default());

    camera.start();

    assert_eq!(camera.error(), "cameras aren't available on this system");
    assert!(camera_devices().is_empty());
}
