//! The loop of a run: what happens in a turn, and in what order, and how a run starts and ends.
//!
//! A turn takes what the render thread reported, waits for something to happen unless something
//! already needs doing, handles events, runs queued work, calls the callbacks that have an answer,
//! posts a frame for each window that needs one, and settles what the app asked of its windows.

use crate::app::PendingWindow;
use crate::custom_frame::{CustomFrame, FrameNow, PressAction};
use crate::popup::{Drawn, POPUP_MARGIN, PopupLive, PopupOp, ShownIn};
use crate::text_input::TextInputRequest;
use crate::window::{ChromeRequest, WindowState};
use crate::{
    App, AppError, Backend, Built, FrameRequest, ViewContent, WindowContent, WindowHandle,
};
use elg_animation::{LayoutAnimationScope, set_frame_time, take_flush_animation};
use elg_core::ui_tasks::{begin_ui_tasks, end_ui_tasks, run_ui_tasks, set_ui_task_waker};
use elg_core::{
    AppCode, AppException, Error, ErrorAction, ErrorKind, app_frame_ended, begin_app_errors,
    end_app_errors, handle_app_errors, run_app_code, seconds_now, set_ui_thread,
};
use elg_geometry::{Rect, Size};
use elg_platform::{
    AccessibilityAction, Event, InputEvent, NextTurn, Platform, PointerButton, PointerSource,
    PopupSpec, WindowId,
};
use elg_reactive::{
    DeferEffects, Scope, cancel_all_timers, clear_lifecycle_actions, end_update, flush_effects,
    has_lifecycle_actions, has_scheduled_effects, next_timer_due, run_due_timers,
    run_lifecycle_actions,
};
use elg_render::{
    Call, FrameMailbox, RenderCommand, RenderThread, RenderWake, WindowFrame, WindowId as RenderId,
    call_presented,
};
use elg_ui::{FloatingSide, KeyTaken, PopupRequest};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

mod accessibility;
mod app_menus;
mod desktop;
mod events;
mod frames;
mod gate;
mod input;
mod joined;
mod keyboard;
mod margin;
mod menus;
mod popups;
mod render_thread;
mod requests;
mod start;
mod stepped;
#[cfg(feature = "inspector")]
mod tools;
mod update;
mod windows;

/// Whether an app is running: the UI thread and the queue of its tasks are the process's.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// How long a window that closes is waited for to be removed from the render thread.
const REMOVE_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a turn that is animating waits for its last frame to be drawn, which paces it.
const ANIMATION_FRAME_TIMEOUT: Duration = Duration::from_millis(50);

pub(crate) use desktop::DesktopHost;
pub(crate) use gate::GATE_TIMEOUT;
pub use stepped::{Step, SteppedRun};

/// Whether a turn may wait for something to happen, or is run by a host that does the waiting.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pacing {
    /// The loop of `App::run`: a turn waits for an event when nothing needs doing, and waits for the
    /// frame it animates to be drawn.
    Blocking,
    /// A host runs the turns, when the turn before said to: nothing in a turn waits.
    Hosted,
    /// The loop of the window system runs the turns, as `App::run` does on a desktop: the host does the
    /// waiting for events, as for `Hosted`, but nothing paces the host, so a turn keeps what `Blocking` keeps
    /// of the pace: a window that only has a change is built no oftener than the screen refreshes, and a turn
    /// that animates waits for the frame before its last to be drawn.
    Driven,
}

/// What a run changes in the process, and puts back when it ends however it ends.
struct Session;

