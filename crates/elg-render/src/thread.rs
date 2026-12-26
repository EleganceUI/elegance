//! The render thread: takes what the UI thread posts, draws each window's frame, shows it, and says
//! what became of it.

use crate::display::PixelRect;
use crate::gpu::{
    Effects, FrameOutcome as Drew, FrameRenderer, GlyphMode, GpuContext, GpuOptions, RawWindow,
    SharedAtlas, SharedBlit, Shown, SurfacePresenter,
};
use crate::{
    FrameMailbox, FrameOutcome, FrameResult, Presenter, RenderBatch, WindowFrame, WindowId,
    was_presented,
};
use elg_core::{Error, log_error, seconds_now};
use elg_text::FontLibrary;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long starting the render thread waits for its GPU device. Past it the thread is let go, and a
/// device that comes late is never used. The first device of a process loads the driver and may
/// compile what it needs, which on a busy machine or a software adapter takes seconds, so this is
/// long: it only ends a device that is not coming.
pub const START_TIMEOUT: Duration = Duration::from_secs(30);

/// How long stopping the render thread waits for it to finish, in seconds. Past it the thread is
/// let go: it holds nothing the UI thread's objects depend on.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// The stack the render thread has, as graphics drivers need a good deal.
const STACK_SIZE: usize = 8 << 20;

/// How long a window whose image could not be shown waits before it is tried again.
const RETRY_AFTER: Duration = Duration::from_millis(50);

/// How many new devices in a row that draw nothing end the render thread.
const MOST_FRUITLESS_DEVICES: u32 = 3;

/// Makes a window's presenter, on the render thread, where GPU objects are made.
pub type PresenterMaker =
    Box<dyn FnOnce(&GpuContext) -> Result<Box<dyn Presenter>, Error> + Send + 'static>;

/// What the render thread is told to do besides drawing frames.
pub enum RenderCommand {
    /// Adds a window, shown by the presenter the maker makes.
    AddWindow {
        window: WindowId,
        make_presenter: PresenterMaker,
    },
    /// Removes a window; a frame of it that is still pending is dropped.
    RemoveWindow(WindowId),
    /// Says a window is shown or hidden or minimized.
    SetVisible { window: WindowId, visible: bool },
    /// Says how often the screen the window is on refreshes, in thousandths of a hertz, which paces
    /// the frames of a window that is being resized (see `RESIZE_PACE`).
    SetRefreshRate { window: WindowId, millihertz: u32 },
    /// Says that the clock of the window system paces the window (its frame callbacks: the UI thread builds one
    /// frame for each tick of it), so that this thread has no wait of its own for the window: `RESIZE_PACE` is for a
    /// window that nothing else paces.
    SetClocked { window: WindowId, clocked: bool },
    /// Says that every image of the window—including unasked background redraws and recovery frames—is held for the
    /// thread of the window to present instead of being presented directly on this thread.
    SetHandOver { window: WindowId, hand_over: bool },
    /// Gives every window the fonts its glyph runs refer to.
    SetFonts(Arc<FontLibrary>),
    /// Says where the fields of glyphs are kept on the disk between runs, for every window, or that they are
    /// not: a field that is there is read, not made again.
    SetGlyphCache(Option<elg_text::GlyphCache>),
    /// Keeps compiled pipelines between runs as the settings say. Posted before the first frame, so
    /// that the pipelines of that frame are read from what an earlier run kept.
    SetPipelineCache(crate::gpu::PipelineCacheSettings),
}

impl RenderCommand {
    /// Adds a window shown in the window the handles name. `see_through`: what is drawn blends with
    /// what is behind the window by its alpha, as far as the system can, as a popup's does.
    pub fn add_raw_window(window: WindowId, raw: RawWindow, see_through: bool) -> Self {
        Self::AddWindow {
            window,
            make_presenter: Box::new(move |context| {
                let presenter = SurfacePresenter::new(context, raw, None)?.transparent(see_through);

                Ok(Box::new(presenter) as Box<dyn Presenter>)
            }),
        }
    }
}

struct Window {
    renderer: FrameRenderer,
    presenter: Box<dyn Presenter>,
    visible: bool,
    /// How often the screen of the window refreshes, thousandths of a hertz.
    refresh_millihertz: u32,
    /// The size of the image that was last shown, to tell a window that is being resized.
    shown_size: Option<(u32, u32)>,
    /// A window that is being resized shows its next frame no sooner than this, in seconds of
    /// `elg_core::seconds_now` (the web has no `Instant`, and no thread to wait either).
    paced_until: Option<f64>,
    /// The window system's clock paces the window, and this thread waits for nothing of its own for it.
    clocked: bool,
    /// Every image of this window is held for the UI thread to present (`RenderCommand::SetHandOver`).
    always_hand_over: bool,
    /// What the last image shown of the window took.
    timings: crate::FrameTimings,
    /// The GPU time of the window's frames, where the device tells it.
    gpu_timer: Option<crate::gpu::GpuTimer>,
    /// The newest frame the UI thread posted, for drawing again without a new one.
    last: Option<WindowFrame>,
    /// The surfaces the presenter had when the window was last drawn.
    surfaces: u64,
    /// Set when what was drawn could not be shown, so the next frame shows it even if it draws
    /// nothing of its own.
    owes_show: bool,
    /// The sequence of the newest frame that has no outcome, because it could not be shown.
    unanswered: Option<u64>,
    /// The sources of video the window drew last, each with the version it was drawn at: a source
    /// that has a newer one is drawn again without a frame from the UI thread.
    sources: Vec<(Arc<dyn crate::display::FrameSource>, u64)>,
    /// The sources that were asked to wake the thread, by their numbers.
    watching: std::collections::HashSet<u64>,
    /// When an image of the window was last shown, in seconds of `seconds_now`, and whether a frame of the UI thread
    /// showed it: what paces the window's redraws for the new frames of its sources (`source_due`).
    shown_at: Option<f64>,
    shown_by_ui: bool,
    /// A new frame of a source waits to be drawn until then, and the thread wakes for it.
    source_wait_until: Option<f64>,
}

/// The images that the render thread drew and holds for the thread of each window to present
/// ([`WindowFrame::hand_over`]): the newest of each window, which replaces one that was not taken.
type HeldImages = Mutex<HashMap<WindowId, crate::gpu::HeldImage>>;

/// How long a frame that asks for glyphs the page does not have waits for them before it is drawn
/// without the ones that are not made, so that new text is not drawn a frame or two late.
const GLYPH_FRAME_HOLD: Duration = Duration::from_millis(50);

/// Seconds on the clock of `seconds_now` as whole microseconds.
fn micros(seconds: f64) -> u64 {
    (seconds * 1_000_000.0).max(0.0) as u64
}

