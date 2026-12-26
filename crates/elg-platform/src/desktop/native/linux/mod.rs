//! Linux: the services of the desktop over D-Bus.

mod app_id;
mod launcher;
mod notifications;
mod open;
mod tray;
mod worker;

use super::rfd_dialogs as dialogs;
use crate::desktop::{
    DesktopBackend, DialogRequest, Done, NotificationOutcome, NotificationRequest, ProgressState,
    TrayConfig, TrayEntry, TrayEvents, TrayId,
};
use app_id::app_id;
use elg_core::Error;
use launcher::Launcher;
use notifications::Notifier;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tray::Trays;
use worker::Worker;

/// What this system gives for the desktop.
pub struct LinuxDesktop {
    worker: Worker,
    launcher: Mutex<Launcher>,
    notifier: Arc<Notifier>,
    trays: Trays,
}

impl LinuxDesktop {
    /// Makes no connection: the first thing that needs the bus opens it.
    pub fn new() -> Self {
        Self::with_app_id(app_id())
    }

    /// For the app whose launcher entry is `<id>.desktop`.
    pub fn with_app_id(id: String) -> Self {
        Self {
            worker: Worker::new(),
            notifier: Arc::new(Notifier::new(id.clone())),
            trays: Trays::new(id.clone()),
            launcher: Mutex::new(Launcher::new(id)),
        }
    }
}

impl Default for LinuxDesktop {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopBackend for LinuxDesktop {
    fn create_tray(&self, id: TrayId, config: TrayConfig, events: TrayEvents) {
        self.trays.create(id, config, events);
    }

    fn set_tray_tooltip(&self, id: TrayId, tooltip: String) {
        self.trays.set_tooltip(id, tooltip);
    }

    fn set_tray_menu(&self, id: TrayId, menu: Vec<TrayEntry>) {
        self.trays.set_menu(id, menu);
    }

    fn remove_tray(&self, id: TrayId) {
        self.trays.remove(id);
    }

    fn open_url(&self, url: &str) -> Result<(), Error> {
        open::open_url(url)
    }

    fn open_path(&self, path: &Path) -> Result<(), Error> {
        open::open_path(path)
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), Error> {
        open::reveal_in_file_manager(path)
    }

    fn end_session(&self) {
        self.trays.remove_all();
        self.notifier.end_session();
    }

    fn choose(&self, request: DialogRequest, done: Done<Vec<std::path::PathBuf>>) {
        dialogs::choose(request, done);
    }

    fn notify(&self, request: NotificationRequest, done: Option<Done<NotificationOutcome>>) {
        let notifier = self.notifier.clone();

        self.worker
            .run(move |bus| notifier.show(bus, request, done));
    }

    fn set_badge(&self, text: Option<String>) {
        let update = self
            .launcher
            .lock()
            .expect("the launcher entry")
            .set_badge(text.as_deref());

        self.worker.run(move |bus| launcher::send(bus, update));
    }

    fn set_progress(&self, fraction: Option<f64>, state: ProgressState) {
        let update = self
            .launcher
            .lock()
            .expect("the launcher entry")
            .set_progress(fraction, state);

        self.worker.run(move |bus| launcher::send(bus, update));
    }
}
