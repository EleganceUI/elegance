//! Raster images: what is known of one without decoding it, decoding within limits, and where an
//! image comes from.

use elg_core::Error;
use elg_render::display::Image as Pixels;
use image::metadata::Orientation;
use image::{ImageDecoder, ImageReader};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// What is known of an image without decoding it: its size as it is shown, with its orientation
/// applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    pub width: u32,
    pub height: u32,
}

/// What an image may be: no more pixels than `max_pixels`, which is checked before it is decoded,
/// and decoded no larger than `max_side` on its longer side, by scaling it down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageLimits {
    pub max_pixels: u64,
    pub max_side: u32,
}

impl ImageLimits {
    pub const DEFAULT_MAX_PIXELS: u64 = 1 << 27;
    pub const DEFAULT_MAX_SIDE: u32 = 8192;

    /// The limits asked for, where 0 is the default.
    pub fn new(max_pixels: u64, max_side: u32) -> Self {
        Self {
            max_pixels: if max_pixels == 0 {
                Self::DEFAULT_MAX_PIXELS
            } else {
                max_pixels
            },
            max_side: if max_side == 0 {
                Self::DEFAULT_MAX_SIDE
            } else {
                max_side
            },
        }
    }
}

impl Default for ImageLimits {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

static MAX_TEXTURE_SIDE: AtomicU32 = AtomicU32::new(8192);

/// The longest side of an image that the GPU takes, which decoding never goes over. 8192 until the
/// device says otherwise.
pub fn max_texture_side() -> u32 {
    MAX_TEXTURE_SIDE.load(Ordering::Relaxed)
}

pub fn set_max_texture_side(side: u32) {
    MAX_TEXTURE_SIDE.store(side.max(1), Ordering::Relaxed);
}

fn swaps_sides(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

/// Maximum decoded buffer allocation (512 MiB) permitted before rejecting an image as too large.
const MAX_DECODED_BYTES: u64 = 512 << 20;

fn decoder_of<'a>(data: &'a [u8], limits: &ImageLimits) -> Result<impl ImageDecoder + 'a, Error> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|error| Error::resource(format!("the image can't be read: {error}")))?;
    let mut img_limits = image::Limits::default();
    img_limits.max_alloc = Some(
        limits
            .max_pixels
            .saturating_mul(4)
            .clamp(1 << 20, MAX_DECODED_BYTES),
    );
    reader.limits(img_limits);
    reader
        .into_decoder()
        .map_err(|error| Error::resource(format!("not an image that can be decoded: {error}")))
}

fn validate_dimensions(
    decoder: &mut impl ImageDecoder,
    limits: &ImageLimits,
) -> Result<(ImageInfo, Orientation), Error> {
    let (mut width, mut height) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);

    if swaps_sides(orientation) {
        std::mem::swap(&mut width, &mut height);
    }

    if width == 0 || height == 0 {
        return Err(Error::resource("the image has no pixels"));
    }

    if u64::from(width) * u64::from(height) > limits.max_pixels {
        return Err(Error::resource(format!(
            "the image is {width} x {height} pixels, more than the {} that are allowed",
            limits.max_pixels
        )));
    }

    Ok((ImageInfo { width, height }, orientation))
}

/// The size an image is shown at, read from its header. An error when it is not an image that can
/// be decoded, or has more pixels than the limit.
pub fn probe_image(data: &[u8], limits: &ImageLimits) -> Result<ImageInfo, Error> {
    let mut decoder = decoder_of(data, limits)?;
    let (info, _) = validate_dimensions(&mut decoder, limits)?;

    Ok(info)
}

/// The pixels of an image, upright, and scaled down to the limits and to what the GPU takes.
/// Thread-safe.
pub fn decode_image(data: &[u8], limits: &ImageLimits) -> Result<Arc<Pixels>, Error> {
    let mut decoder = decoder_of(data, limits)?;
    let (_, orientation) = validate_dimensions(&mut decoder, limits)?;

    let max_bytes = limits
        .max_pixels
        .saturating_mul(4)
        .clamp(1 << 20, MAX_DECODED_BYTES);
    if decoder.total_bytes() > max_bytes {
        return Err(Error::resource(format!(
            "the decoded image requires {} bytes, more than the {} allowed",
            decoder.total_bytes(),
            max_bytes
        )));
    }

    let mut decoded = image::DynamicImage::from_decoder(decoder)
        .map_err(|error| Error::resource(format!("the image can't be decoded: {error}")))?;

    decoded.apply_orientation(orientation);

    let rgba = decoded.into_rgba8();
    let (width, height) = rgba.dimensions();
    let side = limits.max_side.min(max_texture_side()).max(1);

    if width.max(height) <= side {
        return Ok(Pixels::new(width, height, rgba.into_raw()));
    }

    let scale = f64::from(side) / f64::from(width.max(height));
    let new_width = ((f64::from(width) * scale).round() as u32).max(1);
    let new_height = ((f64::from(height) * scale).round() as u32).max(1);

    Ok(Pixels::new(
        new_width,
        new_height,
        shrink(rgba.as_raw(), (width, height), (new_width, new_height)),
    ))
}

