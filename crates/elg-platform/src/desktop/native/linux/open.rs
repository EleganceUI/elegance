//! Opening URLs, opening local paths, and revealing items via freedesktop FileManager1 / xdg-open.

use crate::desktop::open::encode_file_uri;
use elg_core::Error;
use std::path::Path;
use std::process::Command;
use zbus::blocking::Connection;

pub(super) fn open_url(url: &str) -> Result<(), Error> {
    Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|error| Error::platform(format!("could not open URL: {error}")))
}

pub(super) fn open_path(path: &Path) -> Result<(), Error> {
    if !path.exists() {
        return Err(Error::platform(format!(
            "path does not exist: {}",
            path.display()
        )));
    }

    Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|error| Error::platform(format!("could not open path: {error}")))
}

pub(super) fn reveal_in_file_manager(path: &Path) -> Result<(), Error> {
    if !path.exists() {
        return Err(Error::platform(format!(
            "path does not exist: {}",
            path.display()
        )));
    }

    let resolved = std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf());

    if let Some(path_str) = resolved.to_str() {
        let uri = encode_file_uri(path_str);

        if show_items_dbus(&uri).is_ok() {
            return Ok(());
        }
    }

    // Fall back to opening the containing directory when FileManager1 is unavailable.
    let target = if resolved.is_dir() {
        resolved.as_path()
    } else {
        resolved.parent().unwrap_or(resolved.as_path())
    };

    Command::new("xdg-open")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|error| {
            Error::platform(format!(
                "could not reveal path in the file manager: {error}"
            ))
        })
}

fn show_items_dbus(uri: &str) -> Result<(), zbus::Error> {
    let connection = Connection::session()?;
    let uris: &[&str] = &[uri];

    connection.call_method(
        Some("org.freedesktop.FileManager1"),
        "/org/freedesktop/FileManager1",
        Some("org.freedesktop.FileManager1"),
        "ShowItems",
        &(uris, ""),
    )?;

    Ok(())
}
