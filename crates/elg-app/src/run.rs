//! The loop of a run: what happens in a turn, and in what order, and how a run starts and ends.
//!
//! A turn takes what the render thread reported, waits for something to happen unless something
//! already needs doing, handles events, runs queued work, calls the callbacks that have an answer,
//! posts a frame for each window that needs one, and settles what the app asked of its windows.

use crate::app::PendingWindow;
use crate::custom_frame::{CustomFrame, FrameNow, PressAction};
use crate::facts::WindowFacts;
use crate::fullscreen::WindowFullscreen;
use crate::popup::{POPUP_MARGIN, PopupLive, PopupOp};
use crate::text_input::{TextInputRequest, TextInputRequests};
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
    AccessibilityAction, Event, InputEvent, Platform, PointerButton, PopupSpec, WindowId,
};
use elg_reactive::{
    DeferEffects, cancel_all_timers, clear_lifecycle_actions, end_update, flush_effects,
    has_lifecycle_actions, has_scheduled_effects, next_timer_due, run_due_timers,
    run_lifecycle_actions,
};
use elg_render::{
    Call, FrameMailbox, RenderCommand, RenderThread, WindowFrame, WindowId as RenderId,
    call_presented,
};
use elg_ui::{PopupRequest, ViewExt, place_floating};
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
    /// A press closed a popup: it and its release are not for what is in the window.
    swallowing_press: bool,
    /// The system gave the window the keyboard focus, and has not taken it.
    focused: bool,
    /// What is behind the window shows through where nothing is drawn: the surface is made to blend
    /// with it, for a window that was asked to, or is faded, or is a popup.
    see_through: bool,
    /// Content draws no background of its own: the window was asked to be transparent, or is a popup.
    /// A window that is only faded draws its background, in the faded layer.
    draws_clear: bool,
    /// The colour the window was asked to have where no view draws.
    background: Option<elg_paint::Color>,
    /// How opaque the whole window is.
    opacity: f32,
    /// What presses in the window do before they are the content's, where the app gives it a frame.
    frame: CustomFrame,
    /// Where the pointer was last in the window, in points; none once it has left.
    pointer: Option<(f32, f32)>,
}

/// What the views that asked for a popup do when it closes.
type OnClose = Rc<dyn Fn()>;

fn render_id(id: WindowId) -> RenderId {
    RenderId(id.0)
}