/// How often a screen refreshes where the window system does not say.
const DEFAULT_REFRESH_MILLIHERTZ: u32 = 60_000;

/// A window that is being resized shows a frame about once for each refresh of its screen, a little less
/// often. A new size makes a new swapchain, and a new swapchain has no frames in flight, so nothing
/// holds the thread back (what holds back a window that keeps its size is waiting for an image): left
/// alone, frames of every size are committed several times for each refresh, and the compositor,
/// which shows one commit for each refresh, queues the rest and shows the window at the sizes of
/// seconds ago, for as long as the queue takes to go.
const RESIZE_PACE: f64 = 1.15;

/// Whether `ELG_RESIZE_PACE=start` asks for the wait after a frame of a new size to be one refresh
/// counted from when the frame began, which does not add it to the time that showing the frame
/// took. It is for trying the two against each other.
fn pace_from_start() -> bool {
    static START: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

    *START.get_or_init(|| std::env::var("ELG_RESIZE_PACE").is_ok_and(|value| value == "start"))
}

/// The longest the thread waits for a window to be due.
const LONGEST_PACE: Duration = Duration::from_millis(40);

/// After a frame of the UI thread, how many refreshes the new frame of a source waits for the next one, which draws it
/// with what changed, before it is drawn on its own: a little over one, as the frames of a UI thread that is drawing
/// come about one refresh apart.
const UI_FRAME_FOLLOWS: f64 = 1.5;

impl Window {
    /// When the window is next drawn again for the new frame of a source, which is never sooner than a refresh after
    /// an image was shown: the window shows one image for each refresh at most, and two shown within one wait for the
    /// screen, which holds up the frames of the UI thread behind them (a video that is drawn while the UI thread moves
    /// something, such as a slider, showed both at half the rate of the screen). None to draw it now.
    fn source_due(&self) -> Option<f64> {
        let interval = 1000.0 / f64::from(self.refresh_millihertz.max(1));
        let shown = self.shown_at?;

        // While the UI thread is drawing, its next frame draws the source's new one with it.
        let wait = if self.shown_by_ui {
            UI_FRAME_FOLLOWS * interval
        } else {
            interval
        };

        Some(shown + wait)
    }

    /// Notes that an image of `size` was shown, and where it is not the size of the one before, that the
    /// next one is not due until a little over a refresh from now.
    fn pace_if_resized(&mut self, size: (u32, u32), started: f64) {
        let before = self.shown_size.replace(size);

        if self.clocked {
            return;
        }

        if before.is_some_and(|before| before != size) {
            let interval = RESIZE_PACE * 1000.0 / f64::from(self.refresh_millihertz.max(1));

            // Where showing an image already waits for the screen, the wait that follows is the rest of
            // the refresh, counted from the start of the frame, if asked (`ELG_RESIZE_PACE=start`).
            self.paced_until = match pace_from_start() {
                true => Some(started + interval / RESIZE_PACE),
                false => Some(seconds_now() + interval),
            };
        }
    }
}

struct Worker {
    // Fields are dropped in this order: the windows, with their surfaces, go before the device.
    windows: HashMap<WindowId, Window>,
    /// The images held for the threads of the windows; they are images of the windows' surfaces, so they go with them.
    held: Arc<HeldImages>,
    mailbox: Arc<FrameMailbox<RenderCommand>>,
    /// The glyph atlas that every window draws its text from: the fields of a glyph are made once for the
    /// device, with the fonts and the disk cache it was given.
    atlas: SharedAtlas,
    /// Shared quad pipeline reused across all windows on the current device generation.
    quads: Arc<crate::gpu::LazyQuadPipeline>,
    /// Shared blit shader and per-format pipelines reused across all windows on the current device.
    blit: SharedBlit,
    /// What a source of video calls when it has a new frame: it wakes this thread. The sources keep
    /// it weakly, so it is kept here.
    video_wake: Arc<dyn Fn() + Send + Sync>,
    /// Devices made in a row that drew nothing.
    fruitless: u32,
    turns: Arc<AtomicU64>,
    /// How many errors the device has reported, for whoever looks from another thread.
    device_errors: Arc<AtomicUsize>,
    /// What the device is, for whoever looks from another thread.
    effects: Arc<DeviceFacts>,
    failure: Option<Error>,
    /// What imports frames in GPU memory into this device, while this thread is the renderer.
    importer: Option<Arc<dyn crate::display::ExternalImporter>>,
    /// Whether a device that is lost is replaced by a new one. Replacing waits for the adapter, which
    /// a thread that must not wait cannot; there the run ends, with the loss as its error.
    recover: bool,
    /// Set during [`round`](Self::round) when at least one image was stored in `self.held`, so the
    /// UI thread is woken to present it even if no frame result was waited on.
    held_inserted: bool,
    context: GpuContext,
}

impl Worker {
    fn new(
        context: GpuContext,
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        turns: Arc<AtomicU64>,
        device_errors: Arc<AtomicUsize>,
        effects: Arc<DeviceFacts>,
        held: Arc<HeldImages>,
    ) -> Self {
        // A device lost while nothing is happening is replaced at once.
        let waking = mailbox.clone();

        context.set_loss_waker(Arc::new(move || waking.wake()));
        publish_effects(&effects, &context);

        let waking = mailbox.clone();
        let video_wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || waking.wake());

        // Fields are made in the background, and the thread is woken when one is.
        let atlas = SharedAtlas::default();
        let waking = mailbox.clone();

        atlas.set_mode(GlyphMode::Held(GLYPH_FRAME_HOLD));
        atlas.set_waker(Some(Arc::new(move || waking.wake())));

