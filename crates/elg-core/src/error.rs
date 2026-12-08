//! Error types shared by every Elegance crate.

use std::fmt;

/// The category of an [`Error`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// A font, image or file could not be loaded.
    Resource,
    /// The GPU or its driver failed.
    Gpu,
    /// The operating system refused or failed an operation.
    Platform,
    /// The API was used wrongly, for example an effect created with no owner.
    Usage,
}

/// An error that Elegance reports to the app.
///
/// Bugs inside Elegance are not errors: they go through [`internal_error`](crate::internal_error)
/// and abort. Misuse of the API is reported with [`ErrorKind::Usage`], either as a returned
/// `Err` or, where the call site cannot return one, as a panic carrying an `Error` payload
/// (see [`throw_usage`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    message: String,
}

/// Shorthand for results that fail with an [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Creates an error of the given kind.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// Creates a [`ErrorKind::Resource`] error.
    pub fn resource(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Resource, message)
    }

    /// Creates a [`ErrorKind::Gpu`] error.
    pub fn gpu(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Gpu, message)
    }

    /// Creates a [`ErrorKind::Platform`] error.
    pub fn platform(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Platform, message)
    }

    /// Creates a [`ErrorKind::Usage`] error.
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Usage, message)
    }

    /// The category of the error.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// The human-readable message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// Panics with a [`ErrorKind::Usage`] [`Error`] as the payload.
///
/// Used where API misuse is detected deep inside a call that cannot return a `Result`.
/// App-code boundaries catch the payload and report it like any other app error.
#[track_caller]
pub fn throw_usage(message: impl Into<String>) -> ! {
    std::panic::panic_any(Error::usage(message))
}

/// What the app asks for after an error was reported to its error handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorAction {
    /// Keep running.
    Resume,
    /// End the run.
    Quit,
}

/// Which kind of app code was running when an error escaped it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppCode {
    /// A view body.
    Body,
    /// An effect.
    Effect,
    /// An event handler.
    EventHandler,
    /// A task posted to the UI thread.
    Task,
    /// A timer action.
    Timer,
    /// An `on_appear` or `on_disappear` action.
    LifecycleAction,
    /// Layout code.
    Layout,
    /// Drawing code.
    Drawing,
    /// A callback the app gave Elegance to call: on the UI thread, when a window's frame has been
    /// presented, or from a foreign thread.
    Callback,
}

impl AppCode {
    /// A short phrase naming the code, used in log lines.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Body => "a view body",
            Self::Effect => "an effect",
            Self::EventHandler => "an event handler",
            Self::Task => "a posted task",
            Self::Timer => "a timer action",
            Self::LifecycleAction => "a lifecycle action",
            Self::Layout => "layout code",
            Self::Drawing => "drawing code",
            Self::Callback => "a callback",
        }
    }
}
