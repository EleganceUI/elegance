//! Where an app keeps its caches on disk, and the environment switches that move or end them.

use std::path::{Path, PathBuf};

/// Looks up an environment variable; tests give their own.
pub type Lookup<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The operating systems whose cache folders differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}

impl Os {
    /// The system this program runs on. Anything that is neither macOS nor Windows is treated as
    /// Linux, which is how the XDG folders are looked up.
    pub fn current() -> Self {
        match std::env::consts::OS {
            "macos" => Self::MacOs,
            "windows" => Self::Windows,
            _ => Self::Linux,
        }
    }
}

/// What an environment variable says about a cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Switch {
    /// The variable is not set: the default applies.
    Unset,
    /// The variable is empty or `off`: no cache.
    Off,
    /// The cache lives in this folder.
    Folder(PathBuf),
}

/// Reads the switch `name`.
pub fn switch(name: &str, lookup: Lookup) -> Switch {
    match lookup(name) {
        None => Switch::Unset,
        Some(value) if value.is_empty() || value == "off" => Switch::Off,
        Some(value) => Switch::Folder(PathBuf::from(value)),
    }
}

/// The folder the system keeps a user's caches in, or `None` when the variables that name it are
/// missing. `XDG_CACHE_HOME` counts only when it is an absolute path: on Linux, one that starts at the
/// root, whichever system the program runs on.
pub fn user_cache_root(os: Os, lookup: Lookup) -> Option<PathBuf> {
    let present = |name: &str| lookup(name).filter(|value| !value.is_empty());

    match os {
        Os::Linux => {
            let xdg = present("XDG_CACHE_HOME").map(PathBuf::from);

            match xdg {
                Some(path) if path.has_root() => Some(path),
                _ => present("HOME").map(|home| PathBuf::from(home).join(".cache")),
            }
        }
        Os::MacOs => present("HOME").map(|home| PathBuf::from(home).join("Library/Caches")),
        Os::Windows => present("LOCALAPPDATA").map(PathBuf::from),
    }
}

/// The name of the folder that belongs to one program: its file name without the extension, then
/// eight hex digits made from its full path, so two programs with one name stay apart. A program
/// with no usable name is called `app`.
pub fn app_folder_name(executable: &Path) -> String {
    let stem = executable
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("app");

    let hash = fnv1a(executable.to_string_lossy().as_bytes());

    // The 64-bit hash is folded to 32 bits so the name stays short.
    let folded = (hash ^ (hash >> 32)) as u32;

    format!("{stem}-{folded:08x}")
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }

    hash
}

/// A size such as `64M`, `512K`, `2G` or a plain number of bytes. `None` for anything else and
/// for zero.
pub fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let last = text.chars().last()?;

    let (digits, unit) = match last.to_ascii_uppercase() {
        'K' => (&text[..text.len() - 1], 1u64 << 10),
        'M' => (&text[..text.len() - 1], 1 << 20),
        'G' => (&text[..text.len() - 1], 1 << 30),
        _ => (text, 1),
    };

    let count: u64 = digits.trim().parse().ok()?;

    count.checked_mul(unit).filter(|bytes| *bytes > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    #[test]
    fn a_switch_is_unset_off_or_a_folder() {
        let lookup = env(&[("A", ""), ("B", "off"), ("C", "/somewhere")]);

        assert_eq!(switch("Z", &lookup), Switch::Unset);
        assert_eq!(switch("A", &lookup), Switch::Off);
        assert_eq!(switch("B", &lookup), Switch::Off);
        assert_eq!(
            switch("C", &lookup),
            Switch::Folder(PathBuf::from("/somewhere"))
        );
    }

    #[test]
    fn linux_uses_an_absolute_xdg_folder_and_otherwise_home() {
        let both = env(&[("XDG_CACHE_HOME", "/xdg"), ("HOME", "/home/a")]);
        let relative = env(&[("XDG_CACHE_HOME", "xdg"), ("HOME", "/home/a")]);
        let neither = env(&[]);

        assert_eq!(
            user_cache_root(Os::Linux, &both),
            Some(PathBuf::from("/xdg"))
        );
        assert_eq!(
            user_cache_root(Os::Linux, &relative),
            Some(PathBuf::from("/home/a/.cache"))
        );
        assert_eq!(user_cache_root(Os::Linux, &neither), None);
    }

    #[test]
    fn macos_and_windows_use_their_own_folders() {
        let lookup = env(&[("HOME", "/Users/a"), ("LOCALAPPDATA", "C:/Users/a/Local")]);

        assert_eq!(
            user_cache_root(Os::MacOs, &lookup),
            Some(PathBuf::from("/Users/a/Library/Caches"))
        );
        assert_eq!(
            user_cache_root(Os::Windows, &lookup),
            Some(PathBuf::from("C:/Users/a/Local"))
        );
    }

    #[test]
    fn a_program_folder_has_its_name_and_a_hash_of_its_path() {
        let one = app_folder_name(Path::new("/opt/one/notes"));
        let other = app_folder_name(Path::new("/opt/two/notes"));

        assert!(one.starts_with("notes-"));
        assert_eq!(one.len(), "notes-".len() + 8);
        assert_ne!(one, other);
        assert_eq!(one, app_folder_name(Path::new("/opt/one/notes")));
        assert!(app_folder_name(Path::new("/")).starts_with("app-"));
        assert!(app_folder_name(Path::new("/x/notes.exe")).starts_with("notes-"));
    }

    #[test]
    fn sizes_take_units_and_reject_nonsense() {
        assert_eq!(parse_size("64M"), Some(64 << 20));
        assert_eq!(parse_size("512k"), Some(512 << 10));
        assert_eq!(parse_size("2G"), Some(2 << 30));
        assert_eq!(parse_size("1000"), Some(1000));
        assert_eq!(parse_size("0"), None);
        assert_eq!(parse_size("-5M"), None);
        assert_eq!(parse_size("many"), None);
        assert_eq!(parse_size(""), None);
        assert_eq!(parse_size("99999999999999999999G"), None);
    }
}