impl Session {
    fn begin(
        platform: &dyn Platform,
        desktop: Arc<dyn elg_platform::desktop::DesktopBackend>,
    ) -> Result<Self, Error> {
        if RUNNING.swap(true, Ordering::SeqCst) {
            return Err(Error::new(
                ErrorKind::Usage,
                "App::run(): an app is already running in this process",
            ));
        }

        set_ui_thread(Some(std::thread::current().id()));
        begin_ui_tasks();
        set_ui_task_waker(Some(platform.waker()));
        begin_app_errors();
        elg_platform::desktop::begin_session(desktop);

        Ok(Self)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // First, while the tasks that answer its callbacks can still be posted and dropped.
        elg_platform::desktop::end_session();
        elg_platform::storage::end_session();
        let _ = crate::attention::take();
        cancel_all_timers();
        clear_lifecycle_actions();
        end_ui_tasks();
        set_ui_task_waker(None);
        end_app_errors();
        set_ui_thread(None);

        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// What a window shows once the run has ended it.
struct Gone;

impl WindowContent for Gone {
    fn build(&mut self, request: &FrameRequest) -> Built {
        Built {
            scene: elg_render::display::Scene {
                size: request.size,
                scale: request.scale,
                background: elg_paint::Color::CLEAR,
                commands: Vec::new(),
            },
            animating: false,
        }
    }
}

/// How long a screen reader's tree is left alone between two gifts, in seconds.
const ACCESSIBILITY_INTERVAL: f64 = 0.1;

/// One open window.
struct Live {
    id: WindowId,
    content: Box<dyn WindowContent>,
    state: Rc<WindowState>,
    handle: WindowHandle,
    /// Needs a frame.
    dirty: bool,
    /// The window system said the window was exposed, and nothing has been shown since: the next
    /// frame is shown again even if it has nothing new to draw. What it showed before may be gone
    /// (a window that is not yet on the screen keeps nothing), and the image that the renderer kept
    /// is what to put back.
    exposed: bool,
    /// The last frame built said something animates.
    animating: bool,
    /// The sequence of the last frame posted.
    last_frame: u64,
    /// The sequence of the frame posted before it: the one that a turn that animates waits for, so
    /// that the frame it built is drawn while the next is built.
    frame_before: u64,
    /// The refresh rate of the screen that the render thread was last told of, thousandths of a hertz.
    refresh_told: Option<u32>,
    /// When, on the clock of `seconds_now`, the screen was last asked how often it refreshes (none
    /// before the first frame).
    refresh_asked: Option<f64>,
    /// The size in pixels of the frames posted that have no answer yet, by sequence: what an image that
    /// was shown is compared with, to say how far behind the window it was.
    posted_sizes: std::collections::VecDeque<(u64, (u32, u32))>,
    /// The sizes in pixels that the window has been told it has had, each with when this thread was told of it
    /// (on the clock of `seconds_now`), newest last: the size at the moment an image was shown is found in it.
    sizes: std::collections::VecDeque<(f64, (u32, u32))>,
    /// When, on the clock of `seconds_now`, a frame of this window was last built (none before the first).
    last_built: Option<f64>,
    /// When the oldest event that asks for a frame arrived and no frame has been built since, on the
    /// clock of `seconds_now`: where the time from an event to the image of it begins.
    event_since: Option<f64>,
    /// Its close has been dealt with, and what is left is the teardown at the end of the run.
    closed: bool,
    title: String,
    /// A screen reader wants the tree, and is given it as it changes, not oftener than each tenth of
    /// a second: what is left over is given when the time is up.
    access_active: bool,
    access_next: f64,
    access_stale: bool,
    /// The tree that was last given.
    access_given: Option<elg_platform::AccessSnapshot>,
    /// Set for a window made for content that floats, which is not an app window.
    popup: Option<PopupLive>,
    /// A press closed a popup or started a frame action: it and its release (and touch moves if
    /// started by touch) are not for what is in the window.
    swallowing_press: Option<PointerSource>,
    /// The system gave the window the keyboard focus, and has not taken it.
    focused: bool,
    /// Whether a view in it had focus when that was last looked at, and whether focus went from it to another window that
    /// has it near it (`keyboard.rs`).
    had_focus: bool,
    focus_is_elsewhere: bool,
    /// What is behind the window shows through where nothing is drawn: the surface is made to blend
    /// with it, for a window that was asked to, or is faded, or is a popup.
    see_through: bool,
    /// Content draws no background of its own: the window was asked to be transparent, or is a popup.
    /// A window that is only faded draws its background, in the faded layer.
    draws_clear: bool,
    /// The colour the window was asked to have where no view draws.
    background: Option<elg_paint::Color>,
    /// The colour of its frames that the window system was last told, to show where the window has no frame.
    background_told: Option<elg_paint::Color>,
    /// How opaque the whole window is.
    opacity: f32,
    /// What presses in the window do before they are the content's, where the app gives it a frame.
    frame: CustomFrame,
    /// Where the pointer was last in the window, in points; none once it has left.
    pointer: Option<(f32, f32)>,
    /// What an animated change asked of layout, for the next frame of this window: kept while the window is held
    /// back, and used by the frame that is built.
    layout_animation: Option<Rc<elg_animation::Animation>>,
    /// The window system's clock paces the window: it has one, and the app was asked to use it.
    display_clock: bool,
    /// The system shows the app's menus for this window (`Platform::set_menus`): one of the app's own windows, on a
    /// system that shows them.
    native_menus: bool,
    /// Whether the next frame may be built, for a window that the clock paces.
    gate: gate::FrameGate,
    /// The render thread was told that the clock paces the window.
    clock_told: bool,
    /// The render thread was told that every image of the window is handed back to this thread.
    hand_over_told: bool,
    /// Pixel size of the last held image presented on this thread for the window.
    last_presented_size: Option<(u32, u32)>,
    /// Sequence of a handed-over frame that closed `gate` and has not yet been presented on this
    /// thread: if a resize invalidates that image before it is presented, no compositor tick will
    /// come for it and the gate must reopen.
    unpresented_gate_frame: Option<u64>,
    /// Platform IME text input is currently active for this window (or for this popup via its parent).
    text_input_active: bool,
}

impl Live {
    /// Whether a frame is wanted, though it may be held back.
    fn wants_a_frame(&self) -> bool {
        self.has_changes() || self.animating
    }

    /// Whether it is a popup that its parent shows: it has no frames of its own.
    fn draws_in_parent(&self) -> bool {
        self.popup.as_ref().is_some_and(PopupLive::draws_in_parent)
    }

    /// Whether something changed that no frame has shown.
    fn has_changes(&self) -> bool {
        self.dirty || self.state.frame_requested.get()
    }
}

/// What the views that asked for a popup do when it closes.
type OnClose = Rc<dyn Fn()>;

fn render_id(id: WindowId) -> RenderId {
    RenderId(id.0)
}

/// Borrowed or reference-counted handle to the [`App`] for the lifetime of a [`Run`].
enum AppRef<'a> {
    Borrowed(&'a App),
    Shared(Rc<App>),
}

impl std::ops::Deref for AppRef<'_> {
    type Target = App;

    fn deref(&self) -> &App {
        match self {
            Self::Borrowed(app) => app,
            Self::Shared(app) => app,
        }
    }
}

struct Run<'a> {
    app: AppRef<'a>,
    platform: Option<Box<dyn Platform>>,
    /// What adds windows to the render thread, which windows opened during the run need.
    backend: Option<Box<dyn Backend>>,
    mailbox: Arc<FrameMailbox<RenderCommand>>,
    thread: Option<RenderThread>,
    live: Vec<Live>,
    /// Who took the key that came last, which types nothing if it was no view.
    key_taken: KeyTaken,
    /// The callbacks of windows that have closed, waiting to be called.
    closed_calls: Vec<Call>,
    quit: bool,
    /// What ends the run with an error, when the error handler said to.
    exit_error: Option<AppException>,
    /// What the render thread ended with, when it ended before the run did.
    render_error: Option<Error>,
    /// A window lost the keyboard focus since the events of the turn were looked at.
    focus_lost: bool,
    /// The inspector, which F12 opens.
    inspector: crate::inspector::Host,
    /// The overlay of frame times and the like, which F7 shows in every window.
    perf: crate::perf_overlay::PerfOverlay,
    /// The window that last had its cursor set and what it was set to, so that it is set when that
    /// changes and not each turn.
    cursor: Option<(WindowId, elg_platform::Cursor)>,
    /// What an inline renderer said, when it was last driven, of when it wants to be driven again.
    render_wake: RenderWake,
    /// Whether a window that only has a change to show (and is not animating) is built a frame no
    /// oftener than its screen refreshes: where the loop is the process's own and waits for events.
    cap_frames: bool,
    /// A frame was posted in this turn: the profiler's frame ends with the turn, not with each window.
    posted_a_frame: bool,
    /// What the update that is going on waits for before it ends.
    update_wait: update::UpdateWait,
    /// Inside the window system's handling of a change of a window (`Host::frame_in_step`), which commits what is
    /// shown at its end.
    in_step_change: Rc<std::cell::Cell<bool>>,
    /// The menus that the system shows: the revision of the menu bar they are, and what they were made from, which
    /// the ids of what is chosen in them name items of.
    native_menus: app_menus::Given,
    /// Set when startup timed out after creating a surface for a window, so teardown must leak
    /// the windows and platform instead of destroying them.
    window_in_use: bool,
}

