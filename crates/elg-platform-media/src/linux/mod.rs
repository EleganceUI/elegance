//! Linux: cameras through Video4Linux2.

mod camera;
mod devices;

use elg_media::{CameraDevice, CameraEngine, CameraRequest, EngineHost, MediaBackend};

/// What this system gives for media.
pub struct LinuxMedia;

impl MediaBackend for LinuxMedia {
    fn cameras(&self) -> Vec<CameraDevice> {
        devices::cameras()
    }

    fn open_camera(
        &self,
        request: &CameraRequest,
        host: EngineHost,
    ) -> Result<Box<dyn CameraEngine>, String> {
        Ok(Box::new(camera::V4l2Camera::new(request.clone(), host)))
    }
}
