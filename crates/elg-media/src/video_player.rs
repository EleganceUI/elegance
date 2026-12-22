//! A video and its playback.

use crate::backend::{EngineHost, MediaBackend, NO_VIDEO, VideoEngine, media_backend};
use crate::feed::VideoFeed;
use crate::remote::Remote;
use elg_geometry::Size;
use elg_reactive::{Binding, Timer, every, without_scope};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

/// How often the position is read from the engine while a video plays, in seconds.
const POSITION_INTERVAL: f64 = 0.1;

/// A video and its playback. Copies control the same video, which stops when the last copy and
/// the last view that shows it are gone. Make it on the UI thread. It opens paused at the start,
/// loading goes on in the background, and what goes wrong is in [`error`](Self::error).
#[derive(Clone)]
pub struct VideoPlayer {
    inner: Rc<PlayerInner>,
}

struct PlayerInner {
    feed: VideoFeed,
    engine: RefCell<Option<Box<dyn VideoEngine>>>,
    playing: Remote<bool>,
    ready: Remote<bool>,
    time: Remote<f64>,
    duration: Remote<f64>,
    volume: Remote<f32>,
    muted: Remote<bool>,
    looping: Remote<bool>,
    error: Remote<String>,
    /// Reads the position while it plays.
    ticker: RefCell<Option<Timer>>,
}

impl Drop for PlayerInner {
    fn drop(&mut self) {
        if let Some(timer) = self.ticker.get_mut().take() {
            timer.cancel();
        }
    }
}

/// A file path made absolute, or a URL as it is.
fn url_of(source: &str) -> String {
    if source.contains("://") {
        return source.to_owned();
    }

    std::path::absolute(source)
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|_| source.to_owned())
}

impl VideoPlayer {
    /// A player of a file, by its path (relative to the working directory or absolute), or of an
    /// `http` or `https` URL.
    pub fn new(source: &str) -> Self {
        match media_backend() {
            Some(backend) => Self::with_backend(&backend, source),
            None => Self::unavailable(NO_VIDEO),
        }
    }

    /// A player of a file.
    pub fn file(file: impl AsRef<Path>) -> Self {
        Self::new(&file.as_ref().to_string_lossy())
    }

    /// A player of `backend`, which is what tests give.
    pub fn with_backend(backend: &Arc<dyn MediaBackend>, source: &str) -> Self {
        let player = Self::unavailable("");
        let inner = &player.inner;
        let host = EngineHost {
            frames: inner.feed.sender(),
            playing: inner.playing.setter(),
            error: inner.error.setter(),
            ready: Some(inner.ready.setter()),
            duration: Some(inner.duration.setter()),
        };

        match backend.open_video(&url_of(source), host) {
            Ok(engine) => *inner.engine.borrow_mut() = Some(engine),
            Err(message) => inner.error.set(message),
        }

        player
    }

    /// A player that has nothing to play with: it only keeps what it is told.
    fn unavailable(error: &str) -> Self {
        let (playing, ready, muted, looping) = (
            Remote::new(false),
            Remote::new(false),
            Remote::new(false),
            Remote::new(false),
        );

        Self {
            inner: Rc::new(PlayerInner {
                feed: VideoFeed::new(),
                engine: RefCell::new(None),
                playing,
                ready,
                time: Remote::new(0.0),
                duration: Remote::new(0.0),
                volume: Remote::new(1.0),
                muted,
                looping,
                error: Remote::new(error.to_owned()),
                ticker: RefCell::new(None),
            }),
        }
    }

    /// Starts or resumes playing.
    pub fn play(&self) {
        let inner = &self.inner;

        if inner.engine.borrow().is_none() {
            return;
        }

        inner.playing.set(true);

        if let Some(engine) = inner.engine.borrow_mut().as_mut() {
            engine.play();
        }

        self.start_ticker();
    }

    /// Pauses, keeping the position.
    pub fn pause(&self) {
        let inner = &self.inner;
        let paused = {
            let mut slot = inner.engine.borrow_mut();

            if let Some(engine) = slot.as_mut() {
                engine.pause();
                true
            } else {
                false
            }
        };

        if paused {
            inner.playing.set(false);
        }

        // The position where it stopped, which is the last the timer reads.
        tick(inner);

        if let Some(timer) = inner.ticker.borrow_mut().take() {
            timer.cancel();
        }
    }