        Self {
            context,
            mailbox,
            windows: HashMap::new(),
            held,
            atlas,
            quads: Arc::new(crate::gpu::LazyQuadPipeline::default()),
            blit: SharedBlit::default(),
            video_wake,
            fruitless: 0,
            turns,
            device_errors,
            effects,
            failure: None,
            importer: None,
            recover: true,
            held_inserted: false,
        }
    }

    fn add_window(&mut self, id: WindowId, mut presenter: Box<dyn Presenter>) {
        let mut renderer = FrameRenderer::new();

        renderer.share_glyph_atlas(&self.atlas);
        renderer.share_quad_pipeline(&self.quads, self.context.generation());
        presenter.share_blit(&self.blit);

        let surfaces = presenter.surfaces_made();

        self.windows.insert(
            id,
            Window {
                renderer,
                presenter,
                visible: true,
                refresh_millihertz: DEFAULT_REFRESH_MILLIHERTZ,
                shown_size: None,
                paced_until: None,
                clocked: false,
                always_hand_over: false,
                timings: crate::FrameTimings::default(),
                gpu_timer: None,
                last: None,
                surfaces,
                owes_show: false,
                unanswered: None,
                sources: Vec::new(),
                watching: std::collections::HashSet::new(),
                shown_at: None,
                shown_by_ui: false,
                source_wait_until: None,
            },
        );
    }

    fn apply(&mut self, commands: Vec<RenderCommand>) {
        for command in commands {
            match command {
                RenderCommand::AddWindow {
                    window,
                    make_presenter,
                } => match make_presenter(&self.context) {
                    Ok(presenter) => self.add_window(window, presenter),
                    Err(error) => {
                        log_error(&format!("could not show window {}: {error}", window.0))
                    }
                },
                RenderCommand::RemoveWindow(window) => {
                    if let Ok(mut held) = self.held.lock() {
                        held.remove(&window);
                    }

                    if self.windows.remove(&window).is_some() {
                        // Drain completed GPU work and wgpu's deferred drops so the closed
                        // window's swapchain, render targets, and buffers are freed promptly.
                        // Threads that must not wait (web) use a non-blocking poll.
                        let poll = if self.recover {
                            wgpu::PollType::Wait {
                                submission_index: None,
                                timeout: Some(Duration::from_millis(100)),
                            }
                        } else {
                            wgpu::PollType::Poll
                        };
                        let _ = self.context.device.poll(poll);
                    }
                }
                RenderCommand::SetRefreshRate { window, millihertz } => {
                    if let Some(state) = self.windows.get_mut(&window) {
                        state.refresh_millihertz = millihertz.max(1);
                    }
                }
                RenderCommand::SetClocked { window, clocked } => {
                    if let Some(state) = self.windows.get_mut(&window) {
                        state.clocked = clocked;
                        state.paced_until = None;
                    }
                }
                RenderCommand::SetHandOver { window, hand_over } => {
                    if let Some(state) = self.windows.get_mut(&window) {
                        state.always_hand_over = hand_over;
                    }
                }
                RenderCommand::SetVisible { window, visible } => {
                    if let Some(state) = self.windows.get_mut(&window) {
                        // What was missed while hidden is shown when it is shown again.
                        state.owes_show |= visible && !state.visible;
                        state.visible = visible;
                    }
                }
                RenderCommand::SetFonts(fonts) => {
                    self.atlas.set_fonts(fonts);
                    for state in self.windows.values_mut() {
                        if state.last.is_some() {
                            state.owes_show = true;
                        }
                    }
                }
                RenderCommand::SetGlyphCache(cache) => {
                    self.atlas.set_cache(cache);
                    for state in self.windows.values_mut() {
                        if state.last.is_some() {
                            state.owes_show = true;
                        }
                    }
                }
                RenderCommand::SetPipelineCache(settings) => {
                    self.context.apply_pipeline_cache_settings(&settings)
                }
            }
        }
    }

    /// Draws `frame` in its window and shows it. `None` when the window is unknown or the frame
    /// could not be drawn or shown: the next one that is answers for it.
    fn draw(&mut self, id: WindowId, frame: &WindowFrame) -> Option<FrameOutcome> {
        let outcome = self.draw_window(id, frame);

        // Something was shown: the device that drew it is not one that draws nothing.
        if outcome.is_some_and(was_presented) {
            self.fruitless = 0;
        }

        outcome
    }

    fn draw_window(&mut self, id: WindowId, frame: &WindowFrame) -> Option<FrameOutcome> {
        let context = &self.context;
        let window = self.windows.get_mut(&id)?;
        let pixels = frame.pixel_size;

        // A window with no size, which is what a minimized one can be, is not drawn either.
        if !window.visible || pixels.0 == 0 || pixels.1 == 0 {
            let had_something = window.renderer.would_draw(&frame.scene, pixels);

            return Some(if had_something || frame.show_again {
                FrameOutcome::Hidden
            } else {
                FrameOutcome::NoDamage
            });
        }

        // A new surface shows nothing of what the window showed: draw the whole window again.
        let surfaces = window.presenter.surfaces_made();

        if surfaces != window.surfaces {
            window.surfaces = surfaces;
            window.renderer.invalidate();
        }

        // An image held for the thread of the window and not taken yet is let go of before the next is drawn: the next
        // replaces it, and a surface is not made again while one of its images is out. If one was discarded without
        // being presented, the swapchain must be reconfigured (Vulkan cannot discard acquired images) and the frame
        // must still be shown even if the new scene has no damage of its own.
        let discarded = self.held.lock().ok().and_then(|mut held| held.remove(&id));

        if discarded.is_some() {
            window.presenter.discarded_held();
        }

        let show_again = frame.show_again || window.owes_show || discarded.is_some();
        let hand_over = frame.hand_over || window.always_hand_over;

        // The versions of the sources are read before the frame is drawn from them: one that gets
        // a new frame meanwhile is drawn again.
        window.sources = crate::display::sources_of(&frame.scene)
            .into_iter()
            .map(|source| {
                let version = source.version();

                (source, version)
            })
            .collect();

        for (source, _) in &window.sources {
            if window.watching.insert(source.id()) {
                source.watch(&self.video_wake);
            }
        }

        let started = seconds_now();

        window.presenter.set_margin(frame.scene.background);

        if window
            .gpu_timer
            .as_ref()
            .is_none_or(|timer| !timer.fits(context))
        {
            window.gpu_timer = crate::gpu::GpuTimer::new(context);
        }

        match window.renderer.render_sized_timed(
            context,
            &frame.scene,
            pixels,
            window.gpu_timer.as_mut(),
        ) {
            Drew::Drawn(damage) => {
                let whole = damage.area() >= u64::from(pixels.0) * u64::from(pixels.1);
                let rects: &[PixelRect] = if whole { &[] } else { &damage.rects };
                let submitted = seconds_now();

                let keep = hand_over.then_some(HoldTarget {
                    held: &self.held,
                    window: id,
                    pixel_size: pixels,
                    sequence: frame.sequence,
                    inserted: &mut self.held_inserted,
                });
                let outcome = show(window, context, rects, keep);
                let shown = seconds_now();
                let gpu_micros = window
                    .gpu_timer
                    .as_mut()
                    .map_or(0, |timer| timer.last_micros(context));

                if gpu_micros > 0 {
                    elg_core::profile::plot(
                        "gpu draw of a frame (microseconds)",
                        i64::from(gpu_micros),
                    );
                }

                if outcome == Some(FrameOutcome::Presented) {
                    window.timings = crate::FrameTimings {
                        shown_at_micros: micros(shown),
                        submit_micros: micros((submitted - started).max(0.0)) as u32,
                        present_micros: micros((shown - submitted).max(0.0)) as u32,
                        gpu_micros,
                    };
                    window.pace_if_resized(pixels, started);
                }

                outcome
            }
            Drew::NoDamage if show_again => {
                let keep = hand_over.then_some(HoldTarget {
                    held: &self.held,
                    window: id,
                    pixel_size: pixels,
                    sequence: frame.sequence,
                    inserted: &mut self.held_inserted,
                });

                show(window, context, &[], keep)
            }
            Drew::NoDamage => Some(FrameOutcome::NoDamage),
        }
    }

    /// Draws again, from its newest frame, every shown window that has glyphs that arrived, or
    /// tiles to draw ahead, with nothing new from the UI thread.
    ///
    /// An image that could not be shown and now is answers for the frame it was drawn for.
    fn redraw_unasked(&mut self) -> Vec<FrameResult> {
        let mut answers = Vec::new();

        // A window whose image is held for its thread waits: a draw lets go of the held image first, and one that
        // then has nothing new to show (tiles drawn ahead, glyphs for what is not on the screen) would leave the
        // thread none to present, and the change of the window that it is waiting for would show nothing.
        let held: Vec<WindowId> = self
            .held
            .lock()
            .map(|held| held.keys().copied().collect())
            .unwrap_or_default();

        let now = seconds_now();
        // The windows whose sources' new frames wait, and until when.
        let mut deferred: Vec<(WindowId, f64)> = Vec::new();

        // Why each window is drawn again, which a recording names: it is a frame that no frame of the UI
        // thread asked for.
        let due: Vec<(WindowId, &'static str)> = self
            .windows
            .iter()
            .filter_map(|(id, w)| {
                if !(w.visible && w.last.is_some()) || held.contains(id) {
                    return None;
                }

                let reason = if w.owes_show {
                    "redraw unasked: an image that was not shown, again"
                } else if w.renderer.glyphs_arrived() {
                    "redraw unasked: glyphs arrived"
                } else if w.renderer.tiles_ahead_pending() {
                    "redraw unasked: tiles to draw ahead"
                } else if w
                    .sources
                    .iter()
                    .any(|(source, drawn)| source.version() != *drawn)
                {
                    if let Some(due) = w.source_due().filter(|due| *due > now) {
                        deferred.push((*id, due));

                        return None;
                    }

                    "redraw unasked: a video or image source has a new frame"
                } else {
                    return None;
                };

                Some((*id, reason))
            })
            .collect();

        for window in self.windows.values_mut() {
            window.source_wait_until = None;
        }

        for (id, until) in deferred {
            elg_core::elg_zone!("count: new frame of a source left to the next refresh");

            if let Some(window) = self.windows.get_mut(&id) {
                window.source_wait_until = Some(until);
            }
        }

        for (id, reason) in due {
            let _why = elg_core::profile::Zone::new(reason);

            let Some(mut frame) = self.windows.get(&id).and_then(|w| w.last.clone()) else {
                continue;
            };

            // Unasked background redraws (glyph arrivals, tiles drawn ahead, video frames) present
            // directly on the render thread unless this window always hands every frame over to the
            // UI thread (e.g. Wayland, where direct commits would race `wp_viewport` updates).
            frame.hand_over = self.windows.get(&id).is_some_and(|w| w.always_hand_over);
            frame.sequence = 0;

            // Nothing is answered for a redraw that no frame of the UI thread asked for, except a
            // frame that was drawn and could not be shown, once it is.
            let outcome = {
                let _zone =
                    elg_core::profile::Zone::with_data("draw a window (unasked redraw)", || {
                        format!("window {}", id.0)
                    });

                self.draw(id, &frame)
            };

            if let Some(window) = self.windows.get_mut(&id) {
                window.shown_by_ui = false;
            }

            answers.extend(self.answer_unanswered(id, outcome));
        }

        answers
    }

    /// Whether a shown window has an image that could not be shown, and is tried again soon.
    fn retry_pending(&self) -> bool {
        self.windows
            .values()
            .any(|w| w.visible && w.owes_show && w.last.is_some())
    }

    /// How long the thread may wait for work before it has something of its own to do: an image to try showing again,
    /// or a source's new frame that waited for its window's next refresh. None when nothing waits.
    fn own_wait(&self) -> Option<Duration> {
        let retry = self.retry_pending().then_some(RETRY_AFTER);
        let now = seconds_now();
        let source = self
            .windows
            .values()
            .filter(|w| w.visible)
            .filter_map(|w| w.source_wait_until)
            .map(|until| Duration::from_secs_f64((until - now).max(0.0)))
            .min();

        match (retry, source) {
            (Some(retry), Some(source)) => Some(retry.min(source)),
            (retry, source) => retry.or(source),
        }
    }

    fn rest_pending(&self) -> bool {
        self.windows
            .values()
            .any(|w| w.visible && w.renderer.tiles_ahead_pending())
    }

    /// Lets the device deliver its callbacks and free what it is done with, and starts over on a
    /// new device when this one is lost.
    ///
    /// The images drawn again on a new device answer for the frames that were drawn and could not be
    /// shown, as any image shown later would.
    fn maintain(&mut self) -> Vec<FrameResult> {
        let mut answers = Vec::new();

        // A poll that does not wait: it is how a lost device is noticed.
        let _ = self.context.device.poll(wgpu::PollType::Poll);

        if !self.context.errors().device_lost() {
            return answers;
        }

        if !self.recover {
            self.failure = Some(Error::gpu("the graphics device was lost"));

            return answers;
        }

        // Any held swapchain textures belong to the lost device and must go before recovery.
        if let Ok(mut held) = self.held.lock() {
            held.clear();
        }

        let surface = self
            .windows
            .values()
            .find_map(|w| w.presenter.compatible_surface());

        if let Err(error) = self.context.recover_for(surface) {
            self.failure = Some(error);

            return answers;
        }

        // A new device may be another kind of adapter, which draws other effects.
        publish_effects(&self.effects, &self.context);

        // Replace the shared quad pipeline for the new device generation and rebind live windows.
        self.quads = Arc::new(crate::gpu::LazyQuadPipeline::default());
        self.blit.clear();
        let generation = self.context.generation();
        for window in self.windows.values_mut() {
            window.renderer.share_quad_pipeline(&self.quads, generation);
        }

        // Frames in GPU memory are imported into the new device from now on.
        self.importer = crate::gpu::announce_importer(&self.context).or(self.importer.take());

        let mut drew = false;
        let had_something = self.windows.values().any(|w| w.visible && w.last.is_some());

        let ids: Vec<WindowId> = self.windows.keys().copied().collect();

        for id in ids {
            let Some(mut frame) = self.windows.get(&id).and_then(|w| w.last.clone()) else {
                continue;
            };

            frame.hand_over = self.windows.get(&id).is_some_and(|w| w.always_hand_over);
            frame.sequence = 0;

            let outcome = self.draw(id, &frame);

            if outcome.is_some_and(was_presented) {
                drew = true;
            }

            answers.extend(self.answer_unanswered(id, outcome));
        }

        // A device that had nothing to draw is no worse for it.
        if drew {
            self.fruitless = 0;
        } else if had_something {
            self.fruitless += 1;
        }

        if self.fruitless >= MOST_FRUITLESS_DEVICES {
            self.failure = Some(Error::gpu(
                "new graphics devices keep being lost before anything is drawn",
            ));
        }

        answers
    }

    /// The answer for the newest frame that had no outcome, when an image is shown at last.
    fn answer_unanswered(
        &mut self,
        id: WindowId,
        outcome: Option<FrameOutcome>,
    ) -> Option<FrameResult> {
        let window = self.windows.get_mut(&id)?;

        if outcome != Some(FrameOutcome::Presented) {
            return None;
        }

        let sequence = window.unanswered.take()?;

        Some(FrameResult {
            window: id,
            sequence,
            outcome: FrameOutcome::Presented,
            timings: window.timings,
        })
    }

    /// How long to wait before the frames that came meanwhile are taken, so that the newest of a window
    /// that is being resized is the one drawn and the ones before are not: the time until the soonest
    /// of the windows is due again. None when no window is held back.
    fn pace_wait(&mut self) -> Option<Duration> {
        let now = seconds_now();
        let mut wait: Option<f64> = None;

        for window in self.windows.values_mut() {
            let Some(until) = window.paced_until else {
                continue;
            };

            if until <= now {
                window.paced_until = None;
            } else {
                let left = until - now;

                wait = Some(wait.map_or(left, |soonest| soonest.min(left)));
            }
        }

        wait.map(|seconds| Duration::from_secs_f64(seconds).min(LONGEST_PACE))
    }

    fn run(&mut self) {
        loop {
            if let Some(wait) = self.pace_wait() {
                elg_core::elg_zone!("resize pace wait");

                self.mailbox.wait_for_pace(wait);
            }

            // Rest rounds interleave with whatever the UI thread posts: a take that does not wait.
            let batch = {
                elg_core::elg_zone!("wait for frames");

                if self.rest_pending() {
                    self.mailbox.take_for(Duration::ZERO)
                } else if let Some(wait) = self.own_wait() {
                    self.mailbox.take_for(wait)
                } else {
                    self.mailbox.take()
                }
            };

            let Some(batch) = batch else { break };

            self.round(batch);

            if self.failure.is_some() {
                break;
            }
        }
    }

    /// What the thread does with one batch: the commands, then the frames, then what the device and
    /// the windows ask for of their own, and the report of how far it got.
    fn round(&mut self, batch: RenderBatch<RenderCommand>) {
        elg_core::elg_zone!("render round");

        self.turns.fetch_add(1, Ordering::Relaxed);
        self.held_inserted = false;

        let mut results = Vec::new();

        // A device lost since the last turn is replaced before anything is drawn on it.
        results.extend(self.maintain());

        {
            elg_core::elg_zone!("apply commands");

            self.apply(batch.commands);
        }

        for frame in batch.frames {
            let id = frame.window;
            let outcome = {
                let _zone = elg_core::profile::Zone::with_data(
                    "draw a window (frame of the UI thread)",
                    || format!("window {}", id.0),
                );

                self.draw(id, &frame)
            };

            if let Some(window) = self.windows.get_mut(&id) {
                window.shown_by_ui = outcome == Some(FrameOutcome::Presented);

                // Kept to be drawn again when something of the thread's own asks for it (glyphs that came, tiles
                // to draw ahead). That is not an exposure of the window, which this frame may have been: drawn
                // again with the flag, an image that has not changed is shown again at every one of those draws,
                // and each of them is a commit to the window system that no frame of the UI thread asked for.
                // An image that could not be shown is owed by `owes_show`.
                let mut kept = frame.clone();

                kept.show_again = false;
                window.last = Some(kept);
                window.unanswered = outcome.is_none().then_some(frame.sequence);
            }

            if let Some(outcome) = outcome {
                let timings = self.windows.get(&id).map(|w| w.timings).unwrap_or_default();

                results.push(FrameResult {
                    window: id,
                    sequence: frame.sequence,
                    outcome,
                    timings,
                });
            }
        }

        results.extend(self.maintain());
        results.extend(self.redraw_unasked());

        self.device_errors
            .store(self.context.errors().count(), Ordering::Relaxed);
        self.effects
            .glyph_fields_made
            .store(self.glyph_fields_made(), Ordering::Relaxed);

        self.mailbox
            .mark_done_and_wake(batch.sequence, &results, self.held_inserted);
    }

    /// How many glyph fields the atlases of the windows have made from outlines, each atlas once: the one that
    /// the thread gives to its windows, and any that a window has come to have of its own.
    fn glyph_fields_made(&self) -> usize {
        let mut atlases = vec![&self.atlas];

        for window in self.windows.values() {
            let atlas = window.renderer.renderer().glyph_atlas();

            if !atlases.iter().any(|known| known.same_as(atlas)) {
                atlases.push(atlas);
            }
        }

        atlases.iter().map(|atlas| atlas.made_and_loaded().0).sum()
    }

    /// When the renderer next has something to do of its own, which a host that has no thread of its
    /// own for it must be told: tiles to draw ahead, an image to show again, glyphs on their way.
    fn wake(&self) -> RenderWake {
        let glyphs = self
            .windows
            .values()
            .any(|w| w.visible && w.renderer.glyphs_arrived());

        if self.rest_pending() || glyphs {
            RenderWake::Now
        } else if let Some(wait) = self.own_wait() {
            RenderWake::After(wait)
        } else {
            RenderWake::Idle
        }
    }

    /// Takes the renderer down in the order that keeps the handles of its windows valid: what imports
    /// frames, then the presenters with their surfaces, before the device. Returns the error it
    /// ended with, if any.
    fn end(&mut self) -> Option<Error> {
        let failure = self.failure.take();

        if let Some(own) = self.importer.take() {
            crate::gpu::withdraw_importer(&own);
        }

        // Held swapchain images go before their surfaces, and surfaces before the device.
        if let Ok(mut held) = self.held.lock() {
            held.clear();
        }

        // Presenters, with their surfaces, go before the device.
        self.windows.clear();

        failure
    }
}

