//! Opening URLs, opening local paths, and revealing items in Finder on macOS.

use elg_core::Error;
use std::path::Path;
use std::process::Command;

pub(super) fn open_url(url: &str) -> Result<(), Error> {
    Command::new("/usr/bin/open")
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

    Command::new("/usr/bin/open")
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

    Command::new("/usr/bin/open")
        .arg("-R")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|error| Error::platform(format!("could not reveal path in Finder: {error}")))
}