    /// Pauses while playing, plays otherwise.
    pub fn toggle(&self) {
        if self.inner.playing.peek() {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Pauses and goes back to the start.
    pub fn stop(&self) {
        self.pause();
        self.seek(0.0);
    }

    /// Moves the position to `seconds` from the start; below 0, or not a number, is the start, and
    /// infinity is the end.
    pub fn seek(&self, seconds: f64) {
        let inner = &self.inner;
        let seconds = if seconds.is_nan() {
            0.0
        } else if seconds == f64::INFINITY {
            // As far as it goes.
            inner.duration.peek()
        } else {
            seconds.max(0.0)
        };

        let sought = {
            let mut slot = inner.engine.borrow_mut();

            if let Some(engine) = slot.as_mut() {
                engine.seek(seconds);
                true
            } else {
                false
            }
        };

        if sought {
            inner.time.set(seconds);
        }
    }

    /// Sets the volume, from 0 to 1: above or below is the end it is past. A number that is not
    /// one is ignored.
    pub fn set_volume(&self, volume: f32) {
        if volume.is_nan() {
            return;
        }

        let volume = volume.clamp(0.0, 1.0);

        if let Some(engine) = self.inner.engine.borrow_mut().as_mut() {
            engine.set_volume(volume);
        }

        self.inner.volume.set(volume);
    }

    /// Turns the sound off, or on again at the volume it had.
    pub fn set_muted(&self, muted: bool) {
        if let Some(engine) = self.inner.engine.borrow_mut().as_mut() {
            engine.set_muted(muted);
        }

        self.inner.muted.set(muted);
    }

    /// Whether playing past the end starts over.
    pub fn set_looping(&self, looping: bool) {
        if let Some(engine) = self.inner.engine.borrow_mut().as_mut() {
            engine.set_looping(looping);
        }

        self.inner.looping.set(looping);
    }

    /// Whether it is playing. This and the reads below are tracked by effects and computed values.
    pub fn is_playing(&self) -> bool {
        self.inner.playing.get()
    }

    /// Whether the duration and the size are known.
    pub fn is_ready(&self) -> bool {
        self.inner.ready.get()
    }

    /// The position, in seconds.
    pub fn time(&self) -> f64 {
        self.inner.time.get()
    }

    /// The length, in seconds; 0 until it is known.
    pub fn duration(&self) -> f64 {
        self.inner.duration.get()
    }

    /// The size of the picture in pixels; zero until it is known.
    pub fn natural_size(&self) -> Size {
        self.inner.feed.size()
    }

    /// The volume, from 0 to 1.
    pub fn volume(&self) -> f32 {
        self.inner.volume.get()
    }

    pub fn is_muted(&self) -> bool {
        self.inner.muted.get()
    }

    pub fn is_looping(&self) -> bool {
        self.inner.looping.get()
    }

    /// Why it cannot play (a format it cannot read, a file that is not there, a network failure),
    /// or an empty text.
    pub fn error(&self) -> String {
        self.inner.error.get()
    }

    /// The position as a fraction of the length, 0 until the length is known; writing seeks.
    pub fn progress_binding(&self) -> Binding<f32> {
        let (read, write) = (self.clone(), self.clone());

        Binding::new(
            move || {
                let length = read.duration();

                if length > 0.0 {
                    (read.time() / length).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                }
            },
            move |progress| {
                let length = write.inner.duration.peek();

                write.seek(f64::from(progress) * length);
            },
        )
    }

    /// The volume as a number that writing sets, for a slider.
    pub fn volume_binding(&self) -> Binding<f32> {
        let (read, write) = (self.clone(), self.clone());

        Binding::new(
            move || read.volume(),
            move |volume| write.set_volume(volume),
        )
    }

    /// Where its frames are, for the view that shows it.
    pub fn feed(&self) -> &VideoFeed {
        &self.inner.feed
    }

    /// Reads the position from the engine every tenth of a second while it plays, and stops when it
    /// does not any more: when it was paused, or the video ended and the engine said so.
    fn start_ticker(&self) {
        let mut ticker = self.inner.ticker.borrow_mut();

        if ticker.as_ref().is_some_and(Timer::active) {
            return;
        }

        let weak = Rc::downgrade(&self.inner);
        let own: Rc<RefCell<Option<Timer>>> = Rc::default();
        let handle = own.clone();

        let timer = without_scope(|| {
            every(POSITION_INTERVAL, move || {
                let stop = match weak.upgrade() {
                    Some(inner) => tick(&inner),
                    None => true,
                };

                if stop && let Some(timer) = handle.borrow().as_ref() {
                    timer.cancel();
                }
            })
        });

        *own.borrow_mut() = Some(timer.clone());
        *ticker = Some(timer);
    }
}

/// One look at the position. True when it is not playing and the timer is not needed.
fn tick(inner: &PlayerInner) -> bool {
    let position = inner
        .engine
        .borrow()
        .as_ref()
        .and_then(|engine| engine.position())
        .filter(|position| position.is_finite());

    if let Some(position) = position {
        inner.time.set(position.max(0.0));
    }

    !inner.playing.peek()
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_core::ui_tasks::run_ui_tasks;
    use elg_reactive::run_due_timers;
    use std::sync::Mutex;

    /// What the fake engine was asked, in order, and what it answers.
    #[derive(Default)]
    struct Log {
        asked: Mutex<Vec<String>>,
        position: Mutex<Option<f64>>,
        url: Mutex<String>,
        host: Mutex<Option<EngineHost>>,
    }

    struct Fake {
        log: Arc<Log>,
    }

    impl VideoEngine for Fake {
        fn play(&mut self) {
            self.log.asked.lock().unwrap().push("play".to_owned());
        }

        fn pause(&mut self) {
            self.log.asked.lock().unwrap().push("pause".to_owned());
        }

        fn seek(&mut self, seconds: f64) {
            self.log
                .asked
                .lock()
                .unwrap()
                .push(format!("seek {seconds}"));
        }

        fn set_volume(&mut self, volume: f32) {
            self.log
                .asked
                .lock()
                .unwrap()
                .push(format!("volume {volume}"));
        }

        fn set_muted(&mut self, muted: bool) {
            self.log
                .asked
                .lock()
                .unwrap()
                .push(format!("muted {muted}"));
        }

        fn set_looping(&mut self, looping: bool) {
            self.log
                .asked
                .lock()
                .unwrap()
                .push(format!("looping {looping}"));
        }

        fn position(&self) -> Option<f64> {
            *self.log.position.lock().unwrap()
        }
    }

    struct Backend {
        log: Arc<Log>,
    }

    impl MediaBackend for Backend {
        fn open_video(
            &self,
            source: &str,
            host: EngineHost,
        ) -> Result<Box<dyn VideoEngine>, String> {
            *self.log.url.lock().unwrap() = source.to_owned();
            *self.log.host.lock().unwrap() = Some(host);

            Ok(Box::new(Fake {
                log: self.log.clone(),
            }))
        }
    }

    fn player() -> (VideoPlayer, Arc<Log>) {
        let log = Arc::new(Log::default());
        let backend: Arc<dyn MediaBackend> = Arc::new(Backend { log: log.clone() });

        (VideoPlayer::with_backend(&backend, "clip.mp4"), log)
    }

    fn asked(log: &Log) -> Vec<String> {
        std::mem::take(&mut *log.asked.lock().unwrap())
    }

    #[test]
    fn a_player_opens_paused_and_a_file_is_asked_for_by_its_full_path_and_a_url_as_it_is() {
        let (player, log) = player();

        assert!(!player.is_playing());
        assert!(!player.is_ready());
        assert_eq!(player.error(), "");
        assert_eq!((player.time(), player.duration()), (0.0, 0.0));
        assert!(Path::new(&*log.url.lock().unwrap()).is_absolute());
        assert!(log.url.lock().unwrap().ends_with("clip.mp4"));

        let backend: Arc<dyn MediaBackend> = Arc::new(Backend { log: log.clone() });
        let _remote = VideoPlayer::with_backend(&backend, "https://example.com/a.mp4");

        assert_eq!(*log.url.lock().unwrap(), "https://example.com/a.mp4");
    }

    #[test]
    fn what_a_player_is_asked_goes_to_the_engine_and_shows_at_once() {
        let (player, log) = player();

        player.play();

        assert!(player.is_playing());

        player.toggle();

        assert!(!player.is_playing());

        player.toggle();
        player.set_muted(true);
        player.set_looping(true);
        player.seek(4.0);

        assert!(player.is_playing() && player.is_muted() && player.is_looping());
        assert_eq!(player.time(), 4.0);

        player.stop();

        assert!(!player.is_playing());
        assert_eq!(player.time(), 0.0);
        assert_eq!(
            asked(&log),
            [
                "play",
                "pause",
                "play",
                "muted true",
                "looping true",
                "seek 4",
                "pause",
                "seek 0"
            ]
        );

        // Copies control the same video.
        let copy = player.clone();

        copy.play();

        assert!(player.is_playing());
    }

    #[test]
    fn the_volume_is_held_to_0_and_1_and_not_a_number_is_ignored() {
        let (player, log) = player();

        player.set_volume(3.0);

        assert_eq!(player.volume(), 1.0);

        player.set_volume(-1.0);

        assert_eq!(player.volume(), 0.0);

        player.set_volume(0.25);
        player.set_volume(f32::NAN);

        assert_eq!(player.volume(), 0.25);
        assert_eq!(asked(&log), ["volume 1", "volume 0", "volume 0.25"]);
    }

    #[test]
    fn a_seek_below_zero_or_to_nothing_is_the_start() {
        let (player, log) = player();

        player.seek(-5.0);
        player.seek(f64::NAN);
        player.seek(f64::INFINITY);

        assert_eq!(asked(&log), ["seek 0", "seek 0", "seek 0"]);
    }

    #[test]
    fn a_player_with_no_backend_says_so_but_keeps_its_volume_and_flags() {
        let player = VideoPlayer::new("clip.mp4");

        assert_eq!(
            player.error(),
            "video playback isn't available on this system"
        );

        player.play();
        player.seek(4.0);
        player.set_volume(3.0);
        player.set_muted(true);
        player.set_looping(true);

        assert!(!player.is_playing());
        assert_eq!(player.time(), 0.0);
        assert_eq!(player.volume(), 1.0);
        assert!(player.is_muted() && player.is_looping());
        assert_eq!(player.progress_binding().get(), 0.0);

        // Seeking with no length known is harmless.
        player.progress_binding().set(0.5);
    }

    #[test]
    fn what_the_engine_learns_from_another_thread_shows_when_the_ui_thread_runs_its_tasks() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let (player, log) = player();
        let host = log.host.lock().unwrap().clone().unwrap();

        std::thread::spawn(move || {
            host.set_duration(90.0);
            host.set_ready();
            host.set_error("can't play this video");
        })
        .join()
        .unwrap();
        run_ui_tasks();

        assert!(player.is_ready());
        assert_eq!(player.duration(), 90.0);
        assert_eq!(player.error(), "can't play this video");
    }

    #[test]
    fn the_progress_is_the_position_over_the_length_and_writing_it_seeks() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let (player, log) = player();
        let host = log.host.lock().unwrap().clone().unwrap();
        let progress = player.progress_binding();

        host.set_duration(80.0);
        run_ui_tasks();
        progress.set(0.25);

        assert_eq!(player.time(), 20.0);
        assert_eq!(progress.get(), 0.25);
        assert_eq!(asked(&log), ["seek 20"]);

        // Past the end, the picture is full and no more.
        player.seek(500.0);

        assert_eq!(progress.get(), 1.0);
    }

