//! Videos played by GStreamer, through the backend of this system: files made here, played to
//! their end, looped, and failing. They skip where the plugins that make them are missing, and fail
//! there when `ELG_MEDIA_REQUIRED=1`.
#![cfg(target_os = "linux")]

use elg_core::ui_tasks::run_ui_tasks;
use elg_geometry::Size;
use elg_media::{MediaBackend, VideoPlayer};
use elg_reactive::run_due_timers;
use elg_render::display::PixelFormat;
use gstreamer as gst;
use gstreamer::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The queue of tasks for the UI thread is the process's: the tests that run it take turns.
static QUEUE: Mutex<()> = Mutex::new(());

fn backend() -> Arc<dyn MediaBackend> {
    elg_platform::media::backend().expect("this system has a media backend")
}

/// Whether the plugins that make test videos are there. Without them the test is skipped, or fails
/// when it is asked to.
fn can_make_videos() -> bool {
    static CAN: OnceLock<bool> = OnceLock::new();

    let can = *CAN.get_or_init(|| {
        gst::init().is_ok()
            && [
                "videotestsrc",
                "theoraenc",
                "oggmux",
                "audiotestsrc",
                "vorbisenc",
            ]
            .iter()
            .all(|name| gst::ElementFactory::find(name).is_some())
    });

    if !can && std::env::var_os("ELG_MEDIA_REQUIRED").is_some() {
        panic!(
            "ELG_MEDIA_REQUIRED is set and the GStreamer plugins that make test videos are missing"
        );
    }

    if !can {
        println!("video_playback: the plugins that make test videos are missing, skipping");
    }

    can
}

/// A video of one second, 64 by 48 pixels, with a track of sound or without.
fn make_video(name: &str, with_sound: bool) -> PathBuf {
    let path = std::env::temp_dir().join(format!("elg-{}-{name}.ogv", std::process::id()));
    let sound = if with_sound {
        "audiotestsrc num-buffers=43 samplesperbuffer=1024 ! audioconvert ! vorbisenc ! mux."
    } else {
        ""
    };
    let description = format!(
        "videotestsrc num-buffers=15 ! video/x-raw,width=64,height=48,framerate=15/1 ! theoraenc \
         ! oggmux name=mux ! filesink location={} {sound}",
        path.display()
    );
    let pipeline = gst::parse::launch(&description).expect("the pipeline of a test video");

    pipeline.set_state(gst::State::Playing).unwrap();

    let bus = pipeline.bus().unwrap();
    let message = bus.timed_pop_filtered(
        gst::ClockTime::from_seconds(30),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );

    pipeline.set_state(gst::State::Null).unwrap();

    assert!(
        matches!(
            message.as_ref().map(|m| m.view()),
            Some(gst::MessageView::Eos(_))
        ),
        "the test video was not made: {message:?}"
    );

    path
}

/// Runs what the UI thread runs until `done`, which takes `seconds` at most.
fn pump_until(seconds: u64, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(seconds);

    while Instant::now() < deadline {
        run_ui_tasks();
        run_due_timers(elg_core::seconds_now());

        if done() {
            return true;
        }

        std::thread::sleep(Duration::from_millis(5));
    }

    false
}

fn open(path: &Path) -> VideoPlayer {
    VideoPlayer::with_backend(&backend(), &path.to_string_lossy())
}

#[test]
fn a_video_opens_paused_and_knows_its_length_and_the_size_of_its_picture() {
    if !can_make_videos() {
        return;
    }

    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let path = make_video("opens", false);
    let player = open(&path);

    assert!(pump_until(20, || player.is_ready()
        && player.natural_size().width > 0.0));
    assert!(!player.is_playing());
    assert_eq!(player.error(), "");
    assert_eq!(player.natural_size(), Size::new(64.0, 48.0));
    assert!(
        (player.duration() - 1.0).abs() < 0.3,
        "{}",
        player.duration()
    );

    // The first picture is there, as NV12, though it has not been played.
    let frame = player
        .feed()
        .source()
        .frame()
        .expect("the picture that prerolled");

    assert_eq!(frame.format, PixelFormat::Nv12);
    assert_eq!((frame.width, frame.height), (64, 48));
    assert_eq!(frame.pixels.len(), 64 * 48 + 64 * 24);

    std::fs::remove_file(path).ok();
}

#[test]
fn a_video_plays_to_its_end_and_stops_and_can_be_played_again() {
    if !can_make_videos() {
        return;
    }

    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let path = make_video("plays", false);
    let player = open(&path);

    assert!(pump_until(20, || player.is_ready()));

    player.play();

    assert!(player.is_playing());
    assert!(pump_until(20, || !player.is_playing()), "it did not end");
    assert!(
        (player.time() - player.duration()).abs() < 0.3,
        "{} of {}",
        player.time(),
        player.duration()
    );

    // Played again from the end, it starts at the start and ends again.
    player.play();

    assert!(player.is_playing());
    assert!(pump_until(2, || player.time() < player.duration() - 0.3
        || !player.is_playing()));
    assert!(
        pump_until(20, || !player.is_playing()),
        "it did not end the second time"
    );

    std::fs::remove_file(path).ok();
}

#[test]
fn a_video_with_sound_plays_where_there_is_no_sound_device_and_takes_the_volume_and_the_mute() {
    if !can_make_videos() {
        return;
    }

    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let path = make_video("sound", true);
    let player = open(&path);

    player.set_volume(0.3);
    player.set_muted(true);

    assert!(pump_until(20, || player.is_ready()));

    player.play();

    assert!(pump_until(20, || !player.is_playing()), "it did not end");
    assert_eq!(player.error(), "");
    assert_eq!(player.volume(), 0.3);
    assert!(player.is_muted());

    std::fs::remove_file(path).ok();
}

#[test]
fn a_video_that_loops_goes_on_past_its_end() {
    if !can_make_videos() {
        return;
    }

    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let path = make_video("loops", false);
    let player = open(&path);

    assert!(pump_until(20, || player.is_ready()));

    player.set_looping(true);
    player.play();

    // The video is a second long: after two and a half it is still playing, and has been back to
    // the start.
    let mut went_back = false;
    let mut highest = 0.0_f64;
    let start = Instant::now();

    pump_until(3, || {
        highest = highest.max(player.time());
        went_back |= highest > 0.5 && player.time() < highest - 0.4;

        start.elapsed() > Duration::from_millis(2600)
    });

    assert!(player.is_playing(), "a looping video does not stop");
    assert!(
        went_back,
        "the position never went back; the highest was {highest}"
    );

    player.pause();

    std::fs::remove_file(path).ok();
}

#[test]
fn a_file_that_is_not_there_or_not_a_video_says_so() {
    if !can_make_videos() {
        return;
    }

    let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let missing = open(Path::new("/no/such/dir/missing.ogv"));

    assert!(pump_until(20, || !missing.error().is_empty()));
    assert!(
        missing
            .error()
            .starts_with("can't play /no/such/dir/missing.ogv"),
        "{}",
        missing.error()
    );
    assert!(!missing.is_ready());

    let text = std::env::temp_dir().join(format!("elg-{}-not-a-video.ogv", std::process::id()));

    std::fs::write(&text, b"this is not a video").unwrap();

    let wrong = open(&text);

    assert!(pump_until(20, || !wrong.error().is_empty()));
    assert!(wrong.error().starts_with("can't play"), "{}", wrong.error());

    std::fs::remove_file(text).ok();
}