/// The pixels averaged over the part of the image each of the new ones covers, the colours
/// weighted by their opacity so that what is clear does not tint what is not.
fn shrink(rgba: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    let (w, h) = (from.0 as usize, from.1 as usize);
    let (nw, nh) = (to.0 as usize, to.1 as usize);
    let mut out = vec![0_u8; nw * nh * 4];

    for y in 0..nh {
        let y0 = ((y as u64 * h as u64) / nh as u64) as usize;
        let y1 = ((((y + 1) as u64 * h as u64) / nh as u64) as usize)
            .max(y0 + 1)
            .min(h);

        for x in 0..nw {
            let x0 = ((x as u64 * w as u64) / nw as u64) as usize;
            let x1 = ((((x + 1) as u64 * w as u64) / nw as u64) as usize)
                .max(x0 + 1)
                .min(w);
            let (mut r, mut g, mut b, mut a) = (0_u64, 0_u64, 0_u64, 0_u64);
            let mut count = 0_u64;

            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = (sy * w + sx) * 4;
                    let alpha = u64::from(rgba[p + 3]);

                    r += u64::from(rgba[p]) * alpha;
                    g += u64::from(rgba[p + 1]) * alpha;
                    b += u64::from(rgba[p + 2]) * alpha;
                    a += alpha;
                    count += 1;
                }
            }

            let o = (y * nw + x) * 4;

            // What is clear has no colour to give.
            if let Some(half) = a.checked_div(2).filter(|_| a > 0) {
                out[o] = ((r + half) / a) as u8;
                out[o + 1] = ((g + half) / a) as u8;
                out[o + 2] = ((b + half) / a) as u8;
            }

            out[o + 3] = ((a + count / 2) / count.max(1)) as u8;
        }
    }

    out
}

/// Where an image comes from: a file, or encoded bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSource {
    File(PathBuf),
    Data(Arc<[u8]>),
}

impl ImageSource {
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self::File(path.into())
    }

    pub fn data(data: impl Into<Arc<[u8]>>) -> Self {
        Self::Data(data.into())
    }

    /// The encoded bytes. A file that can't be read is a resource error that says which.
    pub fn read(&self) -> Result<Arc<[u8]>, Error> {
        match self {
            Self::Data(data) => Ok(data.clone()),
            Self::File(path) => std::fs::read(path).map(Arc::from).map_err(|error| {
                Error::resource(format!("can't read {}: {error}", path.display()))
            }),
        }
    }

    /// The pixels, within `limits`: see [`decode_image`].
    pub fn decode(&self, limits: &ImageLimits) -> Result<Arc<Pixels>, Error> {
        decode_image(&self.read()?, limits)
    }
}

impl From<PathBuf> for ImageSource {
    fn from(path: PathBuf) -> Self {
        Self::File(path)
    }
}

impl From<&Path> for ImageSource {
    fn from(path: &Path) -> Self {
        Self::File(path.to_owned())
    }
}

impl From<Vec<u8>> for ImageSource {
    fn from(data: Vec<u8>) -> Self {
        Self::Data(data.into())
    }
}

impl From<Arc<[u8]>> for ImageSource {
    fn from(data: Arc<[u8]>) -> Self {
        Self::Data(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder};

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut file = Vec::new();
        let pixels = vec![200_u8; (width * height * 4) as usize];

        image::codecs::png::PngEncoder::new(&mut file)
            .write_image(&pixels, width, height, ExtendedColorType::Rgba8)
            .unwrap();

        file
    }

    #[test]
    fn a_format_that_is_not_built_is_an_error_that_says_so_and_not_a_panic() {
        // PNM is a format that no feature turns on.
        let pnm = b"P1\n1 1\n1\n";
        let error = decode_image(pnm, &ImageLimits::default()).err().unwrap();

        assert!(
            error
                .to_string()
                .contains("not an image that can be decoded"),
            "{error}"
        );
    }

    /// The head of a JPEG file: enough for the format to be recognised.
    #[cfg(not(feature = "image-jpeg"))]
    #[test]
    fn without_the_jpeg_feature_a_jpeg_is_an_error_that_says_so() {
        let head = [0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F', 0];
        let error = decode_image(&head, &ImageLimits::default()).err().unwrap();

        assert!(
            error
                .to_string()
                .contains("not an image that can be decoded"),
            "{error}"
        );
    }

    #[test]
    fn a_source_decodes_from_data_and_from_a_file() {
        let data = ImageSource::data(png(4, 2));
        let path = std::env::temp_dir().join(format!("elg-source-{}.png", std::process::id()));

        std::fs::write(&path, png(3, 5)).unwrap();

        let from_file = ImageSource::file(&path);
        let (a, b) = (
            data.decode(&ImageLimits::default()).unwrap(),
            from_file.decode(&ImageLimits::default()).unwrap(),
        );

        assert_eq!((a.width, a.height), (4, 2));
        assert_eq!((b.width, b.height), (3, 5));

        std::fs::remove_file(path).ok();
    }

    #[test]
    fn a_source_that_is_not_there_or_not_an_image_is_a_resource_error() {
        let missing = ImageSource::file("/no/such/icon.png")
            .decode(&ImageLimits::default())
            .expect_err("an error");

        assert!(
            missing.to_string().contains("/no/such/icon.png"),
            "{missing}"
        );
        assert!(
            ImageSource::data(vec![1, 2, 3])
                .decode(&ImageLimits::default())
                .is_err()
        );
    }

    #[test]
    fn a_large_picture_is_scaled_down_to_the_side_asked_for() {
        let big = ImageSource::data(png(1000, 500));
        let small = big.decode(&ImageLimits::new(0, 256)).unwrap();

        assert_eq!((small.width, small.height), (256, 128));
    }

    #[test]
    fn sources_are_made_from_paths_and_bytes() {
        assert_eq!(
            ImageSource::from(PathBuf::from("a.png")),
            ImageSource::file("a.png")
        );
        assert_eq!(
            ImageSource::from(Path::new("a.png")),
            ImageSource::file("a.png")
        );
        assert_eq!(
            ImageSource::from(vec![1_u8, 2]),
            ImageSource::data(vec![1_u8, 2])
        );
    }
}
