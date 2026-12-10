//! Which operating system the program is built for, for what differs between them and is not
//! done by a platform crate: the words and shortcuts of a menu, and where files are kept.

/// An operating system, as far as the framework tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    /// Linux and the other systems that follow the XDG layout.
    Other,
}

impl Os {
    /// The system this was built for.
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Other
        }
    }
}
