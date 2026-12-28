//! Reads the files that the browser gives a page, by a drop or by its file picker, which have a name and bytes and no
//! path: each is kept with the files that were given (`desktop::keep_given_file`), under the path that
//! `desktop::read_file` reads. A folder is given as the files in it, each with where it is in the folder.

use crate::desktop::{KEPT_BYTES, keep_given_file, keep_given_folder};
use crate::web::pick::by_folder;
use elg_core::log_warning;
use std::path::PathBuf;

/// The files of a list of the browser's; none for no list.
pub(super) fn files_of(list: Option<web_sys::FileList>) -> Vec<web_sys::File> {
    list.map(|list| (0..list.length()).filter_map(|at| list.get(at)).collect())
        .unwrap_or_default()
}

/// Reads `files` and keeps them: the paths they are read by, in their order, without those that are too large or
/// cannot be read. `source` says in the log what gave them.
pub(super) async fn keep_files(source: &str, files: Vec<web_sys::File>) -> Vec<PathBuf> {
    let mut paths = Vec::with_capacity(files.len());

    for file in files {
        paths.extend(keep_file(source, &file).await);
    }

    paths
}

async fn keep_file(source: &str, file: &web_sys::File) -> Option<PathBuf> {
    let name = file.name();

    if file.size() > KEPT_BYTES as f64 {
        log_warning(&format!(
            "{source}: \"{name}\" is larger than the files a page keeps, and is left out"
        ));

        return None;
    }

    let Some(bytes) = read(file).await else {
        log_warning(&format!(
            "{source}: \"{name}\" could not be read, and is left out"
        ));

        return None;
    };

    keep_given_file(&name, bytes)
}

/// Reads the folders that `files` are in and keeps them: the paths they are read by. A file that cannot be read, or that
/// is more than what a page keeps with those before it, is listed in its folder without its bytes.
pub(super) async fn keep_folders(source: &str, files: Vec<web_sys::File>) -> Vec<PathBuf> {
    let mut room = KEPT_BYTES as f64;
    let mut unread = 0;
    let mut placed = Vec::with_capacity(files.len());

    for file in files {
        let bytes = if file.size() <= room {
            read(&file).await
        } else {
            None
        };
        // It can have grown since the browser said how large it is.
        let bytes = bytes.filter(|bytes| bytes.len() as f64 <= room);

        match &bytes {
            Some(bytes) => room -= bytes.len() as f64,
            None => unread += 1,
        }

        placed.push((place_of(&file), bytes));
    }

    if unread > 0 {
        log_warning(&format!(
            "{source}: {unread} files could not be read, or are more than a page keeps; read_file gives an error for them"
        ));
    }

    by_folder(placed)
        .into_iter()
        .filter_map(|(name, files)| keep_given_folder(&name, files))
        .collect()
}

/// Where `file` is, from the folder that was chosen on: `Photos/2024/a.png`.
fn place_of(file: &web_sys::File) -> String {
    js_sys::Reflect::get(file, &"webkitRelativePath".into())
        .ok()
        .and_then(|place| place.as_string())
        .filter(|place| !place.is_empty())
        .unwrap_or_else(|| file.name())
}

async fn read(file: &web_sys::File) -> Option<Vec<u8>> {
    let buffer = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .ok()?;

    Some(js_sys::Uint8Array::new(&buffer).to_vec())
}
