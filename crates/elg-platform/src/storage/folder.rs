//! The folder that a system keeps the data of its apps in.

use elg_core::Os;
use elg_core::cache_folder::Lookup;
use std::path::PathBuf;

/// The folder where the apps of a person keep their data, each in a folder of its own, or `None` when the variables
/// that name it are missing. `XDG_DATA_HOME` counts only when it is an absolute path.
pub fn user_data_root(os: Os, lookup: Lookup) -> Option<PathBuf> {
    let present = |name: &str| lookup(name).filter(|value| !value.is_empty());
    let home = |folder: &str| present("HOME").map(|home| PathBuf::from(home).join(folder));

    match os {
        Os::Linux => present("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.has_root())
            .or_else(|| home(".local/share")),
        Os::MacOs => home("Library/Application Support"),
        Os::Windows => present("APPDATA").map(PathBuf::from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(os: Os, variables: &[(&str, &str)]) -> Option<PathBuf> {
        user_data_root(os, &|name| {
            variables
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn linux_uses_an_absolute_xdg_folder_and_otherwise_home() {
        let home = ("HOME", "/home/a");
        let shared = Some(PathBuf::from("/home/a/.local/share"));

        assert_eq!(
            root(Os::Linux, &[("XDG_DATA_HOME", "/data"), home]),
            Some(PathBuf::from("/data"))
        );
        assert_eq!(root(Os::Linux, &[("XDG_DATA_HOME", "data"), home]), shared);
        assert_eq!(root(Os::Linux, &[("XDG_DATA_HOME", ""), home]), shared);
        assert_eq!(root(Os::Linux, &[]), None);
    }

    #[test]
    fn windows_and_macos_use_their_own_folders() {
        let variables = [("HOME", "/Users/a"), ("APPDATA", "C:/Users/a/Roaming")];

        assert_eq!(
            root(Os::Windows, &variables),
            Some(PathBuf::from("C:/Users/a/Roaming"))
        );
        assert_eq!(
            root(Os::MacOs, &variables),
            Some(PathBuf::from("/Users/a/Library/Application Support"))
        );
        assert_eq!(root(Os::Windows, &[("HOME", "/Users/a")]), None);
    }
}