/// When a renderer that runs on the thread of the app next needs to be driven.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderWake {
    /// Not until something is posted.
    Idle,
    /// At once: there is more to draw.
    Now,
    /// After this long: what could not be shown is tried again.
    After(Duration),
}

/// Where a held image is stored for the thread of its window to present.
struct HoldTarget<'a> {
    held: &'a HeldImages,
    window: WindowId,
    pixel_size: (u32, u32),
    sequence: u64,
    inserted: &'a mut bool,
}

/// Shows the window's image, or with `keep` holds it in the store for the thread of the window, by the window's id.
/// An image that is held counts as presented: it is, when that thread gives it.
fn show(
    window: &mut Window,
    context: &GpuContext,
    damage: &[PixelRect],
    keep: Option<HoldTarget<'_>>,
) -> Option<FrameOutcome> {
    let image = window.renderer.image()?;

    let shown = match keep {
        None => window.presenter.show(context, image, damage),
        Some(target) => match window.presenter.hold(context, image, damage) {
            Ok(mut image) => {
                image.set_frame(target.pixel_size, target.sequence);

                // A newer image replaces one that was not taken, which is dropped and never shown.
                if let Ok(mut held) = target.held.lock() {
                    held.insert(target.window, image);
                    *target.inserted = true;
                }

                Shown::Presented
            }
            Err(shown) => shown,
        },
    };

    match shown {
        Shown::Presented => {
            window.owes_show = false;
            window.shown_at = Some(seconds_now());

            Some(FrameOutcome::Presented)
        }
        Shown::Skipped => {
            window.owes_show = true;

            None
        }
    }
}

