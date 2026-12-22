//! Pictures of frames in memory: YUV to colour, JPEG to colour, and PNG files.

use elg_render::display::{PixelFormat, VideoFrame, YuvMatrix};
use image::{ExtendedColorType, ImageEncoder, ImageFormat};

/// The frame as blue, green, red and alpha bytes, alpha being 255, or none when the frame cannot be
/// drawn from CPU pixels (including external GPU-memory frames). A YUV picture is converted with
/// its matrix and range, the way the renderer does.
pub fn frame_to_bgra(frame: &VideoFrame) -> Option<Vec<u8>> {
    if frame.external.is_some() || !frame.is_drawable() {
        return None;
    }

    let (width, height) = (frame.width as usize, frame.height as usize);
    let byte_len = width.checked_mul(height)?.checked_mul(4)?;
    let mut out = vec![255_u8; byte_len];

    if frame.format == PixelFormat::Bgra {
        if frame.pixels.len() < byte_len {
            return None;
        }
        out.copy_from_slice(&frame.pixels[..byte_len]);

        for pixel in out.chunks_exact_mut(4) {
            pixel[3] = 255;
        }

        return Some(out);
    }

    let conversion = Conversion::of(frame);

    for row in 0..height {
        for col in 0..width {
            let (y, cb, cr) = sample(frame, row, col);
            let at = (row * width + col) * 4;

            out[at..at + 3].copy_from_slice(&conversion.bgr(y, cb, cr));
        }
    }

    Some(out)
}

/// The luma and chroma of a pixel, as bytes.
fn sample(frame: &VideoFrame, row: usize, col: usize) -> (u8, u8, u8) {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let pixels = &frame.pixels;
    let count = width * height;
    let chroma_w = width.div_ceil(2);
    let chroma_h = height.div_ceil(2);

    match frame.format {
        PixelFormat::Nv12 => {
            let c = count + ((row / 2) * chroma_w + col / 2) * 2;

            (pixels[row * width + col], pixels[c], pixels[c + 1])
        }
        PixelFormat::I420 => {
            let c = (row / 2) * chroma_w + col / 2;
            let plane = chroma_w * chroma_h;

            (
                pixels[row * width + col],
                pixels[count + c],
                pixels[count + plane + c],
            )
        }
        // Luma, blue chroma, luma, red chroma, for each pair of pixels.
        _ => {
            let pair = (row * chroma_w + col / 2) * 4;
            let luma = pixels[pair + if col % 2 == 1 { 2 } else { 0 }];

            (luma, pixels[pair + 1], pixels[pair + 3])
        }
    }
}

/// The numbers that turn Y'CbCr into R'G'B'.
struct Conversion {
    kr: f32,
    kb: f32,
    y_scale: f32,
    c_scale: f32,
    y_offset: f32,
}

impl Conversion {
    fn of(frame: &VideoFrame) -> Self {
        let (kr, kb) = match frame.matrix {
            YuvMatrix::Bt709 => (0.2126, 0.0722),
            YuvMatrix::Bt601 => (0.299, 0.114),
        };

        if frame.full_range {
            Self {
                kr,
                kb,
                y_scale: 1.0 / 255.0,
                c_scale: 1.0 / 255.0,
                y_offset: 0.0,
            }
        } else {
            Self {
                kr,
                kb,
                y_scale: 1.0 / 219.0,
                c_scale: 1.0 / 224.0,
                y_offset: 16.0,
            }
        }
    }

    fn bgr(&self, y: u8, cb: u8, cr: u8) -> [u8; 3] {
        let luma = (f32::from(y) - self.y_offset) * self.y_scale;
        let pb = (f32::from(cb) - 128.0) * self.c_scale;
        let pr = (f32::from(cr) - 128.0) * self.c_scale;
        let r = luma + 2.0 * (1.0 - self.kr) * pr;
        let b = luma + 2.0 * (1.0 - self.kb) * pb;
        let kg = 1.0 - self.kr - self.kb;
        let g = (luma - self.kr * r - self.kb * b) / kg;
        let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;

        [byte(b), byte(g), byte(r)]
    }
}

/// A JPEG, as the width, the height and the blue, green, red and alpha bytes of its picture. None
/// when it cannot be read, as a frame of a camera now and then cannot.
pub fn decode_jpeg(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(data), ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);

    let picture = reader.decode().ok()?;
    let mut rgba = picture.into_rgba8();
    let (width, height) = rgba.dimensions();

    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
        pixel.0[3] = 255;
    }

    Some((width, height, rgba.into_raw()))
}

