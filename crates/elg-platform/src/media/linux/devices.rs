//! Finding the cameras: the `video` nodes of `/dev` that capture.

use elg_media::CameraDevice;
use std::path::{Path, PathBuf};
use v4l::Device;
use v4l::capability::Flags;

/// The nodes `video0`, `video1`, ... of `directory`, in number order.
pub fn video_nodes(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut nodes: Vec<(u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let digits = name.strip_prefix("video")?;

            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }

            Some((digits.parse().ok()?, entry.path()))
        })
        .collect();

    nodes.sort();

    nodes.into_iter().map(|(_, path)| path).collect()
}

/// The name of an already-open camera `device` if it captures and streams, and not, say, a
/// metadata node.
pub fn device_capture_name(device: &Device) -> Option<String> {
    // The library unwraps the text of the card, which a driver may fill with bytes that are not UTF-8.
    let asked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let capabilities = device.query_caps().ok()?;

        let captures = capabilities.capabilities.contains(Flags::VIDEO_CAPTURE)
            && capabilities.capabilities.contains(Flags::STREAMING);

        captures.then_some(capabilities.card)
    }));

    asked.ok().flatten()
}

/// The name of the camera at `path` if it is one that captures and streams, and not, say, the
/// node of its metadata.
pub fn capture_name(path: &Path) -> Option<String> {
    let device = Device::with_path(path).ok()?;
    device_capture_name(&device)
}

/// The cameras of the system.
pub fn cameras() -> Vec<CameraDevice> {
    video_nodes(Path::new("/dev"))
        .into_iter()
        .filter_map(|path| {
            let name = capture_name(&path)?;

            Some(CameraDevice {
                id: path.to_string_lossy().into_owned(),
                name,
            })
        })
        .collect()
}

/// The first of the cameras, which is the one used when none is named.
pub fn first_camera() -> Option<PathBuf> {
    video_nodes(Path::new("/dev"))
        .into_iter()
        .find(|path| capture_name(path).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(names: &[&str]) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "elg-video-nodes-{}-{}",
            std::process::id(),
            names.len()
        ));

        std::fs::create_dir_all(&path).unwrap();

        for name in names {
            std::fs::write(path.join(name), b"").unwrap();
        }

        path
    }

    #[test]
    fn the_video_nodes_are_found_in_number_order_and_nothing_else() {
        let path = directory(&[
            "video10", "video2", "video0", "video", "videoX", "video1a", "vbi0", "null",
        ]);
        let found: Vec<String> = video_nodes(&path)
            .iter()
            .map(|node| node.file_name().unwrap().to_string_lossy().into_owned())
            .collect();

        assert_eq!(found, ["video0", "video2", "video10"]);

        std::fs::remove_dir_all(&path).ok();
    }

    #[test]
    fn a_directory_that_is_not_there_has_no_nodes() {
        assert!(video_nodes(Path::new("/no/such/directory")).is_empty());
    }

    #[test]
    fn a_file_that_is_not_a_camera_has_no_name() {
        let path = directory(&["video0", "x", "y"]);

        assert!(capture_name(&path.join("video0")).is_none());
        assert!(capture_name(&path.join("missing")).is_none());

        std::fs::remove_dir_all(&path).ok();
    }
}
