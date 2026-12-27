//! An in-memory stand-in for desktop services (file dialogs, notifications, badges, progress,
//! launchers, and tray icons) so tests never open real operating system dialogs.

use elg_core::Error;
use elg_platform::desktop::{
    DesktopBackend, DialogRequest, Done, NotificationOutcome, NotificationRequest, ProgressState,
    TrayConfig, TrayEvent, TrayEvents, TrayId, begin_session, end_session,
};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Serialises standalone desktop sessions because the UI thread id and UI task queue are
/// process-global.
static DESKTOP_SESSIONS: Mutex<()> = Mutex::new(());

/// Custom dialog responder installed on a [`FakeDesktop`].
type DialogHandler = Box<dyn Fn(&DialogRequest) -> Vec<PathBuf> + Send + Sync>;

#[derive(Default)]
struct State {
    dialog_requests: Vec<DialogRequest>,
    dialog_responses: VecDeque<Vec<PathBuf>>,
    default_dialog_response: Vec<PathBuf>,
    dialog_handler: Option<DialogHandler>,
    notifications: Vec<NotificationRequest>,
    notification_outcome: NotificationOutcome,
    badges: Vec<Option<String>>,
    progress: Vec<(Option<f64>, ProgressState)>,
    opened_urls: Vec<String>,
    opened_paths: Vec<PathBuf>,
    revealed_paths: Vec<PathBuf>,
    launcher_error: Option<String>,
    trays: HashMap<TrayId, (TrayConfig, TrayEvents)>,
    tray_configs: Vec<(TrayId, TrayConfig)>,
    removed_trays: Vec<TrayId>,
    end_session_count: u32,
}

/// An in-memory [`DesktopBackend`] that records requests and replies with canned answers.
///
/// Pass an `Arc<FakeDesktop>` to `App::desktop_backend` when running an app, or install it in a
/// view-only test via [`TestWindowOptions::desktop`](crate::TestWindowOptions::desktop) or
/// [`FakeDesktop::install`].
#[derive(Default)]
pub struct FakeDesktop {
    state: Mutex<State>,
}

impl FakeDesktop {
    /// Creates a fake desktop whose dialogs cancel (return no paths) until configured.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Installs this backend as the active desktop session on the current thread until the
    /// returned [`DesktopSession`] guard is dropped.
    ///
    /// Use this for view-only tests that call `choose_files`, `choose_save_file`,
    /// `choose_folders`, `notify`, `open_url`, `set_badge`, or `set_progress` without starting a
    /// full `App`.
    pub fn install(self: &Arc<Self>) -> DesktopSession {
        DesktopSession::new(self.clone())
    }

    /// Enqueues the paths that the next file, save, or folder dialog will return.
    ///
    /// Multiple calls are served in FIFO order; once the queue is empty, dialogs fall back to
    /// [`set_default_dialog_response`](Self::set_default_dialog_response).
    pub fn queue_dialog_response(&self, paths: impl IntoIterator<Item = impl Into<PathBuf>>) {
        let paths = paths.into_iter().map(Into::into).collect();

        self.lock().dialog_responses.push_back(paths);
    }

    /// Sets the fallback paths returned by dialogs when no queued response or custom handler is
    /// present. Defaults to an empty list (cancelled).
    pub fn set_default_dialog_response(&self, paths: impl IntoIterator<Item = impl Into<PathBuf>>) {
        self.lock().default_dialog_response = paths.into_iter().map(Into::into).collect();
    }

    /// Installs a custom responder called for every dialog request after any queued responses are
    /// exhausted.
    pub fn set_dialog_handler(
        &self,
        handler: impl Fn(&DialogRequest) -> Vec<PathBuf> + Send + Sync + 'static,
    ) {
        self.lock().dialog_handler = Some(Box::new(handler));
    }

    /// Sets the outcome delivered to clickable notifications.
    pub fn set_notification_outcome(&self, outcome: NotificationOutcome) {
        self.lock().notification_outcome = outcome;
    }

    /// Makes `open_url`, `open_path`, and `reveal_in_file_manager` return a platform error with
    /// `message`, or succeed again when `None`.
    pub fn set_launcher_error(&self, message: Option<String>) {
        self.lock().launcher_error = message;
    }

    /// Dialog requests received, in order.
    pub fn dialog_requests(&self) -> Vec<DialogRequest> {
        self.lock().dialog_requests.clone()
    }

    /// Notifications received, in order.
    pub fn notifications(&self) -> Vec<NotificationRequest> {
        self.lock().notifications.clone()
    }

    /// App badge texts set, in order.
    pub fn badges(&self) -> Vec<Option<String>> {
        self.lock().badges.clone()
    }

    /// App progress updates set, in order.
    pub fn progress(&self) -> Vec<(Option<f64>, ProgressState)> {
        self.lock().progress.clone()
    }

    /// URLs passed to `open_url`, in order.
    pub fn opened_urls(&self) -> Vec<String> {
        self.lock().opened_urls.clone()
    }

    /// Paths passed to `open_path`, in order.
    pub fn opened_paths(&self) -> Vec<PathBuf> {
        self.lock().opened_paths.clone()
    }