    #[test]
    fn while_it_plays_the_position_is_read_from_the_engine_and_the_timer_ends_when_it_stops() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let (player, log) = player();
        let mut now = elg_core::seconds_now();

        player.play();
        *log.position.lock().unwrap() = Some(2.5);
        now += 1.0;
        run_due_timers(now);

        assert_eq!(player.time(), 2.5);

        *log.position.lock().unwrap() = Some(3.0);
        now += 1.0;
        run_due_timers(now);

        assert_eq!(player.time(), 3.0);

        // Pausing reads the position where it stopped, and nothing is read after.
        *log.position.lock().unwrap() = Some(3.5);
        player.pause();
        *log.position.lock().unwrap() = Some(9.0);
        now += 1.0;
        run_due_timers(now);

        assert_eq!(player.time(), 3.5);

        // And the timer is finished: starting again makes a new one that reads again.
        player.play();
        now += 1.0;
        run_due_timers(now);

        assert_eq!(player.time(), 9.0);

        player.pause();
        now += 1.0;
        run_due_timers(now);
    }

    #[test]
    fn a_video_that_ends_by_itself_stops_the_timer_after_one_last_reading() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let (player, log) = player();
        let host = log.host.lock().unwrap().clone().unwrap();
        let mut now = elg_core::seconds_now();

        player.play();
        host.set_playing(false);
        *log.position.lock().unwrap() = Some(60.0);
        run_ui_tasks();

        assert!(!player.is_playing());

        now += 1.0;
        run_due_timers(now);

        assert_eq!(player.time(), 60.0);

        *log.position.lock().unwrap() = Some(1.0);
        now += 1.0;
        run_due_timers(now);

        assert_eq!(player.time(), 60.0, "the timer is over");
    }

    #[test]
    fn a_player_that_is_dropped_ends_its_timer() {
        let _tasks = crate::UI_TASKS.lock().unwrap_or_else(|e| e.into_inner());
        let (player, _log) = player();

        player.play();

        let ticker = player.inner.ticker.borrow().clone().unwrap();

        assert!(ticker.active());

        drop(player);

        assert!(!ticker.active());
    }
}
