//! The functions that open the dialogs for files, and show notifications.

use crate::desktop::backend::{
    DialogKind, DialogRequest, NotificationOutcome, NotificationRequest,
};
use crate::desktop::callbacks::once;
use crate::desktop::files::{
    ChooseFolderOptions, OpenFilesOptions, SaveFileOptions, normalise_filters, save_file_name,
};
use crate::desktop::notify::Notification;
use crate::desktop::session::backend;
use std::path::PathBuf;

/// The open dialog of the system. It returns at once, and `done` is called on the UI thread with
/// the files that were chosen, none when it was cancelled or failed. Read them with
/// [`read_file`](crate::desktop::read_file), which reads them on every platform.
///
/// On the web it is the browser's file picker, which opens only for a person who has just clicked, tapped or pressed a
/// key: call this from the handler of a button, and not from a timer or once something was fetched. Where the browser
/// refuses, it says so in the log and nothing is chosen. The page is given the bytes of the files, under paths of its
/// own that only `read_file` reads, and the browser chooses the folder it opens in.
///
/// Panics with a usage error off the UI thread, and when no app runs.
#[track_caller]
pub fn choose_files(options: OpenFilesOptions, done: impl FnOnce(Vec<PathBuf>) + 'static) {
    let backend = backend();

    backend.choose(
        DialogRequest {
            kind: DialogKind::OpenFiles {
                multiple: options.multiple,
            },
            filters: normalise_filters(&options.filters),
            directory: options.directory,
        },
        once(done),
    );
}

/// The save dialog. The file is not made, and the dialog asks about replacing one. `done` gets the
/// path, or none if it was cancelled. The web has none, as a page has no paths to write to: it says so in the log and
/// answers with none.
#[track_caller]
pub fn choose_save_file(options: SaveFileOptions, done: impl FnOnce(Option<PathBuf>) + 'static) {
    let backend = backend();

    backend.choose(
        DialogRequest {
            kind: DialogKind::SaveFile {
                name: save_file_name(&options.name),
            },
            filters: normalise_filters(&options.filters),
            directory: options.directory,
        },
        once(move |paths: Vec<PathBuf>| done(paths.into_iter().next())),
    );
}

/// The dialog for folders. `done` gets those that were chosen, none when it was cancelled. The web has none: it says so
/// in the log and answers with none.
#[track_caller]
pub fn choose_folders(options: ChooseFolderOptions, done: impl FnOnce(Vec<PathBuf>) + 'static) {
    let backend = backend();

    backend.choose(
        DialogRequest {
            kind: DialogKind::Folders {
                multiple: options.multiple,
            },
            filters: Vec::new(),
            directory: options.directory,
        },
        once(done),
    );
}

/// Shows a notification of the system. Clicking it runs its `on_click` on the UI thread, while the
/// app runs.
#[track_caller]
pub fn notify(notification: Notification) {
    let backend = backend();
    let Notification {
        title,
        body,
        on_click,
    } = notification;
    let clickable = on_click.is_some();
    let followed = on_click.map(|on_click| {
        once(move |outcome: NotificationOutcome| {
            if outcome == NotificationOutcome::Clicked {
                on_click();
            }
        })
    });

    backend.notify(
        NotificationRequest {
            title,
            body,
            clickable,
        },
        followed,
    );
}
