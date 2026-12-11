//! Video on Linux: GStreamer's playbin decodes, plays the sound and keeps it in time, and its
//! pictures go to an appsink as NV12, which is packed and pushed to the player's feed.

use elg_core::log_warning;
use elg_media::{EngineHost, VideoEngine};
use elg_render::display::{FrameData, PixelFormat, YuvMatrix};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use gstreamer_video::prelude::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long the thread of the bus waits for a message before it looks whether it is to stop.
const BUS_WAIT: Duration = Duration::from_millis(100);

/// Starts GStreamer, once. The error says why it did not.
fn start_gstreamer() -> Result<(), String> {
    static STARTED: OnceLock<Result<(), String>> = OnceLock::new();

    STARTED
        .get_or_init(|| {
            gst::init().map_err(|error| {
                log_warning(&format!("video: GStreamer didn't start: {error}"));

                format!("video playback needs GStreamer, which didn't start: {error}")
            })
        })
        .clone()
}

/// A file path or a URL as the URI that playbin takes; none for what is neither.
fn uri_of(url: &str) -> Option<String> {
    // The player has made a file's path absolute, and what has a scheme is a URL.
    if url.contains("://") {
        return Some(url.to_owned());
    }

    gst::glib::filename_to_uri(url, None)
        .ok()
        .map(|uri| uri.to_string())
}

fn seconds_of(time: gst::ClockTime) -> f64 {
    time.nseconds() as f64 / 1e9
}

/// What the engine and the thread of its bus share.
struct Shared {
    looping: AtomicBool,
    /// It played to its end and was not asked to start over.
    ended: AtomicBool,
    stop: AtomicBool,
    /// The length in seconds, as the bits of an f64, 0 until it is known.
    duration: AtomicU64,
}

impl Shared {
    fn duration(&self) -> f64 {
        f64::from_bits(self.duration.load(Ordering::Acquire))
    }
}

/// A video as GStreamer plays it.
pub struct GstEngine {
    url: String,
    playbin: gst::Element,
    shared: Arc<Shared>,
    bus: Option<JoinHandle<()>>,
}

impl GstEngine {
    /// Opens `url`, which is a full path or a URL, paused. What goes wrong afterwards is told to
    /// `host`.
    pub fn open(url: &str, host: EngineHost) -> Result<Self, String> {
        start_gstreamer()?;

        let uri =
            uri_of(url).ok_or_else(|| format!("can't play {url}: not a valid file path or URL"))?;
        let playbin = gst::ElementFactory::make("playbin")
            .build()
            .map_err(|_| "GStreamer's playbin is missing (gst-plugins-base)".to_owned())?;
        let sink = frame_sink(host.clone())?;

        playbin.set_property("uri", &uri);
        playbin.set_property("video-sink", &sink);

        let shared = Arc::new(Shared {
            looping: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            duration: AtomicU64::new(0),
        });
        let bus = playbin
            .bus()
            .ok_or_else(|| "GStreamer has no bus for the video".to_owned())?;
        let watcher = Watcher {
            bus,
            playbin: playbin.clone(),
            shared: shared.clone(),
            host,
            url: url.to_owned(),
        };
        let thread = std::thread::Builder::new()
            .name("Elegance video".to_owned())
            .spawn(move || watcher.run())
            .map_err(|error| format!("can't play {url}: {error}"))?;

        // Paused, it prerolls, so the length and the size are known before it plays.
        if playbin.set_state(gst::State::Paused).is_err() {
            shared.stop.store(true, Ordering::Release);

            let _ = thread.join();

            return Err(format!("can't play {url}"));
        }

        Ok(Self {
            url: url.to_owned(),
            playbin,
            shared,
            bus: Some(thread),
        })
    }
}

impl Drop for GstEngine {
    fn drop(&mut self) {
        // Stopping the pipeline ends its streaming threads, and with them the callbacks of the
        // sink, which hold the host: none runs after this.
        let _ = self.playbin.set_state(gst::State::Null);

        self.shared.stop.store(true, Ordering::Release);

        if let Some(thread) = self.bus.take() {
            let _ = thread.join();
        }
    }
}

