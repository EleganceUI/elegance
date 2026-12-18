//! Pictures from files and data: their size at once, their pixels after they are decoded, and the
//! limits on them.

mod common;

use common::Window;
use elg_core::ErrorKind;
use elg_core::ui_tasks::run_ui_tasks;
use elg_geometry::Size;
use elg_render::display::Command;
use elg_ui::{
    ContentMode, FlexibleFrameOptions, Image, ImageLimits, IntoView, ViewExt, decode_image,
    probe_image, set_max_texture_side,
};
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The tasks that decoders post for the UI thread are shared by the whole process, and a test that
/// waits for pixels must not have them run by another test: such tests take turns.
fn ui() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A PNG of `width` by `height` pixels, all one colour.
fn png(width: u32, height: u32) -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 30, 255]));
    let mut bytes = Cursor::new(Vec::new());

    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("an image that can be written");

    bytes.into_inner()
}

fn size_of(view: impl IntoView) -> Size {
    let window = Window::fill(view.into_view().fixed_size_axes(true, true));

    window.tree.frame(window.root).expect("placed").size()
}

/// What the window has drawn once the decoder is done: the commands of the pictures.
fn drawn(window: &mut Window) -> Vec<elg_render::display::ImageCommand> {
    for _ in 0..500 {
        run_ui_tasks();
        window.frame();

        let commands: Vec<_> = window
            .tree
            .paint(window.root, 1.0)
            .commands
            .into_iter()
            .filter_map(|command| match command {
                Command::Image(image) => Some(image),
                _ => None,
            })
            .collect();

        if !commands.is_empty() {
            return commands;
        }

        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    Vec::new()
}

#[test]
fn a_picture_has_its_size_at_once_divided_by_its_scale_and_is_drawn_when_it_is_decoded() {
    let _turn = ui();
    assert_eq!(
        size_of(Image::data(png(64, 32)).into_view()),
        Size::new(64.0, 32.0)
    );
    assert_eq!(
        size_of(Image::data(png(64, 32)).scale(2.0).into_view()),
        Size::new(32.0, 16.0)
    );

    let mut window = Window::fill(
        Image::data(png(64, 32))
            .into_view()
            .fixed_size_axes(true, true),
    );

    assert!(
        window
            .tree
            .paint(window.root, 1.0)
            .commands
            .iter()
            .all(|command| !matches!(command, Command::Image(_))),
        "nothing is drawn until it is decoded"
    );

    let images = drawn(&mut window);

    assert_eq!(images.len(), 1);
    assert_eq!((images[0].image.width, images[0].image.height), (64, 32));
    assert_eq!(images[0].rect.size(), Size::new(64.0, 32.0));
}

#[test]
fn a_picture_that_is_not_there_or_not_a_picture_takes_no_room_and_draws_nothing() {
    assert_eq!(size_of(Image::file("no-such-file.png")), Size::default());
    assert_eq!(size_of(Image::data(vec![1_u8, 2, 3, 4])), Size::default());
}

#[test]
fn a_resizable_picture_takes_what_is_proposed_and_keeps_its_shape_with_an_aspect_ratio() {
    let window = Window::fill(Image::data(png(64, 32)).resizable().into_view());

    assert_eq!(
        window.tree.frame(window.root).expect("placed").size(),
        Size::new(100.0, 100.0)
    );

    let fitted = Window::fill(
        Image::data(png(64, 32))
            .resizable()
            .into_view()
            .aspect_ratio_with(|o| o.mode(ContentMode::Fit)),
    );

    assert_eq!(
        fitted.tree.frame(fitted.root).expect("placed").size(),
        Size::new(100.0, 50.0)
    );

    let filling = Window::fill(
        Image::data(png(64, 32))
            .resizable()
            .into_view()
            .aspect_ratio_with(|o| o.mode(ContentMode::Fill))
            .frame_flexible(FlexibleFrameOptions::default()),
    );

    assert!(filling.tree.frame(filling.root).is_some());
}

#[test]
fn only_pictures_can_be_made_resizable() {
    let payload = catch_unwind(AssertUnwindSafe(|| {
        Image::system("phosphor.heart").resizable();
    }))
    .expect_err("it panics");
    let error = payload
        .downcast_ref::<elg_core::Error>()
        .expect("with an error");

    assert_eq!(error.kind(), ErrorKind::Usage);
}

#[test]
fn a_picture_with_more_pixels_than_allowed_is_refused_before_it_is_decoded() {
    let data = png(64, 32);
    let error = probe_image(&data, &ImageLimits::new(2047, 0)).unwrap_err();

    assert_eq!(error.kind(), ErrorKind::Resource);
    assert!(
        error
            .to_string()
            .contains("64 x 32 pixels, more than the 2047"),
        "{error}"
    );

    assert_eq!(
        size_of(Image::data(png(64, 32)).max_pixels(2047)),
        Size::default()
    );
    assert_eq!(
        probe_image(&data, &ImageLimits::default()).unwrap().width,
        64
    );

    // What was refused is refused for decoding too, and a limit that is raised lets it through.
    let error = decode_image(&data, &ImageLimits::new(2047, 0)).unwrap_err();

    assert!(error.to_string().contains("more than the 2047"), "{error}");
    assert_eq!(
        probe_image(&data, &ImageLimits::new(1 << 28, 0))
            .unwrap()
            .width,
        64
    );
    assert_eq!(ImageLimits::default().max_pixels, 134_217_728);
    assert_eq!(ImageLimits::default().max_side, 8192);
}

#[test]
fn a_picture_longer_than_the_side_is_scaled_down_as_it_is_decoded_and_keeps_its_point_size() {
    let _turn = ui();
    let decoded = decode_image(&png(64, 32), &ImageLimits::new(0, 16)).unwrap();

    assert_eq!((decoded.width, decoded.height), (16, 8));
    assert_eq!(decoded.rgba.len(), 16 * 8 * 4);

    let mut window = Window::fill(
        Image::data(png(64, 32))
            .max_side(16)
            .into_view()
            .fixed_size_axes(true, true),
    );
    let images = drawn(&mut window);

    assert_eq!((images[0].image.width, images[0].image.height), (16, 8));
    assert_eq!(images[0].rect.size(), Size::new(64.0, 32.0));
}

#[test]
fn what_the_gpu_takes_is_the_most_a_picture_is_decoded_at() {
    set_max_texture_side(16);

    let decoded = decode_image(&png(64, 32), &ImageLimits::new(0, 100_000)).unwrap();

    set_max_texture_side(8192);

    assert_eq!((decoded.width, decoded.height), (16, 8));
}

#[test]
fn shrinking_weighs_colours_by_how_opaque_they_are() {
    // A pixel that is opaque blue and one that is clear green become blue, half as opaque.
    let mut picture = image::RgbaImage::new(2, 1);

    picture.put_pixel(0, 0, image::Rgba([0, 0, 255, 255]));
    picture.put_pixel(1, 0, image::Rgba([0, 255, 0, 0]));

    let mut bytes = Cursor::new(Vec::new());

    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();

    let decoded = decode_image(&bytes.into_inner(), &ImageLimits::new(0, 1)).unwrap();

    assert_eq!((decoded.width, decoded.height), (1, 1));
    assert_eq!(&decoded.rgba[..], &[0, 0, 255, 128][..]);
}

#[test]
fn the_same_source_is_decoded_once_for_all_the_views_that_show_it() {
    let _turn = ui();
    let data = png(8, 8);
    let mut window = Window::fill(
        elg_ui::HStack::new()
            .child(Image::data(data.clone()))
            .child(Image::data(data))
            .into_view()
            .fixed_size_axes(true, true),
    );
    let images = drawn(&mut window);

    // Both show the same pixels.
    assert!(!images.is_empty());

    for _ in 0..50 {
        run_ui_tasks();
        window.frame();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    let images: Vec<_> = window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Image(image) => Some(image),
            _ => None,
        })
        .collect();

    assert_eq!(images.len(), 2);
    assert_eq!(images[0].image.id(), images[1].image.id());
}