/// A PNG file of a picture given as blue, green, red and alpha bytes.
pub fn encode_png(bgra: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }

    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;

    if bgra.len() != expected {
        return None;
    }

    let mut rgba = bgra.to_vec();

    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }

    let mut file = Vec::new();

    image::codecs::png::PngEncoder::new(&mut file)
        .write_image(&rgba, width, height, ExtendedColorType::Rgba8)
        .ok()?;

    Some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(format: PixelFormat, w: u32, h: u32, pixels: Vec<u8>, full: bool) -> VideoFrame {
        VideoFrame {
            source: 1,
            frame_id: 1,
            width: w,
            height: h,
            format,
            matrix: YuvMatrix::Bt601,
            full_range: full,
            pixels: pixels.into(),
            external: None,
        }
    }

    /// Four pixels of one colour in each layout.
    fn flat(format: PixelFormat, y: u8, cb: u8, cr: u8, full: bool) -> VideoFrame {
        let pixels = match format {
            PixelFormat::Nv12 => vec![y, y, y, y, cb, cr],
            PixelFormat::I420 => vec![y, y, y, y, cb, cr],
            PixelFormat::Yuy2 => vec![y, cb, y, cr, y, cb, y, cr],
            PixelFormat::Bgra => unreachable!(),
        };

        frame(format, 2, 2, pixels, full)
    }

    #[test]
    fn limited_range_white_and_black_reach_the_ends_in_every_layout() {
        for format in [PixelFormat::Nv12, PixelFormat::I420, PixelFormat::Yuy2] {
            let white = frame_to_bgra(&flat(format, 235, 128, 128, false)).unwrap();
            let black = frame_to_bgra(&flat(format, 16, 128, 128, false)).unwrap();

            assert!(
                white.iter().all(|byte| *byte == 255),
                "{format:?} {white:?}"
            );
            assert_eq!(&black[..4], [0, 0, 0, 255], "{format:?}");
            assert_eq!(black.len(), 16);
        }
    }

    #[test]
    fn full_range_uses_the_whole_of_a_byte() {
        let white = frame_to_bgra(&flat(PixelFormat::Nv12, 255, 128, 128, true)).unwrap();
        let grey = frame_to_bgra(&flat(PixelFormat::Nv12, 128, 128, 128, true)).unwrap();

        assert_eq!(&white[..4], [255, 255, 255, 255]);
        assert_eq!(&grey[..4], [128, 128, 128, 255]);
    }

    #[test]
    fn bt601_red_and_the_matrix_it_is_read_with_matter() {
        // Studio red in BT.601: Y 81, Cb 90, Cr 240.
        let red = frame_to_bgra(&flat(PixelFormat::I420, 81, 90, 240, false)).unwrap();

        assert!(red[0] <= 2 && red[1] <= 2 && red[2] >= 253, "{red:?}");

        // Read as BT.709 the same bytes are another red.
        let mut as_709 = flat(PixelFormat::I420, 81, 90, 240, false);

        as_709.matrix = YuvMatrix::Bt709;

        let other = frame_to_bgra(&as_709).unwrap();

        assert_ne!(red[..3], other[..3]);
    }

    #[test]
    fn every_pixel_reads_the_chroma_of_its_block_and_yuy2_takes_each_pixel_of_a_pair() {
        // 4 by 2 NV12: the left block is blue-ish and the right one is red-ish.
        let mut pixels = vec![128_u8; 8];

        pixels.extend([240, 128, 128, 240]);

        let nv12 = frame_to_bgra(&frame(PixelFormat::Nv12, 4, 2, pixels, true)).unwrap();

        assert!(nv12[0] > nv12[2], "left is blue: {:?}", &nv12[..4]);
        assert!(nv12[8 + 2] > nv12[8], "right is red: {:?}", &nv12[8..12]);
        // The second row of the same block, with the same luma, is the same colour.
        assert_eq!(nv12[..4], nv12[16..20]);

        // Two pixels of different luma that share their chroma.
        let yuy2 = frame_to_bgra(&frame(
            PixelFormat::Yuy2,
            2,
            1,
            vec![60, 128, 200, 128],
            true,
        ))
        .unwrap();

        assert_eq!(yuy2[0], 60);
        assert_eq!(yuy2[4], 200);
    }

    #[test]
    fn bgra_passes_through_with_its_alpha_made_opaque() {
        let out = frame_to_bgra(&frame(PixelFormat::Bgra, 1, 1, vec![1, 2, 3, 9], false)).unwrap();

        assert_eq!(out, [1, 2, 3, 255]);
    }

    #[test]
    fn a_frame_that_cannot_be_drawn_has_no_picture() {
        assert!(frame_to_bgra(&frame(PixelFormat::Nv12, 4, 4, vec![0; 5], false)).is_none());
    }

    #[test]
    fn a_picture_survives_the_png_it_is_saved_as() {
        let bgra = vec![10, 20, 30, 255, 40, 50, 60, 255];
        let file = encode_png(&bgra, 2, 1).unwrap();

        assert_eq!(&file[1..4], b"PNG");

        let back = image::load_from_memory_with_format(&file, ImageFormat::Png)
            .unwrap()
            .into_rgba8();

        assert_eq!(back.dimensions(), (2, 1));
        assert_eq!(back.as_raw(), &[30, 20, 10, 255, 60, 50, 40, 255]);
        assert!(encode_png(&bgra, 3, 1).is_none());
        assert!(encode_png(&[], 0, 0).is_none());
    }

    #[cfg(feature = "image-jpeg")]
    #[test]
    fn a_jpeg_is_a_picture_of_about_the_colour_it_was_made_from() {
        let mut file = Vec::new();
        let rgb = image::RgbImage::from_pixel(16, 8, image::Rgb([200, 40, 40]));

        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 95)
            .write_image(rgb.as_raw(), 16, 8, ExtendedColorType::Rgb8)
            .unwrap();

        let (width, height, bgra) = decode_jpeg(&file).unwrap();

        assert_eq!((width, height), (16, 8));
        assert_eq!(bgra.len(), 16 * 8 * 4);
        assert!(
            bgra[2].abs_diff(200) < 12 && bgra[0].abs_diff(40) < 12,
            "{:?}",
            &bgra[..4]
        );
        assert_eq!(bgra[3], 255);
        assert!(decode_jpeg(b"not a jpeg").is_none());
        assert!(decode_jpeg(&file[..20]).is_none());
        assert!(encode_png(&[], 0x8000_0000, 0x8000_0000).is_none());
        assert!(encode_png(&[], 0, 10).is_none());
    }
}