/// The render thread and what the UI thread needs of it.
pub struct RenderThread {
    mailbox: Arc<FrameMailbox<RenderCommand>>,
    handle: Option<JoinHandle<()>>,
    finished: Arc<(Mutex<bool>, Condvar)>,
    failure: Arc<Mutex<Option<Error>>>,
    turns: Arc<AtomicU64>,
    device_errors: Arc<AtomicUsize>,
    effects: Arc<DeviceFacts>,
    /// The images that the render thread holds for the windows' thread to present.
    held: Arc<HeldImages>,
    /// The renderer of one that has no thread: it is driven by the one that posts to it. None while
    /// the renderer runs on a thread of its own, and once an inline one has ended.
    inline: Option<RefCell<Option<Worker>>>,
}

impl RenderThread {
    /// A renderer with no thread, for where none can be started or none may wait: the web. It takes
    /// what is posted when [`drive`](Self::drive) is called, on the caller's thread, and is otherwise
    /// as a thread is: the same mailbox, frames and answers. `recover_lost_device` says whether a
    /// lost device is replaced (which waits for an adapter, and so is not for a thread that cannot);
    /// where it is not, the loss ends the renderer, with an error.
    pub fn start_inline(
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        prepared: Prepared,
        recover_lost_device: bool,
    ) -> Result<Self, Error> {
        let turns = Arc::new(AtomicU64::new(0));
        let device_errors = Arc::new(AtomicUsize::new(0));
        let effects = Arc::new(DeviceFacts::default());
        let held = Arc::new(HeldImages::default());
        let mut worker = Worker::new(
            prepared.context,
            mailbox.clone(),
            turns.clone(),
            device_errors.clone(),
            effects.clone(),
            held.clone(),
        );

        worker.recover = recover_lost_device;

        if let Some((id, presenter)) = prepared.first {
            worker.add_window(id, presenter);
        }

        worker.importer = crate::gpu::announce_importer(&worker.context);

        Ok(Self {
            mailbox,
            handle: None,
            finished: Arc::new((Mutex::new(false), Condvar::new())),
            failure: Arc::new(Mutex::new(None)),
            turns,
            device_errors,
            effects,
            held,
            inline: Some(RefCell::new(Some(worker))),
        })
    }