/// The least time between two builds of a window that nothing paces but the app: a refresh of its screen, a little less,
/// so that one is not missed.
fn frame_spacing(window: &Live) -> f64 {
    0.9 * refresh_period(window)
}

/// The time of one refresh of the window's screen, in seconds.
fn refresh_period(window: &Live) -> f64 {
    let hertz = f64::from(window.refresh_told.unwrap_or(60_000)) / 1000.0;

    1.0 / hertz.max(1.0)
}

/// How many refreshes go by with no frame in step with a change of the window before a turn builds one
/// (`Run::frame_due`).
const IN_STEP_QUIET: f64 = 2.0;

impl Drop for Run<'_> {
    /// A run that ends by a panic is still taken down in order, as the render thread holds the
    /// windows' handles.
    fn drop(&mut self) {
        self.teardown();
    }
}

/// Whether an app is running in this process.
pub(crate) fn running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

pub(crate) fn run(
    app: &App,
    platform: Box<dyn Platform>,
    backend: Box<dyn Backend>,
) -> Result<ExitCode, Error> {
    // The session is declared first, so it is let go of last.
    let (_session, mut run) = begin(AppRef::Borrowed(app), platform, backend)?;

    run.turns();
    run.finish()
}

/// What a run needs before its first turn: what it changes in the process, and the run with its
/// windows open and their first frames drawn. When it fails, everything it made is taken down.
fn begin<'a>(
    app: AppRef<'a>,
    mut platform: Box<dyn Platform>,
    backend: Box<dyn Backend>,
) -> Result<(Session, Run<'a>), Error> {
    let desktop = app
        .desktop
        .borrow()
        .clone()
        .unwrap_or_else(|| Arc::new(elg_platform::desktop::NoDesktop));

    // An app that was set up after this one may have made the thread save for it.
    app.use_storage();

    if let Some(Err(error)) = &app.storage.borrow().id {
        return Err(error.clone());
    }

    let session = Session::begin(platform.as_ref(), desktop)?;

    app.shared.quit.store(false, Ordering::SeqCst);
    app.shared.set_ui_thread(std::thread::current().id());
    app.shared
        .multi_window
        .store(platform.supports_multiple_windows(), Ordering::SeqCst);
    app.shared.set_monitors(platform.monitors());
    app.closing.begin_run();

    let pending = std::mem::take(&mut *app.windows.borrow_mut());

    if pending.is_empty() {
        return Err(Error::new(
            ErrorKind::Usage,
            "App::run(): the app has no windows",
        ));
    }

    let mailbox = Arc::new(FrameMailbox::new());

    // Before the render thread starts, as the mailbox asks.
    mailbox.set_results_waker(platform.waker());

    // The window system asks between turns, outside of the run: it is told by what the app and the run share, and woken
    // to show what the app did when it was asked.
    let (closing, wake) = (app.closing.clone(), platform.waker());

    platform.ask_before_quitting(Some(Rc::new(move || {
        let may_quit = closing.ask(None, true) == crate::CloseAnswer::Proceed;

        wake();

        may_quit
    })));

    let inspector_enabled = app.inspector.get();
    let mut run = Run {
        app,
        platform: Some(platform),
        backend: Some(backend),
        mailbox,
        thread: None,
        live: Vec::new(),
        key_taken: KeyTaken::default(),
        closed_calls: Vec::new(),
        quit: false,
        exit_error: None,
        render_error: None,
        focus_lost: false,
        cursor: None,
        render_wake: RenderWake::Idle,
        cap_frames: false,
        posted_a_frame: false,
        update_wait: update::UpdateWait::default(),
        in_step_change: Rc::new(std::cell::Cell::new(false)),
        inspector: crate::inspector::Host::new(inspector_enabled),
        perf: crate::perf_overlay::PerfOverlay::default(),
        native_menus: app_menus::Given::default(),
        window_in_use: false,
    };

    // Before the windows are made, so that what the system answers at once is what their first frame has.
    crate::accent::begin_run();
    run.refresh_accent();

    let started = run.start(pending);

    if let Err(error) = started {
        run.teardown();

        return Err(error);
    }

    // `ELG_PERF_OVERLAY=1` has the overlay of frame times on from the first frame, as F7 would.
    if crate::perf_overlay::wanted_from_env() {
        run.toggle_perf_overlay();
    }

    Ok((session, run))
}