impl VideoEngine for GstEngine {
    fn play(&mut self) {
        if self.shared.ended.load(Ordering::Acquire) {
            self.seek(0.0);
        }

        let _ = self.playbin.set_state(gst::State::Playing);
    }

    fn pause(&mut self) {
        let _ = self.playbin.set_state(gst::State::Paused);
    }

    fn seek(&mut self, seconds: f64) {
        self.shared.ended.store(false, Ordering::Release);

        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        let target = gst::ClockTime::from_nseconds((seconds * 1e9) as u64);

        let _ = self
            .playbin
            .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, target);
    }

    fn set_volume(&mut self, volume: f32) {
        self.playbin
            .set_property("volume", f64::from(volume.clamp(0.0, 1.0)));
    }

    fn set_muted(&mut self, muted: bool) {
        self.playbin.set_property("mute", muted);
    }

    fn set_looping(&mut self, looping: bool) {
        self.shared.looping.store(looping, Ordering::Release);
    }

    fn position(&self) -> Option<f64> {
        if self.shared.ended.load(Ordering::Acquire) {
            return Some(self.shared.duration());
        }

        self.playbin
            .query_position::<gst::ClockTime>()
            .map(seconds_of)
    }
}

impl std::fmt::Debug for GstEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GstEngine").field("url", &self.url).finish()
    }
}

/// The sink that takes the pictures: NV12, one at a time, in time with the sound, and the pictures
/// that come while one is being taken are dropped. Each picture is packed and pushed to the feed on
/// the thread that decodes it.
fn frame_sink(host: EngineHost) -> Result<gst_app::AppSink, String> {
    let caps = gst::Caps::builder("video/x-raw")
        .field("format", "NV12")
        .build();
    let for_preroll = host.clone();
    let callbacks = gst_app::AppSinkCallbacks::builder()
        // The picture shown while it is paused: the first, and after a seek.
        .new_preroll(move |sink| {
            let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?;

            push_sample(&for_preroll, &sample);

            Ok(gst::FlowSuccess::Ok)
        })
        .new_sample(move |sink| {
            let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;

            push_sample(&host, &sample);

            Ok(gst::FlowSuccess::Ok)
        })
        .build();

    Ok(gst_app::AppSink::builder()
        .caps(&caps)
        .sync(true)
        .max_buffers(1)
        .drop(true)
        .callbacks(callbacks)
        .build())
}

/// Packs the picture of a sample and gives it to the feed. A sample that is not NV12, or that
/// cannot be mapped, is let go.
fn push_sample(host: &EngineHost, sample: &gst::Sample) {
    if let Some(frame) = frame_of(sample) {
        host.frames().push_data(frame);
    }
}

fn frame_of(sample: &gst::Sample) -> Option<FrameData> {
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;

    if info.format() != gst_video::VideoFormat::Nv12 {
        return None;
    }

    let mapped =
        gst_video::VideoFrameRef::from_buffer_ref_readable(sample.buffer()?, &info).ok()?;
    let strides = mapped.plane_stride();
    let pixels = pack_nv12(
        mapped.plane_data(0).ok()?,
        strides[0] as usize,
        mapped.plane_data(1).ok()?,
        strides[1] as usize,
        info.width() as usize,
        info.height() as usize,
    )?;
    let colorimetry = info.colorimetry();

    Some(FrameData {
        format: PixelFormat::Nv12,
        width: info.width(),
        height: info.height(),
        pixels: pixels.into(),
        matrix: Some(
            if colorimetry.matrix() == gst_video::VideoColorMatrix::Bt601 {
                YuvMatrix::Bt601
            } else {
                YuvMatrix::Bt709
            },
        ),
        full_range: colorimetry.range() == gst_video::VideoColorRange::Range0_255,
    })
}

