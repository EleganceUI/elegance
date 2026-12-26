//! macOS: the services of the desktop through AppKit. Dialogs are `rfd`'s, which shows the panels of AppKit; the
//! badge and the bar of progress are the Dock tile's; tray icons are items of the status bar; notifications are the
//! UserNotifications framework's.

mod dock;
mod notifications;
mod open;
mod tray;

use crate::desktop::{
    DesktopBackend, DialogRequest, Done, NotificationOutcome, NotificationRequest, ProgressState,
    TrayConfig, TrayEntry, TrayEvents, TrayId,
};
use elg_core::Error;
use std::path::{Path, PathBuf};

/// What this system gives for the desktop. AppKit's objects belong to the main thread, which is the UI thread of an
/// app and the one that calls this; they are kept by the modules, not here.
#[derive(Default)]
pub struct MacDesktop;

impl DesktopBackend for MacDesktop {
    fn choose(&self, request: DialogRequest, done: Done<Vec<PathBuf>>) {
        super::rfd_dialogs::choose(request, done);
    }

    fn notify(&self, request: NotificationRequest, done: Option<Done<NotificationOutcome>>) {
        notifications::show(request, done);
    }

    fn set_badge(&self, text: Option<String>) {
        dock::set_badge(text);
    }

    fn set_progress(&self, fraction: Option<f64>, state: ProgressState) {
        dock::set_progress(fraction, state);
    }

    fn create_tray(&self, id: TrayId, config: TrayConfig, events: TrayEvents) {
        tray::create(id, config, events);
    }

    fn set_tray_tooltip(&self, id: TrayId, tooltip: String) {
        tray::set_tooltip(id, tooltip);
    }

    fn set_tray_menu(&self, id: TrayId, menu: Vec<TrayEntry>) {
        tray::set_menu(id, menu);
    }

    fn remove_tray(&self, id: TrayId) {
        tray::remove(id);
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
        tray::remove_all();
        notifications::end_session();
    }
}
