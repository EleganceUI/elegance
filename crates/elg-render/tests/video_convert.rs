//! Frames of video turned into colour, against the same maths done on the CPU.

mod common;

use common::*;
use elg_render::display::{PixelFormat, VideoFrame, YuvMatrix, next_source_id};
use elg_render::gpu::VideoTextures;

fn frame(
    format: PixelFormat,
    (width, height): (u32, u32),
    matrix: YuvMatrix,
    full_range: bool,
    pixels: Vec<u8>,
) -> VideoFrame {
    VideoFrame {
        source: next_source_id(),
        frame_id: 1,
        width,
        height,
        format,
        matrix,
        full_range,
        pixels: pixels.into(),
        external: None,
    }
}

/// A byte pattern with every value of a byte in it.
fn pattern(len: usize, seed: usize) -> Vec<u8> {
    (0..len)
        .map(|i| ((i * 37 + seed * 11 + 5) % 256) as u8)
        .collect()
}

/// The colour a frame gives at `(x, y)`, as the bytes the image should hold.
fn expected(frame: &VideoFrame, x: usize, y: usize) -> [u8; 3] {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let bytes = &frame.pixels;

    let (luma, blue, red) = match frame.format {
        PixelFormat::Bgra => {
            let at = (y * w + x) * 4;

            return [bytes[at + 2], bytes[at + 1], bytes[at]];
        }
        PixelFormat::Nv12 => {
            let uv = w * h + (y / 2) * cw * 2 + (x / 2) * 2;

            (bytes[y * w + x], bytes[uv], bytes[uv + 1])
        }
        PixelFormat::I420 => {
            let at = (y / 2) * cw + x / 2;

            (
                bytes[y * w + x],
                bytes[w * h + at],
                bytes[w * h + cw * ch + at],
            )
        }
        PixelFormat::Yuy2 => {
            let at = (y * w + (x & !1)) * 2;
            let luma = if x.is_multiple_of(2) {
                bytes[at]
            } else {
                bytes[at + 2]
            };

            (luma, bytes[at + 1], bytes[at + 3])
        }
    };

    let (y, u, v) = if frame.full_range {
        (
            f32::from(luma) / 255.0,
            (f32::from(blue) - 128.0) / 255.0,
            (f32::from(red) - 128.0) / 255.0,
        )
    } else {
        (
            (f32::from(luma) - 16.0) / 219.0,
            (f32::from(blue) - 128.0) / 224.0,
            (f32::from(red) - 128.0) / 224.0,
        )
    };

    let rgb = match frame.matrix {
        YuvMatrix::Bt601 => [
            y + 1.402 * v,
            y - 0.344136 * u - 0.714136 * v,
            y + 1.772 * u,
        ],
        YuvMatrix::Bt709 => [y + 1.5748 * v, y - 0.1873 * u - 0.4681 * v, y + 1.8556 * u],
    };

    rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn converted(context: &elg_render::gpu::GpuContext, frame: &VideoFrame) -> Frame {
    let mut textures = VideoTextures::default();

    textures.begin_frame(1, 0.0);

    let image = textures.convert(context, frame).expect("a drawable frame");
    let pixels = image.read_pixels(context);

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );

    Frame {
        pixels,
        width: frame.width as usize,
    }
}

fn check(context: &elg_render::gpu::GpuContext, frame: &VideoFrame) {
    let image = converted(context, frame);

    for y in 0..frame.height as usize {
        for x in 0..frame.width as usize {
            let want = expected(frame, x, y);
            let got = image.at(x, y);

            for channel in 0..3 {
                assert!(
                    near(got[channel], want[channel], 1),
                    "{:?} {:?} full={} at ({x}, {y}) channel {channel}: {got:?} against {want:?}",
                    frame.format,
                    frame.matrix,
                    frame.full_range,
                );
            }

            assert_eq!(got[3], 255, "a video frame is opaque");
        }
    }
}

#[test]
fn every_format_matrix_and_range_gives_the_colour_the_maths_does() {
    let Some(context) = context() else { return };

    for matrix in [YuvMatrix::Bt601, YuvMatrix::Bt709] {
        for full_range in [false, true] {
            // Odd sizes round the chroma up.
            for size in [(3, 3), (8, 4), (5, 2)] {
                let (w, h) = (size.0 as usize, size.1 as usize);
                let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));

                for format in [PixelFormat::Nv12, PixelFormat::I420, PixelFormat::Bgra] {
                    let len = VideoFrame::packed_size(format, size.0, size.1);

                    check(
                        &context,
                        &frame(format, size, matrix, full_range, pattern(len, w + h)),
                    );
                }

                // YUY2 has an even width.
                if size.0.is_multiple_of(2) {
                    let len = VideoFrame::packed_size(PixelFormat::Yuy2, size.0, size.1);

                    check(
                        &context,
                        &frame(
                            PixelFormat::Yuy2,
                            size,
                            matrix,
                            full_range,
                            pattern(len, cw + ch),
                        ),
                    );
                }
            }
        }
    }
}

