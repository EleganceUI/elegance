//! The loop of a run: what happens in a turn, and in what order, and how a run starts and ends.
//!
//! A turn takes what the render thread reported, waits for something to happen unless something
//! already needs doing, handles events, runs queued work, calls the callbacks that have an answer,
//! posts a frame for each window that needs one, and settles what the app asked of its windows.

use crate::app::PendingWindow;
use crate::fullscreen::WindowFullscreen;
use crate::text_input::{TextInputRequest, TextInputRequests};
use crate::window::{ChromeRequest, WindowState};
use crate::{App, AppError, Backend, Built, FrameRequest, WindowContent, WindowHandle};
use elg_animation::{LayoutAnimationScope, set_frame_time, take_flush_animation};
use elg_core::ui_tasks::{begin_ui_tasks, end_ui_tasks, run_ui_tasks, set_ui_task_waker};
use elg_core::{
    AppCode, AppException, Error, ErrorAction, ErrorKind, app_frame_ended, begin_app_errors,
    end_app_errors, handle_app_errors, run_app_code, seconds_now, set_ui_thread,
};
use elg_geometry::Size;
use elg_platform::{AccessibilityAction, Event, InputEvent, Platform, WindowId};
use elg_reactive::{
    DeferEffects, cancel_all_timers, clear_lifecycle_actions, end_update, flush_effects,
    has_lifecycle_actions, has_scheduled_effects, next_timer_due, run_due_timers,
    run_lifecycle_actions,
};
use elg_render::{
    Call, FrameMailbox, RenderCommand, RenderThread, WindowFrame, WindowId as RenderId,
    call_presented,
};
use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Whether an app is running: the UI thread and the queue of its tasks are the process's.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// How long the first frames are waited for, in seconds, before the windows are shown anyway.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(1);

/// How long a window that closes is waited for to be removed from the render thread.
const REMOVE_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a turn that is animating waits for its last frame to be drawn, which paces it.
const ANIMATION_FRAME_TIMEOUT: Duration = Duration::from_millis(50);

/// What a run changes in the process, and puts back when it ends however it ends.
struct Session;

impl Session {
    fn begin(platform: &dyn Platform) -> Result<Self, Error> {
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

        Ok(Self)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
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
            scene: elg_display::Scene {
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
    /// The last frame built said something animates.
    animating: bool,
    /// The sequence of the last frame posted.
    last_frame: u64,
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
}

fn render_id(id: WindowId) -> RenderId {
    RenderId(id.0)
}

struct Run<'a> {
    app: &'a App,
    platform: Option<Box<dyn Platform>>,
    mailbox: Arc<FrameMailbox<RenderCommand>>,
    thread: Option<RenderThread>,
    live: Vec<Live>,
    /// The callbacks of windows that have closed, waiting to be called.
    closed_calls: Vec<Call>,
    quit: bool,
    /// What ends the run with an error, when the error handler said to.
    exit_error: Option<AppException>,
    /// What the render thread ended with, when it ended before the run did.
    render_error: Option<Error>,
}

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
    let _session = Session::begin(platform.as_ref())?;

    app.quit.store(false, Ordering::SeqCst);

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

    let mut run = Run {
        app,
        platform: Some(platform),
        mailbox,
        thread: None,
        live: Vec::new(),
        closed_calls: Vec::new(),
        quit: false,
        exit_error: None,
        render_error: None,
    };

    let started = run.start(pending, backend);

    if let Err(error) = started {
        run.teardown();

        return Err(error);
    }

    run.turns();
    run.finish()
}