/// A JPEG of 3 by 2 pixels that says in its EXIF data how it is to be turned.
fn jpeg_with_orientation(orientation: u8) -> Vec<u8> {
    let picture = image::RgbImage::from_pixel(3, 2, image::Rgb([20, 120, 220]));
    let mut bytes = Cursor::new(Vec::new());

    picture
        .write_to(&mut bytes, image::ImageFormat::Jpeg)
        .expect("a JPEG");

    let jpeg = bytes.into_inner();
    let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08".to_vec();

    // One entry: the orientation, a short.
    exif.extend_from_slice(&[
        0,
        1,
        0x01,
        0x12,
        0,
        3,
        0,
        0,
        0,
        1,
        0,
        orientation,
        0,
        0,
        0,
        0,
        0,
        0,
    ]);

    let mut out = vec![0xff, 0xd8, 0xff, 0xe1];

    out.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&exif);
    out.extend_from_slice(&jpeg[2..]);

    out
}

#[test]
fn a_picture_is_upright_by_the_orientation_that_its_exif_data_gives() {
    let limits = ImageLimits::default();

    assert_eq!(
        probe_image(&jpeg_with_orientation(1), &limits)
            .unwrap()
            .width,
        3
    );

    let turned = probe_image(&jpeg_with_orientation(6), &limits).unwrap();

    assert_eq!((turned.width, turned.height), (2, 3));

    let decoded = decode_image(&jpeg_with_orientation(6), &limits).unwrap();

    assert_eq!((decoded.width, decoded.height), (2, 3));
}

#[test]
fn an_image_is_made_from_a_source_as_from_the_file_or_the_data_it_names() {
    let _turn = ui();
    let from_source = Image::source(elg_ui::ImageSource::data(png(8, 4)));
    let from_bytes = Image::source(png(8, 4));

    assert_eq!(size_of(from_source.into_view()), Size::new(8.0, 4.0));
    assert_eq!(size_of(from_bytes.into_view()), Size::new(8.0, 4.0));
}
