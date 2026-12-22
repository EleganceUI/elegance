//! Dialogs for files through `rfd`, which shows the system's own: the portal of the desktop on Linux
//! (`org.freedesktop.portal.FileChooser`), the open and save panels of AppKit on macOS (which it runs on the main
//! thread), the common item dialog on Windows. One dialog at a time is asked for on a thread of its own, as it waits
//! for the person.

use crate::desktop::{DialogFilter, DialogKind, DialogRequest, Done};
use elg_core::log_warning;
use std::path::PathBuf;

/// Opens the dialog and calls `done` with what was chosen, none when it was cancelled or could not
/// be opened. A dialog waits for an answer, and cannot be called back: one that is still open when
/// the app ends is answered late, to nothing.
pub fn choose(request: DialogRequest, done: Done<Vec<PathBuf>>) {
    let started = std::thread::Builder::new()
        .name("Elegance dialog".to_owned())
        .spawn(move || done(ask(&request)));

    // The closure is dropped with the error, which answers that nothing was chosen.
    if started.is_err() {
        log_warning("desktop: can't start the thread of a dialog");
    }
}

fn ask(request: &DialogRequest) -> Vec<PathBuf> {
    let mut dialog = rfd::FileDialog::new();

    for (name, extensions) in dialog_filters(&request.filters) {
        dialog = dialog.add_filter(name, &extensions);
    }

    if let Some(directory) = &request.directory {
        dialog = dialog.set_directory(directory);
    }

    let chosen = match &request.kind {
        DialogKind::OpenFiles { multiple: true } => dialog.pick_files(),
        DialogKind::OpenFiles { multiple: false } => dialog.pick_file().map(|file| vec![file]),
        DialogKind::SaveFile { name } => dialog
            .set_file_name(name.as_str())
            .save_file()
            .map(|file| vec![file]),
        DialogKind::Folders { multiple: true } => dialog.pick_folders(),
        DialogKind::Folders { multiple: false } => dialog.pick_folder().map(|folder| vec![folder]),
    };

    chosen.unwrap_or_default()
}

/// The filters as the current platform's file dialog takes them: Linux's XDG portal globs are
/// case-sensitive so both cases are listed; Windows and macOS match case-insensitively and would
/// show duplicate extension entries if expanded.
fn dialog_filters(filters: &[DialogFilter]) -> Vec<(String, Vec<String>)> {
    #[cfg(target_os = "linux")]
    {
        portal_filters(filters)
    }

    #[cfg(not(target_os = "linux"))]
    {
        filters
            .iter()
            .filter(|filter| !filter.extensions.is_empty())
            .map(|filter| {
                let mut extensions: Vec<String> = Vec::new();
                for extension in &filter.extensions {
                    if !extensions
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(extension))
                    {
                        extensions.push(extension.clone());
                    }
                }
                (filter.name.clone(), extensions)
            })
            .collect()
    }
}

/// The filters as the Linux portal takes them. The portal's patterns are globs that tell small and
/// capital letters apart, and a file is `PHOTO.PNG` as often as `photo.png`, so each extension is
/// given in both. A filter of all files is no filter.
#[cfg(any(target_os = "linux", test))]
pub fn portal_filters(filters: &[DialogFilter]) -> Vec<(String, Vec<String>)> {
    filters
        .iter()
        .filter(|filter| !filter.extensions.is_empty())
        .map(|filter| {
            let mut extensions: Vec<String> = Vec::new();

            for extension in &filter.extensions {
                for variant in [extension.to_lowercase(), extension.to_uppercase()] {
                    if !extensions.contains(&variant) {
                        extensions.push(variant);
                    }
                }
            }

            (filter.name.clone(), extensions)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(name: &str, extensions: &[&str]) -> DialogFilter {
        DialogFilter {
            name: name.to_owned(),
            extensions: extensions.iter().map(|e| (*e).to_owned()).collect(),
        }
    }

    #[test]
    fn each_extension_is_given_in_small_and_capital_letters_once() {
        let filters = portal_filters(&[filter("Images", &["png", "JPG", "tar.gz", "123"])]);

        assert_eq!(filters[0].0, "Images");
        assert_eq!(
            filters[0].1,
            ["png", "PNG", "jpg", "JPG", "tar.gz", "TAR.GZ", "123"]
        );
    }

    #[test]
    fn a_filter_of_all_files_is_left_out_and_so_is_the_list_when_it_is_empty() {
        assert!(portal_filters(&[filter("Files", &[])]).is_empty());
        assert!(portal_filters(&[]).is_empty());
        assert_eq!(
            portal_filters(&[filter("A", &[]), filter("B", &["x"])]).len(),
            1
        );
    }
}