impl Run<'_> {
    fn platform(&mut self) -> &mut dyn Platform {
        self.platform
            .as_deref_mut()
            .expect("the platform is there until the run ends")
    }

    /// Opens the windows, starts the render thread, and draws and shows the first frames.
    fn start(
        &mut self,
        pending: Vec<PendingWindow>,
        mut backend: Box<dyn Backend>,
    ) -> Result<(), Error> {
        for PendingWindow { desc, mut content } in pending {
            content.attach_menu_bar(&self.app.menu_bar, &self.app.handle());

            let id = self.platform().create_window(&desc.for_platform())?;
            let state = Rc::new(WindowState {
                presentation: RefCell::default(),
                frame_requested: Default::default(),
                close_requested: Default::default(),
                open: Default::default(),
                fullscreen: WindowFullscreen::new(),
                chrome: RefCell::default(),
                text_input: TextInputRequests::default(),
                clipboard: self.platform().clipboard(),
            });

            state.open.set(true);

            self.live.push(Live {
                id,
                content,
                handle: WindowHandle::of(state.clone()),
                state,
                dirty: true,
                animating: false,
                last_frame: 0,
                closed: false,
                title: desc.title.clone(),
                access_active: false,
                access_next: 0.0,
                access_stale: false,
                access_given: None,
            });
        }

        let first = self.live[0].id;
        let mailbox = self.mailbox.clone();

        let thread = {
            let platform = self.platform.as_deref().expect("there");
            let window = platform
                .window(first)
                .ok_or_else(|| Error::new(ErrorKind::Platform, "the first window is not there"))?;

            backend.start(mailbox, (render_id(first), window))?
        };

        self.thread = Some(thread);

        // What the renderer draws glyphs with is what text was laid out with.
        if let Some(fonts) = self.app.fonts.borrow().as_ref() {
            self.mailbox
                .post_command(RenderCommand::SetFonts(fonts.library().clone()));
        }

        for index in 1..self.live.len() {
            let id = self.live[index].id;
            let command = {
                let platform = self.platform.as_deref().expect("there");
                let window = platform
                    .window(id)
                    .ok_or_else(|| Error::new(ErrorKind::Platform, "a window is not there"))?;

                backend.add_window(render_id(id), window)?
            };

            self.mailbox.post_command(command);
        }

        // A window that has no surface to draw in until it is shown is shown first.
        if self.platform().shows_before_first_frame() {
            self.show_all();
        }

        set_frame_time(seconds_now());

        {
            // What moved in the layout of these frames moves in the animation of the last change.
            let _animated = LayoutAnimationScope::new(take_flush_animation());

            for index in 0..self.live.len() {
                self.post_frame(index);
            }
        }

        // Windows are shown once their first frame is ready, so that none appears blank.
        let last = self.live.iter().map(|w| w.last_frame).max().unwrap_or(0);

        self.mailbox.wait_until_done(last, FIRST_FRAME_TIMEOUT);
        self.collect_results();
        self.show_all();

        // Starting is a turn of its own: what the first frames' content asked is settled.
        self.settle();

        Ok(())
    }

    fn show_all(&mut self) {
        let ids: Vec<WindowId> = self.live.iter().map(|w| w.id).collect();

        for id in ids {
            if let Some(window) = self.platform().window(id) {
                window.show();
            }
        }
    }

    /// Builds the frame of a window and posts it.
    fn post_frame(&mut self, index: usize) {
        let id = self.live[index].id;

        // What a frame is asked for is cleared first, so that building it can ask again.
        self.live[index].dirty = false;
        self.live[index].state.frame_requested.set(false);

        let Some(request) = self.request_for(index, id) else {
            return;
        };

        let mut built: Option<Built> = None;

        {
            // Effects written to while a frame is built wait until it is built.
            let _defer = DeferEffects::new();
            let live = &mut self.live[index];

            run_app_code(AppCode::Body, || {
                built = Some(live.content.build(&request));
            });
        }

        let Some(built) = built else {
            // The content threw: no frame this time, and it is asked again when it is next needed.
            return;
        };

        let live = &mut self.live[index];

        live.animating = built.animating;

        let frame = WindowFrame::new(
            render_id(id),
            request.pixel_size,
            request.scale,
            Arc::new(built.scene),
        );

        live.last_frame = self.mailbox.post_frame(frame);

        live.state.presentation.borrow_mut().posted(live.last_frame);
    }

    fn request_for(&mut self, index: usize, id: WindowId) -> Option<FrameRequest> {
        let (pixel_size, scale) = {
            let window = self.platform().window(id)?;

            (window.pixel_size(), window.scale())
        };

        let scale = if scale > 0.0 { scale } else { 1.0 };

        Some(FrameRequest {
            window: self.live[index].handle.clone(),
            size: Size::new(pixel_size.0 as f32 / scale, pixel_size.1 as f32 / scale),
            scale,
            pixel_size,
            time: seconds_now(),
            fonts: self.app.fonts.borrow().clone(),
            fewer_effects: self
                .thread
                .as_ref()
                .and_then(RenderThread::effects)
                .is_some_and(|effects| effects == elg_gpu::Effects::Fewer),
            max_texture_side: self
                .thread
                .as_ref()
                .and_then(RenderThread::max_texture_side),
        })
    }

    /// Hands what the render thread reported to the windows' callbacks.
    fn collect_results(&mut self) {
        let waiting = self
            .live
            .iter()
            .any(|w| w.state.presentation.borrow().waiting());

        let mut results = Vec::new();

        self.mailbox.take_results(&mut results, waiting);

        for result in results {
            let window = self.live.iter().find(|w| render_id(w.id) == result.window);

            if let Some(window) = window {
                window
                    .state
                    .presentation
                    .borrow_mut()
                    .resulted(result.sequence, result.outcome);
            }
        }
    }

    /// Whether a callback can be called, or one asked from a callback waits for a turn of its own.
    fn presented_pending(&self) -> bool {
        !self.closed_calls.is_empty()
            || self.live.iter().any(|w| {
                let presentation = w.state.presentation.borrow();

                presentation.ready() || presentation.deferred()
            })
    }

    /// Calls the callbacks that have an answer, those of closed windows first. `closed_only`: only
    /// those, as the run ends.
    fn run_presented(&mut self, closed_only: bool) -> bool {
        let mut calls = std::mem::take(&mut self.closed_calls);

        if !closed_only {
            for window in &self.live {
                window
                    .state
                    .presentation
                    .borrow_mut()
                    .take_ready(&mut calls);
            }
        }

        let any = !calls.is_empty();

        call_presented(&mut calls);

        any
    }

    fn handle_errors(&mut self) {
        let slot = self.app.error_handler.clone();

        let ended = handle_app_errors(&mut |exception, code| {
            // Taken out while it runs, so that it can set another handler.
            let Some(mut handler) = slot.borrow_mut().take() else {
                return ErrorAction::Resume;
            };

            let answer = handler(&AppError::of(exception, code));

            let replaced = slot.borrow().is_some();

            if !replaced {
                *slot.borrow_mut() = Some(handler);
            }

            answer
        });

        if let Some(error) = ended
            && self.exit_error.is_none()
        {
            self.exit_error = Some(error);
            self.quit = true;
        }
    }

    fn deliver(&mut self, event: Event) {
        match event {
            Event::Quit => self.quit = true,
            Event::Wake => {}
            Event::Exposed(window)
            | Event::Resized { window, .. }
            | Event::ScaleChanged { window, .. } => self.mark_dirty(window),
            // Where a window is on the screen matters to what is placed relative to it, later.
            Event::FocusChanged { .. } | Event::Moved(_) => {}
            Event::VisibilityChanged { window, visible } => {
                self.mailbox.post_command(RenderCommand::SetVisible {
                    window: render_id(window),
                    visible,
                });

                if visible {
                    self.mark_dirty(window);
                }
            }
            Event::FullscreenChanged { window, fullscreen } => {
                if let Some(live) = self.live.iter().find(|w| w.id == window && !w.closed) {
                    live.state.fullscreen.reported(fullscreen);
                }
            }
            Event::Input { window, event } => self.deliver_input(window, event),
            Event::CloseRequested(window) => self.close_window(window),
            Event::AccessibilityRequested(window) => {
                if let Some(index) = self.live_index(window) {
                    self.live[index].access_active = true;
                    self.live[index].access_given = None;
                    self.give_accessibility(index);
                }
            }
            Event::AccessibilityEnded(window) => {
                if let Some(index) = self.live_index(window) {
                    self.live[index].access_active = false;
                    self.live[index].access_given = None;
                }
            }
            Event::AccessRequested {
                window,
                target,
                action,
            } => self.perform_accessibility(window, target, &action),
        }
    }

    fn live_index(&self, window: WindowId) -> Option<usize> {
        self.live.iter().position(|w| w.id == window && !w.closed)
    }

    /// Gives the screen readers of the window its tree, if it changed since they were given it.
    fn give_accessibility(&mut self, index: usize) {
        let window = self.live[index].id;
        let size = self
            .platform
            .as_deref()
            .and_then(|platform| platform.window(window))
            .map_or((0.0, 0.0), |w| {
                let scale = w.scale().max(f32::MIN_POSITIVE);
                let (width, height) = w.pixel_size();

                (width as f32 / scale, height as f32 / scale)
            });
        let live = &mut self.live[index];
        let mut tree = None;

        run_app_code(AppCode::EventHandler, || {
            tree = live.content.accessibility(&live.title, size);
        });

        live.access_next = seconds_now() + ACCESSIBILITY_INTERVAL;
        live.access_stale = false;

        let Some(tree) = tree else {
            return;
        };

        if live.access_given.as_ref() == Some(&tree) {
            return;
        }

        live.access_given = Some(tree.clone());

        self.platform().update_accessibility(window, &tree);
    }

    /// What a screen reader asks of a node: done by the content, as an event handler, after the
    /// tree was made again, since frames since the last time may have ended the elements it names.
    fn perform_accessibility(
        &mut self,
        window: WindowId,
        target: u64,
        action: &AccessibilityAction,
    ) {
        let Some(index) = self.live_index(window) else {
            return;
        };

        if self.live[index].access_stale {
            self.give_accessibility(index);
        }

        set_frame_time(seconds_now());

        let mut done = false;

        {
            let _defer = DeferEffects::new();
            let live = &mut self.live[index];

            run_app_code(AppCode::EventHandler, || {
                done = live.content.perform_accessibility(target, action);
            });
        }

        flush_effects();

        if done {
            self.live[index].dirty = true;
        }
    }

    /// After the frames of a turn: the trees of the windows that screen readers watch.
    fn give_accessibility_after_frames(&mut self) {
        let now = seconds_now();

        for index in 0..self.live.len() {
            if self.live[index].closed || !self.live[index].access_active {
                continue;
            }

            if now >= self.live[index].access_next {
                self.give_accessibility(index);
            } else {
                self.live[index].access_stale = true;
            }
        }
    }

    /// Gives what the user did to the window's content, as an event handler.
    fn deliver_input(&mut self, window: WindowId, mut event: InputEvent) {
        let Some(index) = self.live.iter().position(|w| w.id == window && !w.closed) else {
            return;
        };

        // A wheel that is not fine and has Shift held scrolls across, as it does in a browser.
        if let InputEvent::Scroll {
            dx,
            dy,
            precise: false,
            modifiers,
            ..
        } = &mut event
            && modifiers.shift
            && *dx == 0.0
        {
            std::mem::swap(dx, dy);
        }

        // Handlers that start animations see the time of the event.
        set_frame_time(seconds_now());

        let mut needs_frame = false;

        {
            let _defer = DeferEffects::new();
            let live = &mut self.live[index];
            let handle = live.handle.clone();

            run_app_code(AppCode::EventHandler, || {
                needs_frame = live.content.input(&handle, &event);
            });
        }

        flush_effects();

        if needs_frame {
            self.live[index].dirty = true;
        }
    }

    /// Lets each window's content see what the turn did, once effects have run: what became
    /// disabled lets go, what moved is looked at again, and what was waiting is done, as an event
    /// handler.
    fn update_contents(&mut self) {
        set_frame_time(seconds_now());

        for index in 0..self.live.len() {
            if self.live[index].closed {
                continue;
            }

            let live = &mut self.live[index];
            let handle = live.handle.clone();
            let mut needs_frame = false;

            run_app_code(AppCode::EventHandler, || {
                needs_frame = live.content.update(&handle);
            });

            flush_effects();

            if needs_frame {
                self.live[index].dirty = true;
            }
        }
    }

    fn mark_dirty(&mut self, window: WindowId) {
        if let Some(live) = self.live.iter_mut().find(|w| w.id == window && !w.closed) {
            live.dirty = true;
        }
    }

    /// A window closes: its callbacks are handed over, and it goes. The last window closing ends the
    /// app, and is taken down with the rest at the end of the run.
    fn close_window(&mut self, window: WindowId) {
        let Some(index) = self.live.iter().position(|w| w.id == window && !w.closed) else {
            return;
        };

        let open = self.live.iter().filter(|w| !w.closed).count();

        self.live[index].closed = true;
        self.live[index].state.open.set(false);
        self.live[index].state.fullscreen.gone();
        self.live[index]
            .state
            .presentation
            .borrow_mut()
            .close(&mut self.closed_calls);

        if open <= 1 {
            self.quit = true;

            return;
        }

        if !self.remove_from_render_thread(window) {
            // The render thread may still draw in it: it is hidden, and left to the end of the run,
            // when the render thread is stopped before any window is destroyed.
            if let Some(platform_window) = self.platform().window(window) {
                platform_window.hide();
            }

            return;
        }

        let gone = self.live.remove(index);

        drop(gone);

        self.platform().destroy_window(window);
    }

    /// Whether the render thread has removed the window, which it is waited for.
    fn remove_from_render_thread(&mut self, window: WindowId) -> bool {
        let sequence = self
            .mailbox
            .post_command(RenderCommand::RemoveWindow(render_id(window)));

        self.mailbox.wait_until_done(sequence, REMOVE_TIMEOUT)
    }

    /// Turns until the app quits.
    fn turns(&mut self) {
        while !self.quit {
            self.turn();
        }
    }

    /// Windows whose content says something changed need a frame.
    fn poll_changes(&mut self) {
        for live in &mut self.live {
            if !live.closed && live.content.changed() {
                live.dirty = true;
            }
        }
    }

    /// A render thread that has ended while the run goes on ends the run: nothing more is drawn.
    fn check_render_thread(&mut self) {
        let ended = self.thread.as_ref().is_some_and(RenderThread::is_finished);

        if ended && self.render_error.is_none() {
            let error = self
                .thread
                .as_ref()
                .and_then(RenderThread::error)
                .unwrap_or_else(|| Error::gpu("the render thread ended"));

            self.render_error = Some(error);
            self.quit = true;
        }
    }

    fn turn(&mut self) {
        // What the render thread reported is known before the turn; callbacks asked while callbacks
        // were called join it.
        self.collect_results();
        self.check_render_thread();

        let presented_due = self.presented_pending();

        for window in &self.live {
            window.state.presentation.borrow_mut().begin_turn();
        }

        // Errors reported since the last turn, before the loop decides whether to wait: one that
        // ends the run must not wait for an event.
        self.handle_errors();

        if self.app.quit.load(Ordering::SeqCst) {
            self.quit = true;
        }

        self.poll_changes();

        // A window that has closed and is kept until the end of the run asks for nothing.
        let animating = self.live.iter().any(|w| !w.closed && w.animating);
        let wanted = self.live.iter().any(|w| {
            !w.closed
                && (w.dirty
                    || w.state.frame_requested.get()
                    || w.state.close_requested.get()
                    || w.state.fullscreen.has_requests()
                    || !w.state.chrome.borrow().is_empty()
                    || !w.state.text_input.is_empty()
                    || (w.access_stale && seconds_now() >= w.access_next))
        });
        let busy = animating
            || wanted
            || presented_due
            || self.quit
            || has_lifecycle_actions()
            || has_scheduled_effects();

        if !busy {
            // The next timer, or the next time a window has something to do.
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
            let timeout = next_timer_due()
                .into_iter()
                .chain(wakes)
                .chain(access)
                .min_by(f64::total_cmp)
                .map(|due| Duration::from_secs_f64((due - seconds_now()).max(0.0)));

            if let Some(event) = self.platform().wait_event(timeout) {
                self.deliver(event);
            }
        }

        while let Some(event) = self.platform().poll_event() {
            self.deliver(event);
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

        if self.app.quit.load(Ordering::SeqCst) {
            self.quit = true;
        }

        let closing: Vec<WindowId> = self
            .live
            .iter()
            .filter(|w| w.state.close_requested.replace(false) && !w.closed)
            .map(|w| w.id)
            .collect();

        for window in closing {
            self.close_window(window);
        }

        // After everything that can change state in the turn, so that what that disabled lets
        // go, and what follows focus reaches the platform, in this turn.
        self.update_contents();

        self.give_fullscreen_requests();
        self.give_text_input_requests();

        // What effects changed since the turn began is in this turn's frames.
        self.poll_changes();

        set_frame_time(seconds_now());

        {
            // The same animation lays out the frames of every window of the turn.
            let _animated = LayoutAnimationScope::new(take_flush_animation());

            for index in 0..self.live.len() {
                let live = &self.live[index];

                if !live.closed
                    && (live.dirty || live.animating || live.state.frame_requested.get())
                {
                    self.post_frame(index);
                }
            }
        }

        self.give_accessibility_after_frames();

        end_update();
        app_frame_ended();

        self.settle();

        // A turn that animates waits for its last frame to be drawn, which paces it.
        let last = self
            .live
            .iter()
            .filter(|w| w.animating)
            .map(|w| w.last_frame)
            .max();

        if let Some(last) = last {
            self.mailbox.wait_until_done(last, ANIMATION_FRAME_TIMEOUT);
        }
    }

    /// Gives the platform the requests to enter or leave fullscreen that windows were asked for, in
    /// the order they were made, however the windows are.
    fn give_fullscreen_requests(&mut self) {
        let requests: Vec<(WindowId, Vec<bool>)> = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .map(|w| (w.id, w.state.fullscreen.take_requests()))
            .filter(|(_, requests)| !requests.is_empty())
            .collect();

        for (id, requests) in requests {
            let Some(window) = self.platform().window(id) else {
                continue;
            };

            for fullscreen in requests {
                window.request_fullscreen(fullscreen);
            }
        }

        self.give_chrome_requests();
    }

    /// Gives the platform what windows were asked that their title bars do.
    fn give_chrome_requests(&mut self) {
        let requests: Vec<(WindowId, Vec<ChromeRequest>)> = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .map(|w| (w.id, std::mem::take(&mut *w.state.chrome.borrow_mut())))
            .filter(|(_, requests)| !requests.is_empty())
            .collect();

        for (id, requests) in requests {
            let Some(window) = self.platform().window(id) else {
                continue;
            };

            for request in requests {
                match request {
                    ChromeRequest::Minimize => window.request_minimize(),
                    ChromeRequest::ToggleMaximize => window.request_toggle_maximize(),
                }
            }
        }
    }

    /// Gives the platform what windows were asked about text input, in the order it was asked.
    fn give_text_input_requests(&mut self) {
        let requests: Vec<(WindowId, Vec<TextInputRequest>)> = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .map(|w| (w.id, w.state.text_input.take()))
            .filter(|(_, requests)| !requests.is_empty())
            .collect();

        for (id, requests) in requests {
            let Some(window) = self.platform().window(id) else {
                continue;
            };

            for request in requests {
                match request {
                    TextInputRequest::Start { secure } => window.start_text_input(secure),
                    TextInputRequest::Stop => window.stop_text_input(),
                    TextInputRequest::Area { area, cursor } => {
                        window.set_text_input_area(area, cursor);
                    }
                }
            }
        }
    }

    /// The turn is over: what was asked in it is about the frame that is scheduled, or the last one
    /// drawn.
    fn settle(&mut self) {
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

        // Windows still open when the run ends are gone with it: their callbacks are dropped
        // uncalled, and handles that outlive the run read them as not fullscreen.
        for window in &self.live {
            window.state.open.set(false);
            window.state.fullscreen.gone();
            window.state.presentation.borrow_mut().end();
        }

        // What the ending of the windows changed is seen by the effects that read it.
        flush_effects();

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
                self.mailbox.wait_until_done(last, REMOVE_TIMEOUT);
            }
        }

        let stopped = self.thread.take().is_none_or(RenderThread::stop);

        let Some(mut platform) = self.platform.take() else {
            return;
        };

        if !stopped {
            // The render thread may still use them: nothing of the windows or the platform is freed.
            std::mem::forget(platform);

            return;
        }

        for id in ids {
            platform.destroy_window(id);
        }

        drop(platform);
    }
}