struct Run<'a> {
    app: &'a App,
    platform: Option<Box<dyn Platform>>,
    /// What adds windows to the render thread, which windows opened during the run need.
    backend: Option<Box<dyn Backend>>,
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
    /// A window lost the keyboard focus since the events of the turn were looked at.
    focus_lost: bool,
    /// The inspector, which F12 opens.
    inspector: crate::inspector::Host,
    /// The window that last had its cursor set and what it was set to, so that it is set when that
    /// changes and not each turn.
    cursor: Option<(WindowId, elg_platform::Cursor)>,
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
    let desktop = app
        .desktop
        .borrow()
        .clone()
        .unwrap_or_else(|| Arc::new(elg_platform::desktop::NoDesktop));
    let _session = Session::begin(platform.as_ref(), desktop)?;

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
        backend: Some(backend),
        mailbox,
        thread: None,
        live: Vec::new(),
        closed_calls: Vec::new(),
        quit: false,
        exit_error: None,
        render_error: None,
        focus_lost: false,
        cursor: None,
        inspector: crate::inspector::Host::new(app.inspector.get()),
    };

    let started = run.start(pending);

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

    /// Makes a window and its place in the run, as the platform makes it hidden.
    fn make_live(
        &mut self,
        desc: &elg_platform::WindowDesc,
        content: Box<dyn WindowContent>,
        popup: Option<PopupLive>,
    ) -> Result<usize, Error> {
        let id = self.platform().create_window(desc)?;
        let popup_made = popup.is_some();
        let state = Rc::new(WindowState {
            presentation: RefCell::default(),
            frame_requested: Default::default(),
            close_requested: Default::default(),
            open: Default::default(),
            fullscreen: WindowFullscreen::new(),
            facts: WindowFacts::new(desc.title_bar),
            chrome: RefCell::default(),
            popups: Default::default(),
            text_input: TextInputRequests::default(),
            clipboard: self.platform().clipboard(),
        });

        // What floats in a popup is a popup of it, as with a submenu.
        state
            .popups
            .set_supported(self.platform().supports_popups());
        state.open.set(true);

        self.live.push(Live {
            id,
            content,
            handle: WindowHandle::of(state.clone()),
            state,
            dirty: true,
            exposed: false,
            animating: false,
            last_frame: 0,
            closed: false,
            title: desc.title.clone(),
            access_active: false,
            access_next: 0.0,
            access_stale: false,
            access_given: None,
            popup,
            swallowing_press: false,
            focused: false,
            see_through: desc.transparent || popup_made,
            draws_clear: desc.transparent || popup_made,
            background: None,
            opacity: 1.0,
            frame: CustomFrame::new(desc.title_bar, desc.resizable, elg_core::Os::current()),
            pointer: None,
        });

        Ok(self.live.len() - 1)
    }

    /// Opens the windows, starts the render thread, and draws and shows the first frames.
    fn start(&mut self, pending: Vec<PendingWindow>) -> Result<(), Error> {
        for PendingWindow { desc, mut content } in pending {
            content.attach_menu_bar(&self.app.menu_bar, &self.app.handle());

            let index = self.make_live(&desc.for_platform(), content, None)?;

            self.live[index].background = desc.background;
            self.live[index].draws_clear = desc.transparent;
            self.live[index].opacity = desc.opacity;
        }

        let first = self.live[0].id;
        let mailbox = self.mailbox.clone();

        let thread = {
            let platform = self.platform.as_deref().expect("there");
            let window = platform
                .window(first)
                .ok_or_else(|| Error::new(ErrorKind::Platform, "the first window is not there"))?;
            let see_through = self.live[0].see_through;

            self.backend.as_mut().expect("the backend is there").start(
                mailbox,
                (render_id(first), window),
                see_through,
            )?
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

                self.backend
                    .as_mut()
                    .expect("the backend is there")
                    .add_window(render_id(id), window, self.live[index].see_through)?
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

        if self.live[index].popup.is_some() {
            self.fit_popup(index);
        }

        let Some(request) = self.request_for(index, id) else {
            return;
        };

        let mut built: Option<Built> = None;
        let started = std::time::Instant::now();

        {
            // Effects written to while a frame is built wait until it is built.
            let _defer = DeferEffects::new();
            let live = &mut self.live[index];

            run_app_code(AppCode::Body, || {
                built = Some(live.content.build(&request));
            });
        }

        let build_seconds = started.elapsed().as_secs_f64();

        let Some(mut built) = built else {
            // The content threw: no frame this time, and it is asked again when it is next needed.
            return;
        };

        // What the inspector says of the frame, and what it marks in it.
        self.inspector
            .on_target_frame(id, &mut built.scene, build_seconds, seconds_now());

        let live = &mut self.live[index];

        live.animating = built.animating;

        let mut frame = WindowFrame::new(
            render_id(id),
            request.pixel_size,
            request.scale,
            Arc::new(built.scene),
        );

        frame.show_again = std::mem::take(&mut live.exposed);

        live.last_frame = self.mailbox.post_frame(frame);

        live.state.presentation.borrow_mut().posted(live.last_frame);
    }

    fn request_for(&mut self, index: usize, id: WindowId) -> Option<FrameRequest> {
        let (pixel_size, scale) = {
            let window = self.platform().window(id)?;

            (window.pixel_size(), window.scale())
        };

        let scale = if scale > 0.0 { scale } else { 1.0 };

        // A popup is drawn at the size it was put at, whether the window system has made it that
        // size yet or not.
        let pixel_size = match &self.live[index].popup {
            Some(popup) => (
                (popup.frame.2 * scale - 0.01).ceil().max(1.0) as u32,
                (popup.frame.3 * scale - 0.01).ceil().max(1.0) as u32,
            ),
            None => pixel_size,
        };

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
                .is_some_and(|effects| effects == elg_render::gpu::Effects::Fewer),
            max_texture_side: self
                .thread
                .as_ref()
                .and_then(RenderThread::max_texture_side),
            see_through: self.live[index].draws_clear,
            background: self.live[index].background,
            opacity: self.live[index].opacity,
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
            Event::Exposed(window) => {
                self.mark_dirty(window);
                self.mark_exposed(window);
            }
            Event::Resized { window, .. } | Event::ScaleChanged { window, .. } => {
                self.mark_dirty(window);
                self.replace_popups_of(window);
            }
            Event::FocusChanged { window, focused } => self.focus_changed(window, focused),
            // What is placed relative to a window is put again where it is.
            Event::Moved(window) => self.replace_popups_of(window),
            Event::VisibilityChanged { window, visible } => {
                self.mailbox.post_command(RenderCommand::SetVisible {
                    window: render_id(window),
                    visible,
                });

                if visible {
                    self.mark_dirty(window);
                } else {
                    self.close_popups_near(window);
                }
            }
            Event::FullscreenChanged { window, fullscreen } => {
                if let Some(live) = self.live.iter().find(|w| w.id == window && !w.closed) {
                    live.state.fullscreen.reported(fullscreen);
                }
            }
            Event::MaximizedChanged { window, maximized } => {
                if let Some(live) = self.live.iter().find(|w| w.id == window && !w.closed) {
                    live.state.facts.set_maximized(maximized);
                }
            }
            Event::Input { window, event } => self.deliver_input(window, event),
            Event::CloseRequested(window) => {
                // What the system asks of a popup is what the user closing it is.
                match self.popup_close_of(window) {
                    Some(on_close) => {
                        run_app_code(AppCode::EventHandler, || on_close());
                    }
                    None => self.close_window(window),
                }
            }
            Event::AccessibilityRequested(window) => {
                if let Some(index) = self
                    .live_index(window)
                    .filter(|i| self.live[*i].popup.is_none())
                {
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

    /// What the views that asked for a window do when it is closed, if it is a popup.
    fn popup_close_of(&self, window: WindowId) -> Option<Rc<dyn Fn()>> {
        self.live
            .iter()
            .find(|w| w.id == window && !w.closed)
            .and_then(|w| w.popup.as_ref())
            .map(|popup| popup.on_close.clone())
    }

    /// A window of the app gained or lost the keyboard focus, which is looked at once the events of
    /// the turn have all been heard: one window losing it as another gains it is no loss.
    fn focus_changed(&mut self, window: WindowId, focused: bool) {
        if let Some(live) = self.live.iter_mut().find(|w| w.id == window && !w.closed) {
            // Only a window that had the focus can lose it: some systems say that one that never
            // had it does not.
            if live.focused && !focused {
                self.focus_lost = true;
            }

            live.focused = focused;
            live.state.facts.set_active(focused);
        }
    }

    /// When none of the windows of the app has the keyboard focus after one lost it, the popups that
    /// a press outside closes go, as the user's going elsewhere is a press outside.
    fn check_focus(&mut self) {
        if !std::mem::take(&mut self.focus_lost) || self.live.iter().any(|w| !w.closed && w.focused)
        {
            return;
        }

        let closing: Vec<Rc<dyn Fn()>> = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .filter_map(|w| w.popup.as_ref())
            .filter(|popup| popup.dismiss.outside_click || popup.tooltip)
            .map(|popup| popup.on_close.clone())
            .collect();

        for on_close in closing {
            run_app_code(AppCode::EventHandler, || on_close());
        }
    }

    /// What floats near a window that cannot be seen is closed, as the user's: it would stay over
    /// whatever is there.
    fn close_popups_near(&mut self, window: WindowId) {
        if self
            .live
            .iter()
            .any(|w| w.id == window && w.popup.is_some())
        {
            return;
        }

        let closing: Vec<Rc<dyn Fn()>> = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .filter_map(|w| w.popup.as_ref())
            .filter(|popup| popup.parent == window)
            .map(|popup| popup.on_close.clone())
            .collect();

        for on_close in closing {
            run_app_code(AppCode::EventHandler, || on_close());
        }
    }

    /// Asks each window whose content covers its title bar where the controls of the system over it
    /// are, and tells the views that read it if that is not where they were.
    fn refresh_system_controls(&self) {
        for live in &self.live {
            if live.closed || live.state.facts.title_bar() != elg_platform::TitleBar::Integrated {
                continue;
            }

            let platform = self.platform.as_deref();

            if let Some(window) = platform.and_then(|platform| platform.window(live.id)) {
                live.state
                    .facts
                    .set_controls(window.system_controls_frame());
            }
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

        self.note_pointer(index, &event);

        // F12 is the inspector's, before it is anyone else's.
        let inspectable = self.live[index].content.inspected().is_some();
        let modal = self.top_menu().is_some();

        if self.live[index].popup.is_none()
            && self.inspector.key(
                window,
                &event,
                inspectable || self.inspector.is_tool(window),
                modal,
            )
        {
            return;
        }

        if self.menus_take(window, &event) {
            return;
        }

        if self.dismiss_popups(window, &event) {
            // What closed the popup is not for the window it landed in, as with what floats in it.
            if matches!(event, InputEvent::PointerButton { pressed: true, .. }) {
                self.live[index].swallowing_press = true;
            }

            return;
        }

        // While an element is being picked, a press is the pick's, and not the window's.
        if let Some(press) = self.inspector.pointer(window, &event) {
            if press {
                self.live[index].swallowing_press = true;
            }

            return;
        }

        if self.press_on_frame(index, &event) {
            return;
        }

        if matches!(event, InputEvent::PointerButton { pressed: false, .. })
            && std::mem::take(&mut self.live[index].swallowing_press)
        {
            return;
        }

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

    /// Notes where the pointer is, and forgets a press that was taken whose release never came: a
    /// system that moves or resizes a window with the pointer may keep the release.
    fn note_pointer(&mut self, index: usize, event: &InputEvent) {
        let live = &mut self.live[index];

        match event {
            InputEvent::PointerMoved { position, .. } => live.pointer = Some(*position),
            InputEvent::PointerLeft => live.pointer = None,
            InputEvent::PointerButton {
                pressed, position, ..
            } => {
                live.pointer = Some(*position);

                if *pressed {
                    live.swallowing_press = false;
                }
            }
            _ => {}
        }
    }

    /// What the window is now, for the frame the app gave it.
    fn frame_now(&self, index: usize) -> Option<FrameNow> {
        let live = &self.live[index];
        let window = self.platform.as_deref()?.window(live.id)?;
        let (width, height) = window.pixel_size();
        let scale = window.scale();
        let scale = if scale > 0.0 { scale } else { 1.0 };

        Some(FrameNow {
            size: (width as f32 / scale, height as f32 / scale),
            maximized: window.is_maximized(),
            fullscreen: live.state.fullscreen.read(),
        })
    }

    /// A press of the left button on an edge or a drag area of a window that has a frame of the
    /// app's is the window system's to move or resize by, and not the content's: it is taken here,
    /// and so is its release. Returns whether it was taken.
    fn press_on_frame(&mut self, index: usize, event: &InputEvent) -> bool {
        let InputEvent::PointerButton {
            pressed: true,
            position,
            button: PointerButton::Left,
            clicks,
            ..
        } = event
        else {
            return false;
        };

        if self.live[index].popup.is_some() {
            return false;
        }

        let Some(now) = self.frame_now(index) else {
            return false;
        };

        let live = &self.live[index];
        let action = live.frame.press(*position, *clicks, &now, |point| {
            live.content.drags_window_at(point)
        });
        let Some(action) = action else {
            return false;
        };

        let id = live.id;

        if let Some(window) = self.platform().window(id) {
            match action {
                PressAction::Resize(edge) => window.request_drag_resize(edge),
                PressAction::Move => window.request_drag_move(),
                // What the person set for a double press of a title bar, where the system has a setting.
                PressAction::ToggleMaximized => match window.title_bar_double_click() {
                    elg_platform::controls::DoubleClick::Maximize => {
                        window.request_toggle_maximize()
                    }
                    elg_platform::controls::DoubleClick::Minimize => window.request_minimize(),
                    elg_platform::controls::DoubleClick::Nothing => {}
                },
            }
        }

        self.live[index].swallowing_press = true;

        true
    }

    /// The cursor of a window: the shape of the edge that the pointer is on, if the app gave the
    /// window a frame and it is on one, and else what the content wants.
    fn cursor_of(&self, index: usize) -> Option<elg_platform::Cursor> {
        let live = &self.live[index];

        if let Some(point) = live.pointer
            && live.popup.is_none()
            && let Some(now) = self.frame_now(index)
            && let Some(edge) = live.frame.edge_at(point, &now)
        {
            return Some(edge.cursor());
        }

        live.content.cursor()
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

    /// Has the next frame of the window shown again: what the window system had of it is gone.
    fn mark_exposed(&mut self, window: WindowId) {
        if let Some(live) = self.live.iter_mut().find(|w| w.id == window && !w.closed) {
            live.exposed = true;
        }
    }

    fn mark_dirty(&mut self, window: WindowId) {
        if let Some(live) = self.live.iter_mut().find(|w| w.id == window && !w.closed) {
            live.dirty = true;
        }
    }

    /// A window closes: its callbacks are handed over, and it goes. The last window closing ends the
    /// app, and is taken down with the rest at the end of the run.
    /// Does what F12 asked of the inspector.
    #[cfg(feature = "inspector")]
    fn process_inspector(&mut self) {
        let Some(toggle) = self.inspector.take_pending() else {
            return;
        };

        match toggle {
            crate::inspector::Toggle::Close => self.close_inspector(),
            crate::inspector::Toggle::Open(target) => {
                // One at a time: it moves to the window that asked.
                self.close_inspector();
                self.open_inspector(target);
            }
        }
    }

    #[cfg(feature = "inspector")]
    fn open_inspector(&mut self, target: WindowId) {
        let Some(index) = self.live_index(target) else {
            return;
        };
        let name = match self.live[index].title.as_str() {
            "" => "Window".to_owned(),
            title => title.to_owned(),
        };
        let desc = elg_platform::WindowDesc {
            title: format!("Inspector — {name}"),
            size: (480.0, 720.0),
            ..elg_platform::WindowDesc::default()
        };
        let Some(tree) = self.live[index].content.inspected() else {
            return;
        };
        let (view, model) = crate::inspector::make(&name, tree);

        model.set_target(self.live[index].handle.clone());
        let content = ViewContent::new(view);

        match self.open_tool_window(&desc, Box::new(content)) {
            Ok(tool) => self.inspector.opened(tool, target, model),
            Err(error) => elg_core::log_warning(&format!("the inspector can't open: {error}")),
        }
    }

    #[cfg(feature = "inspector")]
    fn close_inspector(&mut self) {
        let Some(tool) = self.inspector.tool() else {
            return;
        };

        self.inspector.closed();
        self.close_tool_window(tool);
    }

    /// Opens a window of the app's own, which is not one of its windows, during the run.
    #[cfg(feature = "inspector")]
    fn open_tool_window(
        &mut self,
        desc: &elg_platform::WindowDesc,
        content: Box<dyn WindowContent>,
    ) -> Result<WindowId, Error> {
        let index = self.make_live(desc, content, None)?;
        let id = self.live[index].id;

        let added = {
            let platform = self.platform.as_deref().expect("there");

            platform
                .window(id)
                .ok_or_else(|| Error::new(ErrorKind::Platform, "a window is not there"))
                .and_then(|window| {
                    self.backend
                        .as_mut()
                        .expect("the backend is there")
                        .add_window(render_id(id), window, self.live[index].see_through)
                })
        };

        match added {
            Ok(command) => {
                self.mailbox.post_command(command);
            }
            Err(error) => {
                self.live.remove(index);
                self.platform().destroy_window(id);

                return Err(error);
            }
        }

        set_frame_time(seconds_now());

        self.post_frame(index);

        // Shown once its first frame is drawn, so that it does not appear blank.
        let last = self.live[index].last_frame;

        self.mailbox.wait_until_done(last, FIRST_FRAME_TIMEOUT);

        if let Some(window) = self.platform().window(id) {
            window.show();
        }

        Ok(id)
    }

    /// Closes a window of the app's own. What it shows is let go of before the window is, so that
    /// nothing reads what it showed.
    #[cfg(feature = "inspector")]
    fn close_tool_window(&mut self, window: WindowId) {
        self.destroy_popups_of(window);

        let Some(index) = self.live.iter().position(|w| w.id == window && !w.closed) else {
            return;
        };

        self.live[index].content = Box::new(Gone);

        flush_effects();

        self.live[index].closed = true;
        self.live[index].state.open.set(false);

        if !self.remove_from_render_thread(window) {
            // The render thread may still draw in it: it is hidden, and left to the end of the run.
            if let Some(platform_window) = self.platform().window(window) {
                platform_window.hide();
            }

            return;
        }

        let gone = self.live.remove(index);

        drop(gone);

        self.platform().destroy_window(window);
    }

    fn close_window(&mut self, window: WindowId) {
        if !self.live.iter().any(|w| w.id == window && !w.closed) {
            return;
        }

        // The inspector is not an app window: closing it does not quit. The window it shows takes it
        // along when that closes, so that it is never the last window left.
        #[cfg(feature = "inspector")]
        {
            if self.inspector.is_tool(window) {
                self.close_inspector();

                return;
            }

            if self.inspector.target() == Some(window) {
                self.close_inspector();
            }
        }

        // What floats near a window goes with it.
        self.destroy_popups_of(window);

        let Some(index) = self.live.iter().position(|w| w.id == window && !w.closed) else {
            return;
        };
        let open = self
            .live
            .iter()
            .filter(|w| !w.closed && w.popup.is_none())
            .count();

        self.live[index].closed = true;
        self.live[index].state.open.set(false);
        self.live[index].state.fullscreen.gone();
        self.live[index].state.facts.gone();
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

    /// Does what views asked of the host of popups: opens the windows, takes them away, and tells
    /// them where what they are near is.
    fn process_popups(&mut self) {
        self.check_focus();

        let parents: Vec<(WindowId, Vec<PopupOp>)> = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .map(|w| (w.id, w.state.popups.take()))
            .filter(|(_, ops)| !ops.is_empty())
            .collect();

        for (parent, ops) in parents {
            for op in ops {
                match op {
                    PopupOp::Open { popup, request } => self.open_popup(parent, popup, request),
                    PopupOp::Close(popup) => self.close_popup(parent, popup),
                    PopupOp::CloseMenus(level) => self.close_menus_from(level),
                    PopupOp::Move(popup, anchor) => {
                        if let Some(live) = self.popup_of(parent, popup)
                            && let Some(popup) = &mut live.popup
                            && popup.anchor != anchor
                        {
                            popup.anchor = anchor;
                            popup.stale = true;
                            live.dirty = true;
                        }
                    }
                }
            }
        }
    }

    fn popup_of(&mut self, parent: WindowId, popup: u64) -> Option<&mut Live> {
        self.live.iter_mut().find(|w| {
            !w.closed
                && w.popup
                    .as_ref()
                    .is_some_and(|live| live.parent == parent && live.popup == popup)
        })
    }

    /// Makes the window of a popup, puts it by what it is near, draws it and shows it.
    fn open_popup(&mut self, parent: WindowId, popup: u64, request: PopupRequest) {
        // A menu opens over the menus beside it and below it, which close.
        if request.menu {
            self.close_menus_from(request.level);
        }

        let environment = request.environment.clone();
        let mut view = None;

        run_app_code(AppCode::Body, || {
            view = Some((request.content)(&environment));
        });

        let Some(view) = view else {
            (request.on_close)();

            return;
        };
        let mut content = ViewContent::new(view.padding(POPUP_MARGIN))
            .with_environment(environment)
            .transparent();

        if request.menu {
            content = content.menu_navigation();
        }
        let desc = elg_platform::WindowDesc {
            title: String::new(),
            size: (1.0, 1.0),
            resizable: false,
            popup: Some(PopupSpec {
                parent,
                tooltip: request.tooltip,
            }),
            ..elg_platform::WindowDesc::default()
        };
        let live = PopupLive {
            parent,
            popup,
            anchor: request.anchor,
            placement: request.placement,
            dismiss: request.dismiss,
            tooltip: request.tooltip,
            menu: request.menu,
            level: request.level,
            on_close: request.on_close.clone(),
            frame: (0.0, 0.0, 1.0, 1.0),
            stale: true,
        };

        let made = self.make_live(&desc, Box::new(content), Some(live));
        let Ok(index) = made else {
            (request.on_close)();

            return;
        };
        let id = self.live[index].id;
        let added = {
            let platform = self.platform.as_deref().expect("there");

            platform.window(id).and_then(|window| {
                self.backend
                    .as_mut()
                    .expect("the backend is there")
                    .add_window(render_id(id), window, true)
                    .ok()
            })
        };

        let Some(command) = added else {
            self.live.remove(index);
            self.platform().destroy_window(id);
            (request.on_close)();

            return;
        };

        self.mailbox.post_command(command);

        set_frame_time(seconds_now());

        self.post_frame(index);

        // Shown once its first frame is drawn, so that it does not appear blank.
        let last = self.live[index].last_frame;

        self.mailbox.wait_until_done(last, FIRST_FRAME_TIMEOUT);

        if let Some(window) = self.platform().window(id) {
            window.show();
        }
    }

    /// Takes the window of a popup away, as its views asked.
    fn close_popup(&mut self, parent: WindowId, popup: u64) {
        let Some(index) = self.live.iter().position(|w| {
            !w.closed
                && w.popup
                    .as_ref()
                    .is_some_and(|live| live.parent == parent && live.popup == popup)
        }) else {
            return;
        };

        self.destroy_popup(index);
    }

    /// Destroys a popup at once: it is removed from the render thread, which it is waited for.
    fn destroy_popup(&mut self, index: usize) {
        let id = self.live[index].id;

        // What floats near it goes first.
        self.destroy_popups_of(id);

        let Some(index) = self.live.iter().position(|w| w.id == id) else {
            return;
        };

        if !self.remove_from_render_thread(id) {
            // The render thread may still draw in it: it is hidden, and left to the end of the run.
            self.live[index].closed = true;

            if let Some(window) = self.platform().window(id) {
                window.hide();
            }

            return;
        }

        let gone = self.live.remove(index);

        drop(gone);

        self.platform().destroy_window(id);
    }

    /// The popups that float near a window go when it does: what asked for them is told they are
    /// closed, as the user's closing would.
    fn destroy_popups_of(&mut self, window: WindowId) {
        loop {
            let Some(index) = self.live.iter().position(|w| {
                !w.closed && w.popup.as_ref().is_some_and(|popup| popup.parent == window)
            }) else {
                return;
            };

            let on_close = self.live[index].popup.as_ref().map(|p| p.on_close.clone());

            self.destroy_popup(index);

            if let Some(on_close) = on_close {
                run_app_code(AppCode::EventHandler, || on_close());
            }
        }
    }

    /// The menus at `from_level` and deeper close, deepest first, as the user closing them does.
    fn close_menus_from(&mut self, from_level: i32) {
        let mut menus: Vec<(i32, WindowId, OnClose)> = self
            .live
            .iter()
            .filter(|w| !w.closed)
            .filter_map(|w| w.popup.as_ref().map(|popup| (w.id, popup)))
            .filter(|(_, popup)| popup.menu && popup.level >= from_level)
            .map(|(id, popup)| (popup.level, id, popup.on_close.clone()))
            .collect();

        menus.sort_by_key(|(level, _, _)| std::cmp::Reverse(*level));

        for (_, id, on_close) in menus {
            run_app_code(AppCode::EventHandler, || on_close());

            if let Some(index) = self.live.iter().position(|w| w.id == id && !w.closed) {
                self.destroy_popup(index);
            }
        }
    }

    /// The menu that has the keys: the deepest one.
    fn top_menu(&self) -> Option<usize> {
        self.live
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.closed)
            .filter_map(|(index, w)| {
                w.popup
                    .as_ref()
                    .filter(|p| p.menu || p.dismiss.outside_click)
                    .map(|p| (index, p.level))
            })
            .max_by_key(|(_, level)| *level)
            .map(|(index, _)| index)
    }

    /// What the user types and does while a menu is open belongs to the menus: keys and text go
    /// to the deepest one, Escape closes it, and Left closes a submenu, and what the pointer does
    /// in a window that is not a popup is not for what is under it. Returns whether it was taken.
    fn menus_take(&mut self, window: WindowId, event: &InputEvent) -> bool {
        let Some(top) = self.top_menu() else {
            return false;
        };
        let in_popup = self
            .live
            .iter()
            .any(|w| w.id == window && w.popup.is_some());

        match event {
            InputEvent::Key {
                pressed: true,
                key: elg_platform::Key::Escape,
                ..
            } => {
                let Some(popup) = self.live[top].popup.as_ref() else {
                    return false;
                };

                if popup.menu {
                    let level = popup.level;

                    self.close_menus_from(level);
                } else if popup.dismiss.escape {
                    let on_close = popup.on_close.clone();

                    run_app_code(AppCode::EventHandler, || on_close());
                }

                true
            }
            InputEvent::Key {
                pressed: true,
                key: elg_platform::Key::Left,
                ..
            } if self.live[top]
                .popup
                .as_ref()
                .is_some_and(|popup| popup.menu && popup.level > 0) =>
            {
                let level = self.live[top].popup.as_ref().map_or(0, |popup| popup.level);

                self.close_menus_from(level);

                true
            }
            InputEvent::Key { .. }
            | InputEvent::TextCommit(_)
            | InputEvent::TextComposition { .. } => {
                self.deliver_to(top, event);

                true
            }
            InputEvent::PointerMoved { .. }
            | InputEvent::PointerLeft
            | InputEvent::Scroll { .. }
            | InputEvent::Magnify { .. }
            | InputEvent::Rotate { .. } => !in_popup,
            InputEvent::PointerButton { .. } | InputEvent::Drop(_) => false,
        }
    }

    /// Gives an event to the content of a window, as it is given what the user does.
    fn deliver_to(&mut self, index: usize, event: &InputEvent) {
        set_frame_time(seconds_now());

        let mut needs_frame = false;

        {
            let _defer = DeferEffects::new();
            let live = &mut self.live[index];
            let handle = live.handle.clone();

            run_app_code(AppCode::EventHandler, || {
                needs_frame = live.content.input(&handle, event);
            });
        }

        flush_effects();

        if needs_frame {
            self.live[index].dirty = true;
        }
    }

    /// What floats near a window is put again by where the window is, as it moved or changed size.
    fn replace_popups_of(&mut self, window: WindowId) {
        // Menus do not follow: they close, as they are the user's passing business.
        let moved_is_popup = self
            .live
            .iter()
            .any(|w| w.id == window && w.popup.is_some());
        let menus = self.live.iter().any(|w| {
            !w.closed
                && w.popup
                    .as_ref()
                    .is_some_and(|popup| popup.menu && popup.parent == window)
        });

        // A popup that fits itself again moves and changes size without the menus closing.
        if menus && !moved_is_popup {
            self.close_menus_from(0);
        }

        for live in &mut self.live {
            if let Some(popup) = &mut live.popup
                && popup.parent == window
            {
                popup.stale = true;
                live.dirty = true;
            }
        }
    }

    /// A press anywhere but in a popup closes the popups that a press outside closes, and Escape
    /// closes the newest one that Escape closes: a popup is never given the keyboard, so what is
    /// typed goes to the window near it.
    fn dismiss_popups(&mut self, window: WindowId, event: &InputEvent) -> bool {
        let pressed = matches!(event, InputEvent::PointerButton { pressed: true, .. });
        let escape = matches!(
            event,
            InputEvent::Key {
                pressed: true,
                key: elg_platform::Key::Escape,
                ..
            }
        );

        if !pressed && !escape {
            return false;
        }

        let mut closing: Vec<Rc<dyn Fn()>> = Vec::new();

        for live in self.live.iter().rev() {
            let Some(popup) = live.popup.as_ref().filter(|_| !live.closed) else {
                continue;
            };

            let wanted = if pressed {
                let in_popup = self
                    .live
                    .iter()
                    .any(|w| w.id == window && w.popup.is_some());

                // In the room around the panel of a popup, which is its window and not the panel,
                // a press is outside, as it looks to the user.
                let in_margin = live.id == window
                    && match event {
                        InputEvent::PointerButton { position, .. } => {
                            let (_, _, width, height) = popup.frame;

                            position.0 < POPUP_MARGIN
                                || position.1 < POPUP_MARGIN
                                || position.0 > width - POPUP_MARGIN
                                || position.1 > height - POPUP_MARGIN
                        }
                        _ => false,
                    };

                // A press in some other popup is not for what is closed by a press outside, as
                // with the menus that open from a popup, and a press in the window is.
                let outside = !in_popup;

                (outside || in_margin) && popup.dismiss.outside_click
            } else {
                popup.parent == window && popup.dismiss.escape
            };

            if wanted {
                closing.push(popup.on_close.clone());

                // Escape closes one.
                if escape {
                    break;
                }
            }
        }

        let closed = !closing.is_empty();

        for on_close in closing {
            run_app_code(AppCode::EventHandler, || on_close());
        }

        closed
    }

    /// Measures the content of a popup, puts its window by what it is near within the display, and
    /// tells the platform where, if that changed.
    fn fit_popup(&mut self, index: usize) {
        let Some(popup) = self.live[index].popup.as_ref() else {
            return;
        };
        let (parent, anchor, placement, stale, frame) = (
            popup.parent,
            popup.anchor,
            popup.placement,
            popup.stale,
            popup.frame,
        );
        let area = self
            .platform()
            .usable_area(parent)
            .map_or(Rect::new(-1.0e6, -1.0e6, 2.0e6, 2.0e6), |(x, y, w, h)| {
                Rect::new(x, y, w, h)
            });
        let fonts = self.app.fonts.borrow().clone();
        let handle = self.live[index].handle.clone();
        let mut size = None;

        {
            let _defer = DeferEffects::new();
            let live = &mut self.live[index];

            run_app_code(AppCode::Body, || {
                size = live.content.natural_size(fonts.clone(), &handle, None);

                // Too big for the display: measured again with the room that it has.
                let room = Size::new(
                    area.width + 2.0 * POPUP_MARGIN,
                    area.height + 2.0 * POPUP_MARGIN,
                );

                if size.is_some_and(|size| size.width > room.width || size.height > room.height) {
                    size = live
                        .content
                        .natural_size(fonts.clone(), &handle, Some(room));
                }
            });
        }

        let Some(size) = size else {
            return;
        };

        let panel = Size::new(
            (size.width - 2.0 * POPUP_MARGIN).max(0.0),
            (size.height - 2.0 * POPUP_MARGIN).max(0.0),
        );
        let origin = place_floating(panel, anchor, &placement, area);
        let wanted = (
            origin.x - POPUP_MARGIN,
            origin.y - POPUP_MARGIN,
            size.width,
            size.height,
        );

        if !stale && wanted == frame {
            return;
        }

        let id = self.live[index].id;

        if let Some(popup) = &mut self.live[index].popup {
            popup.frame = wanted;
            popup.stale = false;
        }

        self.platform().set_popup_frame(id, wanted);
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
                    || !w.state.popups.is_empty()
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
                .chain(self.inspector.next_deadline())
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

        // What views asked of the host of popups, once effects have run and before the frames.
        self.process_popups();

        // What F12 asked, here and not where the key came: a window is made between events.
        #[cfg(feature = "inspector")]
        self.process_inspector();
        self.inspector.tick(seconds_now());

        // Where the controls of the window system over the content are, which the system may have
        // moved, for the views that leave room for them.
        self.refresh_system_controls();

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
        self.follow_pointer_style();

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
            .filter(|w| !w.closed && w.popup.is_none())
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
    /// The mouse pointer takes the shape of what is under it, after the frames, so that content that
    /// moved, came or went under a still pointer changes it too. The window that was made last is
    /// over the others, as a popup is over its window, and decides.
    fn follow_pointer_style(&mut self) {
        let wanted = (0..self.live.len())
            .rev()
            .filter(|index| !self.live[*index].closed)
            .find_map(|index| {
                self.cursor_of(index)
                    .map(|cursor| (self.live[index].id, cursor))
            });

        let Some((window, cursor)) = wanted else {
            return;
        };

        if self.cursor == Some((window, cursor)) {
            return;
        }

        self.cursor = Some((window, cursor));

        if let Some(window) = self.platform().window(window) {
            window.set_cursor(cursor);
        }
    }

    fn give_chrome_requests(&mut self) {
        let requests: Vec<(WindowId, Vec<ChromeRequest>)> = self
            .live
            .iter()
            .filter(|w| !w.closed && w.popup.is_none())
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

        self.give_attention_request();
    }

    /// Gives the platform what the app asked of `request_attention`, through the first of its windows
    /// that is not a popup and has not closed.
    fn give_attention_request(&mut self) {
        let Some(critical) = crate::attention::take() else {
            return;
        };
        let first = self
            .live
            .iter()
            .find(|w| !w.closed && w.popup.is_none())
            .map(|w| w.id);

        if let Some(window) = first.and_then(|id| self.platform().window(id)) {
            window.request_attention(critical);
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
            // A popup is never given the keyboard: what is typed in it is typed in the window it is
            // near, and where the text goes is told in that window's points.
            let (target, (shift_x, shift_y)) = self.text_input_target(id);
            let Some(window) = self.platform().window(target) else {
                continue;
            };

            for request in requests {
                match request {
                    TextInputRequest::Start { secure } => window.start_text_input(secure),
                    TextInputRequest::Stop => window.stop_text_input(),
                    TextInputRequest::Area { area, cursor } => {
                        window.set_text_input_area(
                            (area.0 + shift_x, area.1 + shift_y, area.2, area.3),
                            cursor,
                        );
                    }
                }
            }
        }
    }

    /// The window that has the keyboard for `window`: it if it is not a popup, and else the window
    /// that the popup is near, and how far the popup's content is from that window's content.
    fn text_input_target(&self, window: WindowId) -> (WindowId, (f32, f32)) {
        let mut at = window;
        let mut shift = (0.0, 0.0);

        while let Some(popup) = self
            .live
            .iter()
            .find(|w| w.id == at)
            .and_then(|w| w.popup.as_ref())
        {
            shift = (shift.0 + popup.frame.0, shift.1 + popup.frame.1);
            at = popup.parent;
        }

        (at, shift)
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
            window.state.facts.gone();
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
