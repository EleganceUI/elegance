//! Reads the files that the browser gives a page, by a drop or by its file picker, which have a name and bytes and no
//! path: each is kept with the files that were given (`desktop::keep_given_file`), under the path that
//! `desktop::read_file` reads.

use crate::desktop::{KEPT_BYTES, keep_given_file};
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

    let Ok(buffer) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await else {
        log_warning(&format!(
            "{source}: \"{name}\" could not be read, and is left out"
        ));

        return None;
    };

    keep_given_file(&name, js_sys::Uint8Array::new(&buffer).to_vec())
}
