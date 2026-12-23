//! What the bridge answers when it cannot do what it is asked.

use eleganceui::GpuImageError;
use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// No backend of the bridge shares images for this graphics API (it is named): see the crate
    /// documentation for what a backend is and where it is registered.
    Unsupported(wgpu::Backend),
    /// A size, a format or a budget that cannot be, or that the device cannot make.
    InvalidConfig,
    /// Every frame of the budget (`Config::max_frames`) is in use.
    Busy,
    /// The graphics device, or what the backend asked of it, failed.
    Device(String),
    /// The memory of a shareable image could not be made.
    Allocation,
    /// The renderer of Elegance did not accept the frame: no renderer yet
    /// (`GpuImageError::DeviceUnavailable`), or one that cannot import it.
    Publish(GpuImageError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unsupported(api) => {
                write!(f, "GPU image sharing is not implemented for {api:?} here")
            }
            Error::InvalidConfig => f.write_str("invalid GPU image configuration"),
            Error::Busy => f.write_str("every GPU image frame is in use"),
            Error::Device(message) => write!(f, "GPU device error: {message}"),
            Error::Allocation => f.write_str("could not allocate a shareable GPU image"),
            Error::Publish(error) => {
                let reason = match error {
                    GpuImageError::InvalidArgument => "invalid argument",
                    GpuImageError::DeviceUnavailable => "Elegance's render device is unavailable",
                    GpuImageError::Unsupported => "unsupported",
                    GpuImageError::ImportFailed => "import failed",
                };

                write!(f, "publishing the GPU image failed: {reason}")
            }
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn device(error: impl fmt::Display) -> Self {
        Error::Device(error.to_string())
    }
}
