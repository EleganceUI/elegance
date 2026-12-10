//! Raster images from files and data: what is known of one without decoding it, decoding within
//! limits, and the assets that views share while they are on screen.

use elg_core::ui_tasks::post_ui_task;
use elg_core::{Error, log_warning};
use elg_display::Image as Pixels;
use elg_reactive::{State, without_scope};
use image::metadata::Orientation;
use image::{ImageDecoder, ImageReader};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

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

fn decoder_of(data: &[u8]) -> Result<impl ImageDecoder + '_, Error> {
    ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|error| Error::resource(format!("the image can't be read: {error}")))?
        .into_decoder()
        .map_err(|error| Error::resource(format!("not an image that can be decoded: {error}")))
}

/// The size an image is shown at, read from its header. An error when it is not an image that can
/// be decoded, or has more pixels than the limit.
pub fn probe_image(data: &[u8], limits: &ImageLimits) -> Result<ImageInfo, Error> {
    let mut decoder = decoder_of(data)?;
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

    Ok(ImageInfo { width, height })
}

/// The pixels of an image, upright, and scaled down to the limits and to what the GPU takes.
/// Thread-safe.
pub fn decode_image(data: &[u8], limits: &ImageLimits) -> Result<Arc<Pixels>, Error> {
    probe_image(data, limits)?;

    let mut decoder = decoder_of(data)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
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
        let y0 = y * h / nh;
        let y1 = ((y + 1) * h / nh).max(y0 + 1).min(h);

        for x in 0..nw {
            let x0 = x * w / nw;
            let x1 = ((x + 1) * w / nw).max(x0 + 1).min(w);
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

/// An image that views show, shared by the views of the same source. UI thread only.
pub(crate) struct ImageAsset {
    pub info: ImageInfo,
    pub failed: bool,
    /// The pixels, once they are decoded.
    pub pixels: State<Option<Arc<Pixels>>>,
}

/// The pixels belong to no view: the views that show the asset come and go, and the first to make
/// it must not take them with it when it ends.
impl Drop for ImageAsset {
    fn drop(&mut self) {
        self.pixels.dispose();
    }
}

thread_local! {
    /// The assets that are alive, by what they are made from.
    static ASSETS: RefCell<HashMap<String, Weak<ImageAsset>>> = RefCell::new(HashMap::new());
    /// The assets by number, which what the decoder hands back is told by.
    static BY_ID: RefCell<HashMap<u64, Weak<ImageAsset>>> = RefCell::new(HashMap::new());
}

static NEXT_ASSET: AtomicU32 = AtomicU32::new(1);

type Job = Box<dyn FnOnce() + Send>;

/// A few threads decode, so that the UI thread never does.
fn decoder_threads() -> &'static Mutex<Sender<Job>> {
    static QUEUE: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();

    QUEUE.get_or_init(|| {
        let (sender, receiver) = channel::<Job>();
        let receiver = Arc::new(Mutex::new(receiver));
        let count = (std::thread::available_parallelism().map_or(1, usize::from) / 4).clamp(1, 3);

        for index in 0..count {
            let receiver = receiver.clone();

            let _ = std::thread::Builder::new()
                .name(format!("elg-image-decoder-{index}"))
                .spawn(move || {
                    loop {
                        let job = receiver.lock().ok().and_then(|queue| queue.recv().ok());

                        match job {
                            Some(job) => job(),
                            None => break,
                        }
                    }
                });
        }

        Mutex::new(sender)
    })
}

/// A number that tells the same bytes from others: FNV-1a, and the length.
fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hash = 14_695_981_039_346_656_037_u64;

    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }

    hash ^ bytes.len() as u64
}

/// Where an image comes from.
pub(crate) enum Source {
    File(PathBuf),
    Data(Arc<[u8]>),
}

/// The asset for a source: the one that is alive for the same, or a new one, whose pixels are
/// decoded in the background. A file that can't be read or is not an image gives an asset that
/// failed, and a warning in the log; it is not shared.
pub(crate) fn load_asset(source: &Source, limits: ImageLimits) -> Rc<ImageAsset> {
    let (key, name) = match source {
        Source::Data(data) => (
            format!(
                "{}x{}:data:{:016x}",
                limits.max_pixels,
                limits.max_side,
                fingerprint(data)
            ),
            "image data".to_owned(),
        ),
        Source::File(path) => {
            let absolute = std::path::absolute(path).unwrap_or_else(|_| path.clone());
            let stamp = std::fs::metadata(path)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |time| time.as_nanos());

            (
                format!(
                    "{}x{}:file:{}:{stamp}",
                    limits.max_pixels,
                    limits.max_side,
                    absolute.display()
                ),
                file_name(path),
            )
        }
    };

    if let Some(alive) = ASSETS.with(|assets| assets.borrow().get(&key).and_then(Weak::upgrade)) {
        return alive;
    }

    ASSETS.with(|assets| {
        assets
            .borrow_mut()
            .retain(|_, asset| asset.strong_count() > 0)
    });
    BY_ID.with(|assets| {
        assets
            .borrow_mut()
            .retain(|_, asset| asset.strong_count() > 0)
    });

    let failed = || {
        Rc::new(ImageAsset {
            info: ImageInfo {
                width: 0,
                height: 0,
            },
            failed: true,
            pixels: without_scope(|| State::new(None)),
        })
    };
    let bytes: Arc<[u8]> = match source {
        Source::Data(data) => data.clone(),
        Source::File(path) => match std::fs::read(path) {
            Ok(bytes) => Arc::from(bytes),
            Err(_) => {
                log_warning(&format!("Image: can't read \"{}\"", path.display()));

                return failed();
            }
        },
    };
    let info = match probe_image(&bytes, &limits) {
        Ok(info) => info,
        Err(error) => {
            log_warning(&format!("Image: {name}: {error}"));

            return failed();
        }
    };
    let id = u64::from(NEXT_ASSET.fetch_add(1, Ordering::Relaxed));
    let asset = Rc::new(ImageAsset {
        info,
        failed: false,
        pixels: without_scope(|| State::new(None)),
    });

    ASSETS.with(|assets| assets.borrow_mut().insert(key, Rc::downgrade(&asset)));
    BY_ID.with(|assets| assets.borrow_mut().insert(id, Rc::downgrade(&asset)));

    let job: Job = Box::new(move || {
        match decode_image(&bytes, &limits) {
            Ok(pixels) => post_ui_task(move || {
                // Nobody that shows it any more: nothing to give.
                let alive = BY_ID.with(|assets| assets.borrow().get(&id).and_then(Weak::upgrade));

                if let Some(asset) = alive {
                    asset.pixels.set(Some(pixels));
                }
            }),
            Err(error) => log_warning(&format!("Image: {name}: {error}")),
        }
    });

    if let Ok(sender) = decoder_threads().lock() {
        let _ = sender.send(job);
    }

    asset
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
