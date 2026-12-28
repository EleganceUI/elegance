//! Desktop services: the system's file dialogs, notifications, the badge and progress bar on the
//! icon of the app, and an icon in the tray, each with a menu.
//!
//! What an app calls is here, and so is every piece of logic that is the same on each system. What
//! talks to a system is a [`DesktopBackend`], which [`native`] gives. Callbacks run on the UI
//! thread, and everything is called on the UI thread of a running app.

mod backend;
mod callbacks;
mod dialogs;
mod files;
mod given;
mod launcher;
mod notify;
mod open;
mod session;
mod tray;

#[cfg(feature = "system")]
pub mod native;

pub use backend::{
    DesktopBackend, DialogKind, DialogRequest, Done, NoDesktop, NotificationOutcome,
    NotificationRequest, TrayConfig, TrayEvent, TrayEvents, TrayId,
};
pub use dialogs::{choose_files, choose_folders, choose_save_file, notify};
pub use elg_media::ImageSource;
pub use files::{
    ChooseFolderOptions, DialogFilter, FileFilter, OpenFilesOptions, SaveFileOptions,
    normalise_filters, save_file_name,
};
pub use given::{
    FolderEntry, KEPT_BYTES, keep_given_file, keep_given_folder, read_file, read_folder,
};
pub use launcher::{ProgressState, clamp_progress, set_badge, set_progress};
pub use notify::Notification;
pub use open::{open_path, open_url, reveal_in_file_manager};
pub use session::{begin_session, end_session};
pub use tray::{
    Handler, TrayEntry, TrayEntryKind, TrayIcon, TrayIconOptions, TrayMenuItem, default_picture,
    menu_entries,
};