    /// Whether this renderer has no thread, and is driven.
    pub fn is_inline(&self) -> bool {
        self.inline.is_some()
    }

    /// Draws what was posted, on this thread, and says when it next needs to be driven. Nothing
    /// waits: it takes what is there. A renderer that has a thread of its own does nothing here.
    pub fn drive(&self) -> RenderWake {
        let Some(inline) = &self.inline else {
            return RenderWake::Idle;
        };

        // Driven from inside a drive: the outer one will find what was posted.
        let Ok(mut slot) = inline.try_borrow_mut() else {
            return RenderWake::Now;
        };

        let Some(worker) = slot.as_mut() else {
            return RenderWake::Idle;
        };

        let batch = self.mailbox.take_now().or_else(|| {
            // Nothing posted, and still something that the renderer wanted of itself.
            (worker.wake() != RenderWake::Idle).then(RenderBatch::default)
        });

        if let Some(batch) = batch {
            // As the thread does: a panic ends the renderer, not the program that calls it. Where
            // panics abort, as on the web, nothing is caught and the page ends.
            let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                worker.round(batch);
            }));

            if drawn.is_err() {
                worker.failure = Some(Error::gpu("the renderer panicked"));
            }
        }

        if worker.failure.is_some() {
            let error = worker.end();

            if let Some(error) = &error {
                log_error(&format!("the renderer ended: {error}"));
            }

            *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = error;
            *slot = None;

            // Nothing is waited for any more.
            self.mailbox.close();

            return RenderWake::Idle;
        }

        worker.wake()
    }

    /// Starts the thread, which makes the GPU context itself with `make_context`, and waits until
    /// the context exists. The mailbox is the one the UI thread posts to.
    pub fn start_with_context(
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        make_context: impl FnOnce() -> Result<Prepared, Error> + Send + 'static,
    ) -> Result<Self, Error> {
        let state = Arc::new(Mutex::new(StartState::Running));

        Self::start_inner(mailbox, make_context, state).map_err(StartError::into_error)
    }

    /// `start_state` coordinates timeout abandonment with surface creation on the startup thread so
    /// the caller knows whether a live `wgpu::Surface` may still reference the initial window.
    fn start_inner(
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        make_context: impl FnOnce() -> Result<Prepared, Error> + Send + 'static,
        start_state: Arc<Mutex<StartState>>,
    ) -> Result<Self, StartError> {
        let finished = Arc::new((Mutex::new(false), Condvar::new()));
        let failure = Arc::new(Mutex::new(None));
        let turns = Arc::new(AtomicU64::new(0));
        let device_errors = Arc::new(AtomicUsize::new(0));
        let effects = Arc::new(DeviceFacts::default());
        let held = Arc::new(HeldImages::default());
        let (ready, started) = std::sync::mpsc::channel::<Result<(), Error>>();

        let spawned = {
            let (mailbox, finished, failure, turns, errors, drawn, kept) = (
                mailbox.clone(),
                finished.clone(),
                failure.clone(),
                turns.clone(),
                device_errors.clone(),
                effects.clone(),
                held.clone(),
            );

            std::thread::Builder::new()
                .name("Elegance render".into())
                .stack_size(STACK_SIZE)
                .spawn(move || {
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let shared = Shared {
                            turns: &turns,
                            device_errors: &errors,
                            effects: &drawn,
                            held: &kept,
                        };

                        run_thread(&mailbox, make_context, &ready, shared)
                    }));

                    let error = match outcome {
                        Ok(error) => error,
                        Err(_) => Some(Error::gpu("the render thread panicked")),
                    };

                    if let Some(error) = error {
                        log_error(&format!("the render thread ended: {error}"));
                        *failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
                    }

                    let (flag, signal) = &*finished;

                    // Finished first: closing wakes the UI thread, which must find it so.
                    *flag.lock().unwrap_or_else(|e| e.into_inner()) = true;
                    signal.notify_all();

                    // Nothing is waited for any more.
                    mailbox.close();
                })
        };

        let handle = spawned.map_err(|e| StartError {
            error: Error::gpu(format!("could not start the render thread: {e}")),
            window_in_use: false,
        })?;

        match started.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok(Self {
                mailbox,
                handle: Some(handle),
                finished,
                failure,
                turns,
                device_errors,
                effects,
                held,
                inline: None,
            }),
            Ok(Err(error)) => {
                let _ = handle.join();

                Err(StartError {
                    error,
                    window_in_use: false,
                })
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let window_in_use = {
                    let mut state = start_state.lock().unwrap_or_else(|e| e.into_inner());
                    match *state {
                        StartState::Running => {
                            *state = StartState::Abandoned;
                            false
                        }
                        StartState::SurfaceMade => true,
                        StartState::Abandoned => false,
                    }
                };
                mailbox.request_stop();

                Err(StartError {
                    error: Error::gpu("the graphics device took too long to start"),
                    window_in_use,
                })
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                // The thread ended without saying anything: it panicked making its context, so any
                // surface created on its stack has already been dropped once joined.
                let _ = handle.join();

                Err(StartError {
                    error: Error::gpu("the render thread stopped while starting"),
                    window_in_use: false,
                })
            }
        }
    }

    /// Starts the thread on a device chosen for the window `first` shows, if there is one. That
    /// window is added at once, and is see-through if `see_through` says so, as in
    /// [`RenderCommand::add_raw_window`].
    ///
    /// When this returns `Err(err)` with `err.window_in_use == true`, the startup thread timed out
    /// after creating a surface for `first` and may still hold it; the caller must leak `first` and
    /// its display (just as when [`stop`](Self::stop) returns `false`).
    pub fn start(
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        options: GpuOptions,
        first: Option<(WindowId, RawWindow)>,
        see_through: bool,
    ) -> Result<Self, StartError> {
        let start_state = Arc::new(Mutex::new(StartState::Running));
        let worker_state = start_state.clone();
        let stop_check = mailbox.clone();

        let make = move || match first {
            None => Ok(Prepared {
                context: GpuContext::new(options)?,
                first: None,
            }),
            Some((id, raw)) => {
                let touch = |instance: &wgpu::Instance| {
                    let mut state = worker_state.lock().unwrap_or_else(|e| e.into_inner());
                    if *state == StartState::Abandoned {
                        return None;
                    }
                    *state = StartState::SurfaceMade;
                    drop(state);

                    // SAFETY: `StartState::SurfaceMade` is published under the lock before
                    // creating the surface, so a caller that times out sees `window_in_use == true`
                    // and keeps the window alive; otherwise the caller keeps it alive until the
                    // window is removed and the render thread stops.
                    unsafe { raw.make_surface(instance).ok() }
                };

                let (context, surface) = GpuContext::new_for_surface(options, touch)?;

                if stop_check.stop_requested() {
                    drop(surface);
                    return Err(Error::gpu("starting was given up"));
                }

                let presenter =
                    SurfacePresenter::new(&context, raw, surface)?.transparent(see_through);

                Ok(Prepared {
                    context,
                    first: Some((id, Box::new(presenter))),
                })
            }
        };

        Self::start_inner(mailbox, make, start_state)
    }

    pub fn mailbox(&self) -> &Arc<FrameMailbox<RenderCommand>> {
        &self.mailbox
    }

    /// The image of `window` that the render thread drew for a frame it was to hand over
    /// ([`WindowFrame::hand_over`]), and holds: the caller presents it. None when it holds none.
    ///
    /// Any image returned here must be presented or dropped before the window is removed from the
    /// render thread or destroyed.
    pub fn take_held(&self, window: WindowId) -> Option<crate::gpu::HeldImage> {
        self.held.lock().ok()?.remove(&window)
    }

    /// Takes the held image of `window` only if `predicate` accepts it, leaving any other held
    /// image untouched for the render thread to replace.
    pub fn take_held_if(
        &self,
        window: WindowId,
        predicate: impl FnOnce(&crate::gpu::HeldImage) -> bool,
    ) -> Option<crate::gpu::HeldImage> {
        let mut held = self.held.lock().ok()?;

        if held.get(&window).is_some_and(predicate) {
            held.remove(&window)
        } else {
            None
        }
    }

    /// Every image that the render thread holds, with its window.
    ///
    /// Any image returned here must be presented or dropped before its window is removed from the
    /// render thread or destroyed.
    pub fn take_all_held(&self) -> Vec<(WindowId, crate::gpu::HeldImage)> {
        self.held
            .lock()
            .map(|mut held| held.drain().collect())
            .unwrap_or_default()
    }

    /// Takes every held image for which `predicate` returns true, leaving unmatched images in
    /// place so stale-size frames are not presented onto a resized surface.
    pub fn take_held_matching(
        &self,
        mut predicate: impl FnMut(WindowId, &crate::gpu::HeldImage) -> bool,
    ) -> Vec<(WindowId, crate::gpu::HeldImage)> {
        let Ok(mut held) = self.held.lock() else {
            return Vec::new();
        };

        let matching: Vec<WindowId> = held
            .iter()
            .filter(|&(&id, image)| predicate(id, image))
            .map(|(&id, _)| id)
            .collect();

        matching
            .into_iter()
            .filter_map(|id| held.remove(&id).map(|image| (id, image)))
            .collect()
    }

    /// The error the thread ended with, if it did.
    pub fn error(&self) -> Option<Error> {
        self.failure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// How many errors the device has reported: validation errors and the like, which are logged and
    /// never fatal. Tests expect none.
    /// Which effects the device draws now: none known until the device exists.
    pub fn effects(&self) -> Option<Effects> {
        match self.effects.effects.load(Ordering::Relaxed) {
            EFFECTS_FULL => Some(Effects::Full),
            EFFECTS_FEWER => Some(Effects::Fewer),
            _ => None,
        }
    }

    /// The largest side of an image that the device takes, once there is a device.
    pub fn max_texture_side(&self) -> Option<u32> {
        Some(self.effects.max_texture_side.load(Ordering::Relaxed)).filter(|side| *side > 0)
    }

    /// The name of the graphics adapter and the API it is used through, once there is a device.
    pub fn adapter(&self) -> Option<String> {
        let name = self.effects.adapter.lock().ok()?.clone();

        Some(name).filter(|name| !name.is_empty())
    }

    pub fn device_errors(&self) -> usize {
        self.device_errors.load(Ordering::Relaxed)
    }

    /// How many glyph fields the atlas of the windows has made from outlines, as of the last round: a glyph is
    /// made once for all of the windows that show it.
    pub fn glyph_fields_made(&self) -> usize {
        self.effects.glyph_fields_made.load(Ordering::Relaxed)
    }

    /// How many times the thread has gone round its loop.
    pub fn turns(&self) -> u64 {
        self.turns.load(Ordering::Relaxed)
    }

    /// Whether the thread has finished.
    pub fn is_finished(&self) -> bool {
        if let Some(inline) = &self.inline {
            return inline.try_borrow().is_ok_and(|slot| slot.is_none());
        }

        *self.finished.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Stops the thread and waits for it, for at most [`STOP_TIMEOUT`] (more or less with [`stop_within`](Self::stop_within)). Returns whether it has
    /// stopped. When it has not, it may still hold surfaces made from the handles of its windows, and
    /// the windows, and the platform whose connection to the display they use, must not be destroyed:
    /// they are left alone, and leaked.
    #[must_use = "a thread that did not stop may still use its windows, which must then not be destroyed"]
    pub fn stop(self) -> bool {
        self.stop_within(STOP_TIMEOUT)
    }

    /// As [`stop`](Self::stop), for at most `timeout`: a host whose adapter is slow to finish what it was drawing
    /// (a software one that is making its first pipelines) may be given more than [`STOP_TIMEOUT`].
    #[must_use = "a thread that did not stop may still use its windows, which must then not be destroyed"]
    pub fn stop_within(mut self, timeout: Duration) -> bool {
        self.stop_in_place(timeout)
    }

    fn stop_in_place(&mut self, timeout: Duration) -> bool {
        if let Some(inline) = &self.inline {
            self.mailbox.request_stop();

            if let Ok(mut held) = self.held.lock() {
                held.clear();
            }

            let worker = inline
                .try_borrow_mut()
                .ok()
                .and_then(|mut slot| slot.take());

            if let Some(mut worker) = worker
                && let Some(error) = worker.end()
            {
                elg_core::log_error(&format!("the renderer ended with an error: {error}"));
            }

            self.mailbox.close();

            return true;
        }

        let Some(handle) = self.handle.take() else {
            return true;
        };

        self.mailbox.request_stop();

        let (flag, signal) = &*self.finished;
        let done = flag.lock().unwrap_or_else(|e| e.into_inner());

        let (done, _) = signal
            .wait_timeout_while(done, timeout, |finished| !*finished)
            .unwrap_or_else(|e| e.into_inner());

        if *done {
            let _ = handle.join();

            if let Ok(mut held) = self.held.lock() {
                held.clear();
            }

            true
        } else {
            log_error("the render thread did not stop in time and is left to finish by itself");

            false
        }
    }
}

impl Drop for RenderThread {
    fn drop(&mut self) {
        self.stop_in_place(STOP_TIMEOUT);
    }
}

/// Why [`RenderThread::start`] failed, and whether the startup thread may still hold a surface
/// referencing the initial window.
#[derive(Debug, Clone)]
pub struct StartError {
    pub error: Error,
    /// `true` when startup timed out after creating a surface for the initial window. The caller
    /// must not destroy that window or its display (leak them instead), just as when
    /// [`RenderThread::stop`] returns `false`.
    pub window_in_use: bool,
}

impl StartError {
    pub fn into_error(self) -> Error {
        self.error
    }
}

impl std::fmt::Display for StartError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.error, formatter)
    }
}

