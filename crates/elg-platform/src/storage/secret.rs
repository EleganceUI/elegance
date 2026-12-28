//! A secret, and what keeps one from being saved or read.

use elg_core::{Error, ErrorKind};
use std::fmt;

/// The largest secret, in bytes: what the Credential Manager of Windows takes, and a cookie as well.
pub const MAX_SECRET_BYTES: usize = 2560;

/// A token, a password or a key, as text. Its `Debug` output does not have the text, so that it does not get into a log
/// with what it is a part of.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The text. Give it to what needs it, and to nothing that writes it down.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn into_text(self) -> String {
        self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<&str> for Secret {
    fn from(text: &str) -> Self {
        Self(text.to_owned())
    }
}

/// Why the secure storage did not do what it was asked. No text here has a part of a secret.
///
/// It turns into an [`Error`] with `?`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SecretError {
    /// There is no keychain: a Linux system without a Secret Service, a person without a keychain, or a page whose
    /// cookies the browser does not take. The text says which.
    Unavailable(String),
    /// The keychain is locked, and the person could not be asked to unlock it.
    Locked,
    /// The person was asked, and said no or closed the question.
    Refused,
    /// The secret is larger than [`MAX_SECRET_BYTES`].
    TooLarge,
    /// Anything else, such as an app without an id.
    Failed(Error),
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(why) => write!(f, "there is no secure storage: {why}"),
            Self::Locked => f.write_str("the keychain is locked"),
            Self::Refused => f.write_str("the person did not allow the use of the keychain"),
            Self::TooLarge => write!(f, "a secret has at most {MAX_SECRET_BYTES} bytes"),
            Self::Failed(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SecretError {}

impl From<Error> for SecretError {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

impl From<SecretError> for Error {
    fn from(error: SecretError) -> Self {
        let kind = match error {
            SecretError::Failed(error) => return error,
            SecretError::TooLarge => ErrorKind::Usage,
            SecretError::Unavailable(_) | SecretError::Locked | SecretError::Refused => {
                ErrorKind::Platform
            }
        };

        Self::new(kind, error.to_string())
    }
}
