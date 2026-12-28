//! What keeps a database from doing what it was asked.

use elg_core::{Error, ErrorKind};
use std::fmt;

/// Why a call of a database failed. A call that failed changed nothing.
///
/// It turns into an [`Error`] with `?`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DatabaseError {
    /// Another tab or another running copy of the app holds the database: one that has an older version of it open and
    /// does not let go, or one that is writing for seconds. Try again, or ask the person to close it.
    Blocked,
    /// A later version of the app has upgraded the database, before it was opened or since. This one can't use it any
    /// more: ask the person to load the page again, or to start the app again.
    Outdated,
    /// The disk is full, or what the browser gives the site is.
    Full,
    /// The database is damaged. The text says how.
    Damaged(String),
    /// Anything else: a table that the schema does not have, a storage that is blocked, and an error that an upgrade
    /// or [`Transaction::update`](super::Transaction::update) gave.
    Failed(Error),
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blocked => {
                f.write_str("another tab or another copy of the app holds the database")
            }
            Self::Outdated => f.write_str("a later version of the app has upgraded the database"),
            Self::Full => f.write_str("there is no room left for the database"),
            Self::Damaged(why) => write!(f, "the database is damaged: {why}"),
            Self::Failed(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for DatabaseError {}

impl From<Error> for DatabaseError {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

impl From<DatabaseError> for Error {
    fn from(error: DatabaseError) -> Self {
        let kind = match error {
            DatabaseError::Failed(error) => return error,
            DatabaseError::Damaged(_) => ErrorKind::Resource,
            DatabaseError::Blocked | DatabaseError::Outdated | DatabaseError::Full => {
                ErrorKind::Platform
            }
        };

        Self::new(kind, error.to_string())
    }
}
