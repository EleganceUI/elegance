//! What the app's error handler is told.

use elg_core::{AppCode, AppException, ErrorKind};

/// An error or panic that escaped app code while the app was running.
#[derive(Debug, Clone)]
pub struct AppError {
    kind: Option<ErrorKind>,
    message: String,
    code: AppCode,
    panicked: bool,
}

impl AppError {
    // Used by the turn that handles errors, which comes next.
    #[allow(dead_code)]
    pub(crate) fn of(exception: &AppException, code: AppCode) -> Self {
        let error = exception.as_error();

        Self {
            kind: error.map(elg_core::Error::kind),
            message: exception.message(),
            code,
            panicked: error.is_none(),
        }
    }

    /// The kind of the error, when it is one of Elegance's own; `None` for any other panic.
    pub fn kind(&self) -> Option<ErrorKind> {
        self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    /// The kind of app code it escaped.
    pub fn code(&self) -> AppCode {
        self.code
    }

    /// Whether it is a panic that is not one of Elegance's own errors.
    pub fn panicked(&self) -> bool {
        self.panicked
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