/// The two planes of an NV12 picture, each with the stride it has, as one packed picture with none.
/// None when a plane is too short for its rows.
pub fn pack_nv12(
    luma: &[u8],
    luma_stride: usize,
    chroma: &[u8],
    chroma_stride: usize,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    let chroma_rows = height.div_ceil(2);
    let chroma_width = width.div_ceil(2) * 2;
    let mut out = Vec::with_capacity(width * height + chroma_width * chroma_rows);

    for (plane, stride, rows, bytes) in [
        (luma, luma_stride, height, width),
        (chroma, chroma_stride, chroma_rows, chroma_width),
    ] {
        if stride < bytes {
            return None;
        }

        for row in 0..rows {
            let start = row.checked_mul(stride)?;

            out.extend_from_slice(plane.get(start..start.checked_add(bytes)?)?);
        }
    }

    Some(out)
}

/// Reads the bus of a pipeline on a thread of its own and tells the host what it says.
struct Watcher {
    bus: gst::Bus,
    playbin: gst::Element,
    shared: Arc<Shared>,
    host: EngineHost,
    url: String,
}

impl Watcher {
    fn run(self) {
        while !self.shared.stop.load(Ordering::Acquire) {
            let Some(message) = self
                .bus
                .timed_pop(gst::ClockTime::from_mseconds(BUS_WAIT.as_millis() as u64))
            else {
                continue;
            };

            self.handle(&message);
        }
    }

    fn handle(&self, message: &gst::Message) {
        use gst::MessageView;

        match message.view() {
            MessageView::Error(error) => {
                let what = error.error();

                log_warning(&format!("video: {what}"));
                self.host
                    .set_error(format!("can't play {}: {what}", self.url));
                self.host.set_playing(false);
            }
            MessageView::Eos(_) => self.end(),
            MessageView::AsyncDone(_) | MessageView::DurationChanged(_) => self.measure(),
            _ => {}
        }
    }

    /// It played to its end: it starts over if it is asked to, and otherwise stops.
    fn end(&self) {
        if self.shared.looping.load(Ordering::Acquire) {
            let _ = self.playbin.seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::ClockTime::ZERO,
            );

            return;
        }

        self.shared.ended.store(true, Ordering::Release);
        self.host.set_playing(false);
    }

    /// The length is known, and so the video is ready.
    fn measure(&self) {
        if let Some(length) = self.playbin.query_duration::<gst::ClockTime>() {
            let seconds = seconds_of(length);

            self.shared
                .duration
                .store(seconds.to_bits(), Ordering::Release);
            self.host.set_duration(seconds);
            self.host.set_ready();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_with_padding_are_packed_in_both_planes() {
        // 3 by 2: luma rows of 3 in a stride of 4, and one row of chroma of 4 bytes (two pairs).
        let luma = [1, 2, 3, 0, 4, 5, 6, 0];
        let chroma = [7, 8, 9, 10, 0, 0];

        assert_eq!(
            pack_nv12(&luma, 4, &chroma, 6, 3, 2).unwrap(),
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
        );
    }

    #[test]
    fn a_plane_that_is_too_short_or_a_stride_below_the_row_is_refused() {
        assert!(pack_nv12(&[0; 5], 3, &[0; 4], 4, 3, 2).is_none());
        assert!(pack_nv12(&[0; 8], 2, &[0; 4], 4, 3, 2).is_none());
        assert!(pack_nv12(&[0; 6], 3, &[0; 3], 4, 3, 2).is_none());
        assert!(pack_nv12(&[], usize::MAX, &[], 4, 3, 2).is_none());
    }

    #[test]
    fn a_path_and_a_url_are_what_playbin_takes() {
        assert!(start_gstreamer().is_ok());
        assert_eq!(
            uri_of("https://example.com/a.mp4").unwrap(),
            "https://example.com/a.mp4"
        );
        assert_eq!(uri_of("/tmp/a b.ogv").unwrap(), "file:///tmp/a%20b.ogv");
        // A path that is not absolute is not one that a file URI can name.
        assert!(uri_of("relative.ogv").is_none());
        assert!(uri_of("").is_none());
    }
}