#[test]
fn the_ends_of_the_limited_range_are_black_and_white_and_an_alpha_byte_is_ignored() {
    let Some(context) = context() else { return };

    // Luma 16 and 235 over neutral chroma, in NV12: 2 by 2 pixels, luma then one chroma pair.
    let black = frame(
        PixelFormat::Nv12,
        (2, 2),
        YuvMatrix::Bt709,
        false,
        vec![16, 16, 16, 16, 128, 128],
    );
    let white = frame(
        PixelFormat::Nv12,
        (2, 2),
        YuvMatrix::Bt709,
        false,
        vec![235, 235, 235, 235, 128, 128],
    );

    assert_eq!(converted(&context, &black).at(1, 1), [0, 0, 0, 255]);
    assert_eq!(converted(&context, &white).at(0, 1), [255, 255, 255, 255]);

    // A BGRA pixel with no alpha is as opaque as any.
    let clear = frame(
        PixelFormat::Bgra,
        (1, 1),
        YuvMatrix::Bt601,
        true,
        vec![10, 200, 90, 0],
    );

    assert_eq!(converted(&context, &clear).at(0, 0), [90, 200, 10, 255]);
}

#[test]
fn frames_that_cannot_be_drawn_make_nothing() {
    let Some(context) = context() else { return };
    let mut textures = VideoTextures::default();

    textures.begin_frame(1, 0.0);

    let short = frame(
        PixelFormat::Bgra,
        (2, 2),
        YuvMatrix::Bt601,
        false,
        vec![0; 15],
    );
    let empty = frame(PixelFormat::Bgra, (0, 2), YuvMatrix::Bt601, false, vec![]);
    let odd = frame(
        PixelFormat::Yuy2,
        (3, 2),
        YuvMatrix::Bt601,
        false,
        vec![0; 12],
    );

    for bad in [&short, &empty, &odd] {
        assert!(textures.convert(&context, bad).is_none());
    }

    assert!(textures.is_empty());
}

#[test]
fn a_new_frame_of_a_source_replaces_the_picture_and_a_new_size_makes_new_textures() {
    let Some(context) = context() else { return };
    let mut textures = VideoTextures::default();

    textures.begin_frame(1, 0.0);

    let mut first = frame(
        PixelFormat::Bgra,
        (2, 1),
        YuvMatrix::Bt601,
        true,
        vec![0, 0, 255, 255, 0, 0, 255, 255],
    );

    let red = textures
        .convert(&context, &first)
        .unwrap()
        .read_pixels(&context);

    assert_eq!(&red[..4], &[255, 0, 0, 255]);

    // The same frame again is not drawn again, and a new frame of the source replaces it.
    first.frame_id = 2;
    first.pixels = vec![255, 0, 0, 255, 255, 0, 0, 255].into();

    let blue = textures
        .convert(&context, &first)
        .unwrap()
        .read_pixels(&context);

    assert_eq!(&blue[..4], &[0, 0, 255, 255]);
    assert_eq!(textures.len(), 1);

    // A larger frame of the same source gets textures of its size.
    first.frame_id = 3;
    first.width = 4;
    first.pixels = vec![0; 16].into();

    let wide = textures.convert(&context, &first).unwrap();

    assert_eq!((wide.width, wide.height), (4, 1));
    assert_eq!(textures.len(), 1);
    assert_eq!(textures.bytes(), 4 * 4 + 4 * 4);
}

#[test]
fn a_sources_textures_are_released_after_five_seconds_unused_and_kept_while_a_frame_needs_them() {
    let Some(context) = context() else { return };
    let mut textures = VideoTextures::default();

    let shown = frame(
        PixelFormat::Bgra,
        (2, 2),
        YuvMatrix::Bt601,
        true,
        vec![0; 16],
    );

    textures.begin_frame(1, 0.0);
    textures.convert(&context, &shown).unwrap();
    textures.end_frame();

    // Four seconds on, no frame has drawn it, and it is kept.
    textures.begin_frame(2, 4.0);
    textures.end_frame();

    assert_eq!(textures.len(), 1);

    // A frame that draws it keeps it, however long it had gone unused.
    textures.begin_frame(3, 20.0);
    textures.convert(&context, &shown).unwrap();
    textures.end_frame();

    assert_eq!(textures.len(), 1);

    // Six seconds without one, and it is released.
    textures.begin_frame(4, 26.5);
    textures.end_frame();

    assert!(textures.is_empty());
    assert_eq!(textures.bytes(), 0);
}

#[test]
fn a_frame_wider_than_the_device_allows_makes_nothing() {
    let Some(context) = context() else { return };
    let mut textures = VideoTextures::default();

    textures.begin_frame(1, 0.0);

    let width = context.device.limits().max_texture_dimension_2d + 1;
    let pixels = vec![0; width as usize * 4];
    let wide = frame(
        PixelFormat::Bgra,
        (width, 1),
        YuvMatrix::Bt601,
        true,
        pixels,
    );

    assert!(textures.convert(&context, &wide).is_none());
    assert!(textures.is_empty());
}