impl Run<'_> {
    fn platform(&mut self) -> &mut dyn Platform {
        self.platform
            .as_deref_mut()
            .expect("the platform is there until the run ends")
    }

    fn live_index(&self, window: WindowId) -> Option<usize> {
        self.live.iter().position(|w| w.id == window && !w.closed)
    }

    fn turn(&mut self, pacing: Pacing) -> NextTurn {
        self.cap_frames = pacing != Pacing::Hosted;
        self.posted_a_frame = false;

        // The work of the turn, not the wait for an event in it.
        let mut _working = elg_core::profile::Zone::new("turn");
        let mut began = seconds_now();
        let mut waited = 0.0;

        // What the render thread reported is known before the turn; callbacks asked while callbacks
        // were called join it.
        self.collect_results();
        self.present_held();
        self.check_render_thread();

        let presented_due = self.presented_pending();

        for window in &self.live {
            window.state.presentation.borrow_mut().begin_turn();
        }

        // Errors reported since the last turn, before the loop decides whether to wait: one that
        // ends the run must not wait for an event.
        self.handle_errors();

        self.poll_changes();

        let busy = self.busy(presented_due);

        if !busy && pacing == Pacing::Blocking {
            // The next timer, or the next time a window has something to do.
            let timeout = self
                .next_deadline()
                .map(|due| Duration::from_secs_f64((due - seconds_now()).max(0.0)));

            drop(_working);

            let event = {
                elg_core::elg_zone!("wait for an event");

                self.platform().wait_event(timeout)
            };

            _working = elg_core::profile::Zone::new("turn");
            began = seconds_now();

            if let Some(event) = event {
                self.deliver(event);
            }
        }

        {
            elg_core::elg_zone!("events");

            while let Some(event) = self.platform().poll_event() {
                self.deliver(event);
            }
        }

        flush_effects();
        run_ui_tasks();
        flush_effects();

        if self.run_presented(false) {
            flush_effects();
        }

        self.handle_errors();

        if run_due_timers(seconds_now()) {
            flush_effects();
        }

        if run_lifecycle_actions() {
            flush_effects();
        }

        // Open queued windows before closing, so an action that opens a replacement window and
        // closes the current one does not treat the old window as the last window and quit.
        self.process_queued_windows();

        self.close_what_was_asked();

        self.follow_focus();

        // After everything that can change state in the turn, so that what that disabled lets
        // go, and what follows focus reaches the platform, in this turn.
        self.update_contents();

        if crate::app::has_queued_windows(self.app.shared.id) {
            self.process_queued_windows();
        }

        self.give_fullscreen_requests();
        self.give_text_input_requests();

        // What views asked of the host of popups, once effects have run and before the frames.
        self.process_popups();

        // What went had focus, and text is taken where it is now.
        if self.follow_focus() {
            self.update_contents();
            self.give_text_input_requests();
        }

        // Which of them are behind a sheet, now that those are open or closed.
        self.join_popups();

        // What F12 asked, here and not where the key came: a window is made between events.
        #[cfg(feature = "inspector")]
        self.process_inspector();
        self.inspector.tick(seconds_now());
        self.tick_perf_overlay();

        // Where the controls of the window system over the content are, which the system may have
        // moved, for the views that leave room for them.
        self.refresh_system_controls();

        // What effects changed since the turn began is in this turn's frames.
        self.poll_changes();

        // Drop event timestamps from input that changed nothing in this turn (such as hovering
        // empty space) so they do not stay latched and inflate `held` or `event -> show` latency
        // for a later unrelated interaction.
        for live in &mut self.live {
            if !live.has_changes() {
                live.event_since = None;
            }
        }

        set_frame_time(seconds_now());

        // What an animated change asks of layout is kept for the windows that have a frame to build, until each has
        // built it: a window that was built less than a refresh ago is held back and builds its frame a turn or more
        // later, when the effects that carried the animation have long run and nothing says it any more.
        if let Some(animation) = take_flush_animation() {
            for live in self
                .live
                .iter_mut()
                .filter(|w| !w.closed && w.wants_a_frame())
            {
                live.layout_animation = Some(animation.clone());
            }
        }

        // The windows that have changes and were held back: the update waits for them.
        let mut held_back = Vec::new();

        for index in 0..self.live.len() {
            let live = &self.live[index];

            // What a window shows of others is built with its own frame.
            if live.closed || !live.wants_a_frame() || live.draws_in_parent() {
                continue;
            }

            if self.held_until(live).is_some() {
                if live.has_changes() {
                    held_back.push(live.id);
                }

                continue;
            }

            // The animation of the change lays out the frame of this window, and of no other.
            let animation = self.live[index].layout_animation.take();
            let _animated = LayoutAnimationScope::new(animation);

            self.post_frame(index);
        }

        self.give_accessibility_after_frames();
        self.follow_pointer_style();
        self.sync_drag_areas();
        // Handle any app errors or panics raised in timers, lifecycle actions, updates, popups, or build().
        self.handle_errors();

        // The update goes on while a window waits to build what it changed: the implicit animations (`animation`
        // modifiers) that fired in it still apply to that frame.
        let live = &self.live;
        let unbuilt = |id: WindowId| {
            live.iter()
                .any(|w| w.id == id && !w.closed && w.has_changes())
        };

        if self.update_wait.ends(held_back, unbuilt) {
            end_update();
        }

        app_frame_ended();

        self.settle();

        // If `settle()` bound an `on_presented` callback to an already-posted frame, ensure the
        // mailbox wakes on completion and collect any result that already landed before the flag was set.
        if self
            .live
            .iter()
            .any(|w| !w.closed && (w.state.presentation.borrow().waiting() || w.gate.is_waiting()))
        {
            self.mailbox.wake_for_results(true);
            self.collect_results();
        }

        // An inline renderer draws what the turn posted now, and what it reported is known at once.
        self.pump_render();

        // A turn that animates waits for the frame before its last to be drawn, which paces it: the last
        // frame is being drawn while the next is built, so that the two threads overlap and neither
        // waits for the other more than a frame. A host that runs the turns at the pace of its display
        // does not wait.
        if pacing != Pacing::Hosted {
            let last = self
                .live
                .iter()
                .filter(|w| w.animating && !w.display_clock)
                .map(|w| w.frame_before)
                .max();

            if let Some(last) = last {
                elg_core::elg_zone!("wait for the frame it animates");

                let from = seconds_now();

                self.wait_render(last, ANIMATION_FRAME_TIMEOUT);

                waited = seconds_now() - from;
            }
        }

        let now = seconds_now();

        self.perf
            .note_ui_turn((now - began - waited).max(0.0), waited, now);

        // The zones of the turn are closed before its frame ends, so that they are in it; a turn that
        // posted nothing is not a frame (the loop goes round a thousand times a second for a mouse).
        drop(_working);

        if self.posted_a_frame {
            elg_core::profile::frame_mark();
        }

        self.next_turn()
    }

    /// The window system changed the window and waits for a frame of it (`Host::frame_in_step`): what it told is
    /// taken in, and the frame is built and shown now, whatever would hold it back in a turn.
    pub(crate) fn frame_in_step(&mut self, window: WindowId) {
        elg_core::elg_zone!("frame in step with the window system");

        while let Some(event) = self.platform().poll_event() {
            self.deliver(event);
        }

        flush_effects();
        set_frame_time(seconds_now());

        if let Some(animation) = take_flush_animation() {
            for live in self
                .live
                .iter_mut()
                .filter(|w| !w.closed && w.wants_a_frame())
            {
                live.layout_animation = Some(animation.clone());
            }
        }

        let Some(index) = self.live_index(window) else {
            self.handle_errors();
            return;
        };

        if self.live[index].closed || !self.live[index].wants_a_frame() {
            self.handle_errors();
            return;
        }

        let animation = self.live[index].layout_animation.take();
        let _animated = LayoutAnimationScope::new(animation);

        struct ResetStep(Rc<std::cell::Cell<bool>>);
        impl Drop for ResetStep {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }

        self.in_step_change.set(true);
        let _reset = ResetStep(self.in_step_change.clone());
        self.post_frame(index);
        drop(_reset);

        self.handle_errors();
    }

    /// When a frame may be built for the window next, if it is only changed or animating: a
    /// refresh after the last one (a little less, so that one is not missed). A mouse that reports a
    /// thousand times a second would otherwise have a frame built for each report, and only the
    /// newest is ever shown. None when it may be built now.
    fn held_until(&self, window: &Live) -> Option<f64> {
        self.frame_due(window).filter(|due| *due > seconds_now())
    }

    /// When a frame of the window may be built, whether that is still to come or has just passed; none when
    /// nothing holds it back. The time of a wait comes from this and not from [`held_until`](Self::held_until): a
    /// time that passes between the look at whether a window may be built now and the reckoning of how long to
    /// wait is a wait of nothing, and not a wait for an event that might never come.
    fn frame_due(&self, window: &Live) -> Option<f64> {
        if !self.cap_frames {
            return None;
        }

        // While the window system changes the window and waits, each change has its frame at once
        // (`Host::frame_in_step`), at most one for each refresh: a turn builds one only where none came for
        // `IN_STEP_QUIET` refreshes, for what animates while the person holds still. A turn that built in the gaps
        // between them would show frames that no refresh shows.
        if self.frames_in_step(window.id) {
            return Some(window.last_built? + IN_STEP_QUIET * refresh_period(window));
        }

        // The window system's clock: a frame for each tick, or when the time for the tick is up.
        if window.display_clock {
            return window.gate.due(self.app.gate_timeout.get().as_secs_f64());
        }

        Some(window.last_built? + frame_spacing(window))
    }

    /// Whether the window system is changing the window and waits for its frames (`Window::frames_in_step`).
    fn frames_in_step(&self, id: WindowId) -> bool {
        self.platform
            .as_deref()
            .and_then(|platform| platform.window(id))
            .is_some_and(|window| window.frames_in_step())
    }

    /// Whether something needs doing at once, so that a turn does not wait for an event.
    fn busy(&self, presented_due: bool) -> bool {
        // A window that has closed and is kept until the end of the run asks for nothing.
        let animating = self.live.iter().any(|w| {
            !w.closed && w.animating && !w.draws_in_parent() && self.held_until(w).is_none()
        });
        let wanted = self.live.iter().any(|w| {
            !w.closed
                && ((w.has_changes() && !w.draws_in_parent() && self.held_until(w).is_none())
                    || w.state.close_requested.get()
                    || w.state.close_agreed.get()
                    || w.state.fullscreen.has_requests()
                    || !w.state.chrome.borrow().is_empty()
                    || w.state.title.borrow().is_some()
                    || !w.state.popups.is_empty()
                    || !w.state.text_input.is_empty()
                    || (w.access_stale && seconds_now() >= w.access_next))
        });
        let menus_pending = self.platform.as_deref().is_some_and(Platform::shows_menus)
            && self.native_menus.revision != Some(self.app.menu_bar.revision());

        animating
            || wanted
            || menus_pending
            || crate::attention::has_pending()
            || presented_due
            || self.quit
            || self.app.shared.quit.load(Ordering::SeqCst)
            || crate::app::has_queued_windows(self.app.shared.id)
            || self.app.closing.agreed_to_quit()
            || has_lifecycle_actions()
            || has_scheduled_effects()
            || elg_core::has_app_errors()
    }

    /// The next time, on the clock of `seconds_now`, that something is due: a timer, or a window that
    /// has something to do then.
    fn next_deadline(&self) -> Option<f64> {
        let wakes = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .filter_map(|w| w.content.next_deadline());
        let access = self
            .live
            .iter()
            .filter(|w| !w.closed && w.access_stale)
            .map(|w| w.access_next);
        let held = self
            .live
            .iter()
            .filter(|w| !w.closed && w.wants_a_frame() && !w.draws_in_parent())
            .filter_map(|w| self.frame_due(w));
        let joined = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .filter_map(|w| w.popup.as_ref()?.due());

        next_timer_due()
            .into_iter()
            .chain(wakes)
            .chain(access)
            .chain(held)
            .chain(joined)
            .chain(self.inspector.next_deadline())
            .chain(self.perf.next_deadline())
            .min_by(f64::total_cmp)
    }

    /// When the host should run the next turn, from the state this one left.
    fn next_turn(&mut self) -> NextTurn {
        if self.busy(self.presented_pending()) || self.render_wake == RenderWake::Now {
            return NextTurn::Now;
        }

        let render_due = match self.render_wake {
            RenderWake::After(after) => Some(seconds_now() + after.as_secs_f64()),
            _ => None,
        };

        match self
            .next_deadline()
            .into_iter()
            .chain(render_due)
            .min_by(f64::total_cmp)
        {
            Some(due) => NextTurn::At(due),
            None => NextTurn::OnEvent,
        }
    }

    /// Draws what was posted, when the renderer has no thread, and takes what it reported.
    fn pump_render(&mut self) {
        elg_core::elg_zone!("pump render");

        let Some(thread) = self.thread.as_ref().filter(|thread| thread.is_inline()) else {
            return;
        };

        self.render_wake = thread.drive();
        self.collect_results();
    }

    /// Waits until the renderer has finished everything up to `sequence`, for at most `timeout`;
    /// whether it has. A renderer with no thread is driven instead of waited for: what was posted is
    /// drawn now, which is what the waiting would have come to.
    fn wait_render(&mut self, sequence: u64, timeout: Duration) -> bool {
        if let Some(thread) = self.thread.as_ref().filter(|thread| thread.is_inline()) {
            self.render_wake = thread.drive();

            return self.mailbox.is_done(sequence);
        }

        self.mailbox.wait_until_done(sequence, timeout)
    }

    /// The turn is over: what was asked in it is about the frame that is scheduled, or the last one
    /// drawn.
    fn settle(&mut self) {
        elg_core::elg_zone!("settle");

        for window in &self.live {
            let scheduled = window.dirty || window.animating || window.state.frame_requested.get();

            window.state.presentation.borrow_mut().settle(scheduled);
        }
    }

    /// Ends the run: the callbacks of windows that closed are called once more, errors are handled,
    /// and everything is taken down in the order that keeps the windows' handles valid.
    fn finish(mut self) -> Result<ExitCode, Error> {
        self.run_presented(true);

        // A run can end in a turn that still builds frames, which ask for things as every frame does.
        self.give_fullscreen_requests();

        // Any still-queued windows that never opened are cancelled cleanly.
        for queued in crate::app::take_queued_windows(self.app.shared.id) {
            self.cancel_queued_window(&queued.state);
        }

        // Windows still open when the run ends are gone with it: their presentation callbacks are
        // dropped uncalled, and handles that outlive the run read them as closed and not fullscreen.
        let states: Vec<Rc<WindowState>> = self.live.iter().map(|w| w.state.clone()).collect();

        for state in &states {
            state.mark_closed();
            state.presentation.borrow_mut().end();
        }

        // What the ending of the windows changed is seen by the effects that read it.
        flush_effects();

        for state in &states {
            self.fire_close_callbacks(state);
        }

        // What the windows showed ends with them, while the platform and the render thread are
        // still there and the run's errors can still be handled: the scopes of their views end, and
        // what they cleaned up is seen by whatever else reads it.
        for window in &mut self.live {
            window.content = Box::new(Gone);
        }

        flush_effects();

        self.handle_errors();

        self.teardown();

        if let Some(error) = self.render_error.take()
            && self.exit_error.is_none()
        {
            return Err(error);
        }

        match self.exit_error.take() {
            None => Ok(ExitCode::SUCCESS),
            Some(exception) => match exception.as_error() {
                Some(error) => Err(error.clone()),
                None => std::panic::resume_unwind(exception.into_payload()),
            },
        }
    }

    /// The render thread stops, then the windows are destroyed, then the platform goes. When the
    /// render thread did not stop it may still hold surfaces made from the windows, which are left
    /// alone, and so is the platform.
    fn teardown(&mut self) {
        // Done once: a run that ends in order is dropped after, and a run that panics is dropped.
        if self.platform.is_none() {
            return;
        }

        for queued in crate::app::take_queued_windows(self.app.shared.id) {
            queued.state.mark_closed();
            let _ = queued.state.take_close_callbacks();
        }

        let ids: Vec<WindowId> = self.live.iter().map(|w| w.id).collect();

        // With no render thread, as when starting failed, nothing would take the windows away.
        if self.thread.is_some() {
            let mut last = 0;

            for id in &ids {
                last = self
                    .mailbox
                    .post_command(RenderCommand::RemoveWindow(render_id(*id)));
            }

            if last > 0 {
                self.wait_render(last, REMOVE_TIMEOUT.max(self.app.stop_timeout.get()));
            }
        }

        let timeout = self.app.stop_timeout.get();
        let stopped = self
            .thread
            .take()
            .is_none_or(|thread| thread.stop_within(timeout));

        let Some(mut platform) = self.platform.take() else {
            return;
        };

        // Also where the platform is not freed: an answer would be for a run that does not hear it.
        platform.ask_before_quitting(None);
        self.app.shared.set_monitors(Vec::new());

        if !stopped || self.window_in_use {
            // The render thread (or an abandoned startup thread) may still use them: nothing of
            // the windows or the platform is freed.
            std::mem::forget(platform);

            return;
        }

        // A run that panicked did not say that its windows are gone. Nobody may take what the system called them for
        // windows that are still there.
        for window in &self.live {
            window.state.facts.set_native(None);
        }

        for id in ids {
            platform.destroy_window(id);
        }

        drop(platform);
    }
}