    /// Paths passed to `reveal_in_file_manager`, in order.
    pub fn revealed_paths(&self) -> Vec<PathBuf> {
        self.lock().revealed_paths.clone()
    }

    /// Tray icons created, in order.
    pub fn tray_configs(&self) -> Vec<(TrayId, TrayConfig)> {
        self.lock().tray_configs.clone()
    }

    /// Tray icon ids removed, in order.
    pub fn removed_trays(&self) -> Vec<TrayId> {
        self.lock().removed_trays.clone()
    }

    /// How many times [`DesktopBackend::end_session`] was called.
    pub fn end_session_count(&self) -> u32 {
        self.lock().end_session_count
    }

    /// Delivers a simulated tray menu event to a live tray icon. Returns `false` if `id` is not
    /// currently registered.
    pub fn trigger_tray_event(&self, id: TrayId, event: TrayEvent) -> bool {
        let callback = self.lock().trays.get(&id).map(|(_, events)| events.clone());

        match callback {
            Some(events) => {
                events(event);
                true
            }
            None => false,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl DesktopBackend for FakeDesktop {
    fn choose(&self, request: DialogRequest, done: Done<Vec<PathBuf>>) {
        let answer = {
            let mut state = self.lock();

            state.dialog_requests.push(request.clone());

            if let Some(queued) = state.dialog_responses.pop_front() {
                queued
            } else if let Some(handler) = &state.dialog_handler {
                handler(&request)
            } else {
                state.default_dialog_response.clone()
            }
        };

        done(answer);
    }

    fn notify(&self, request: NotificationRequest, done: Option<Done<NotificationOutcome>>) {
        let outcome = {
            let mut state = self.lock();

            state.notifications.push(request);
            state.notification_outcome
        };

        if let Some(done) = done {
            done(outcome);
        }
    }

    fn set_badge(&self, text: Option<String>) {
        self.lock().badges.push(text);
    }

    fn set_progress(&self, fraction: Option<f64>, state: ProgressState) {
        self.lock().progress.push((fraction, state));
    }

    fn create_tray(&self, id: TrayId, config: TrayConfig, events: TrayEvents) {
        let mut state = self.lock();

        state.tray_configs.push((id, config.clone()));
        state.trays.insert(id, (config, events));
    }

    fn set_tray_tooltip(&self, id: TrayId, tooltip: String) {
        if let Some((config, _)) = self.lock().trays.get_mut(&id) {
            config.tooltip = tooltip;
        }
    }

    fn set_tray_menu(&self, id: TrayId, menu: Vec<elg_platform::desktop::TrayEntry>) {
        if let Some((config, _)) = self.lock().trays.get_mut(&id) {
            config.menu = menu;
        }
    }

    fn remove_tray(&self, id: TrayId) {
        let mut state = self.lock();

        state.trays.remove(&id);
        state.removed_trays.push(id);
    }

    fn open_url(&self, url: &str) -> Result<(), Error> {
        let mut state = self.lock();

        if let Some(message) = &state.launcher_error {
            return Err(Error::platform(message.clone()));
        }

        state.opened_urls.push(url.to_owned());

        Ok(())
    }

    fn open_path(&self, path: &Path) -> Result<(), Error> {
        let mut state = self.lock();

        if let Some(message) = &state.launcher_error {
            return Err(Error::platform(message.clone()));
        }

        state.opened_paths.push(path.to_path_buf());

        Ok(())
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), Error> {
        let mut state = self.lock();

        if let Some(message) = &state.launcher_error {
            return Err(Error::platform(message.clone()));
        }

        state.revealed_paths.push(path.to_path_buf());

        Ok(())
    }

    fn end_session(&self) {
        self.lock().end_session_count += 1;
    }
}

/// Keeps a [`FakeDesktop`] active on the current thread so views can invoke desktop services
/// without running a full `App`.
///
/// Acquires a process-wide mutex for the duration of the session so parallel tests do not contend
/// over the global UI thread marker and UI task queue.
pub struct DesktopSession {
    desktop: Arc<FakeDesktop>,
    _guard: MutexGuard<'static, ()>,
}

impl DesktopSession {
    /// Begins a desktop session backed by `desktop` on the current thread.
    pub fn new(desktop: Arc<FakeDesktop>) -> Self {
        let guard = DESKTOP_SESSIONS.lock().unwrap_or_else(|e| e.into_inner());

        elg_core::set_ui_thread(Some(std::thread::current().id()));
        elg_core::ui_tasks::begin_ui_tasks();
        begin_session(desktop.clone());

        Self {
            desktop,
            _guard: guard,
        }
    }

    /// The installed fake desktop backend.
    pub fn desktop(&self) -> &Arc<FakeDesktop> {
        &self.desktop
    }

    /// Delivers any queued dialog, notification, or tray callbacks posted to the UI task queue,
    /// then flushes reactive effects.
    pub fn drain(&self) {
        elg_core::ui_tasks::run_ui_tasks();
        elg_reactive::flush_effects();
    }
}

impl Drop for DesktopSession {
    fn drop(&mut self) {
        end_session();
        elg_core::ui_tasks::end_ui_tasks();
        elg_core::set_ui_thread(None);
    }
}