impl std::error::Error for StartError {}

impl From<Error> for StartError {
    fn from(error: Error) -> Self {
        Self {
            error,
            window_in_use: false,
        }
    }
}

impl From<StartError> for Error {
    fn from(value: StartError) -> Self {
        value.error
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartState {
    Running,
    SurfaceMade,
    Abandoned,
}

/// What the render thread starts with: its context, and perhaps the window it was made for.
pub struct Prepared {
    pub context: GpuContext,
    pub first: Option<(WindowId, Box<dyn Presenter>)>,
}

const EFFECTS_FULL: u8 = 1;
const EFFECTS_FEWER: u8 = 2;

/// What the device is, as the UI thread looks at it: written by the render thread.
#[derive(Default)]
struct DeviceFacts {
    effects: AtomicU8,
    /// The largest image the device takes on a side; 0 until it is known.
    max_texture_side: AtomicU32,
    /// The name of the adapter and the graphics API it is used through; empty until it is known.
    adapter: Mutex<String>,
    /// How many glyph fields the atlas has made from outlines (not read from the disk), as of the last round.
    glyph_fields_made: AtomicUsize,
}

/// Says which effects the device of `context` draws, and how big an image it takes.
fn publish_effects(published: &DeviceFacts, context: &GpuContext) {
    published.effects.store(
        match context.effects() {
            Effects::Full => EFFECTS_FULL,
            Effects::Fewer => EFFECTS_FEWER,
        },
        Ordering::Relaxed,
    );
    let info = context.info();

    if let Ok(mut adapter) = published.adapter.lock() {
        *adapter = format!("{} ({:?})", info.name, info.backend);
    }

    published.max_texture_side.store(
        context.device.limits().max_texture_dimension_2d,
        Ordering::Relaxed,
    );
}

/// What the render thread shares with the UI thread's [`RenderThread`].
struct Shared<'a> {
    turns: &'a Arc<AtomicU64>,
    device_errors: &'a Arc<AtomicUsize>,
    effects: &'a Arc<DeviceFacts>,
    held: &'a Arc<HeldImages>,
}

/// The thread's whole life. Returns the error it ended with, if any.
fn run_thread(
    mailbox: &Arc<FrameMailbox<RenderCommand>>,
    make_context: impl FnOnce() -> Result<Prepared, Error>,
    ready: &std::sync::mpsc::Sender<Result<(), Error>>,
    shared: Shared<'_>,
) -> Option<Error> {
    let prepared = match make_context() {
        Ok(prepared) => prepared,
        Err(error) => {
            let _ = ready.send(Err(error));

            return None;
        }
    };

    let mut worker = Worker::new(
        prepared.context,
        mailbox.clone(),
        shared.turns.clone(),
        shared.device_errors.clone(),
        shared.effects.clone(),
        shared.held.clone(),
    );

    if let Some((id, presenter)) = prepared.first {
        worker.add_window(id, presenter);
    }

    worker.importer = crate::gpu::announce_importer(&worker.context);

    let _ = ready.send(Ok(()));

    worker.run();

    worker.end()
}
