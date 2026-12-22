//! Video and cameras, to try on each system: `cargo run -p eleganceui-examples --example media [VIDEO]`. The video is
//! the file given, or the second of video that the platform's tests play; the camera starts when it is asked to,
//! which asks the person for the permission to use it the first time on macOS.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;

/// The video to play: the path given to the program, or the test video of `elg-platform`.
fn video_path() -> String {
    std::env::args().nth(1).unwrap_or_else(|| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../crates/elg-platform/tests/support/media/second.mp4"
        )
        .to_owned()
    })
}

#[component]
fn Media() -> impl IntoView {
    let player = VideoPlayer::new(&video_path());
    let camera = Camera::new(CameraOptions::default());
    let cameras = camera_devices()
        .iter()
        .map(|device| device.name.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let cameras = if cameras.is_empty() {
        "No camera".to_owned()
    } else {
        cameras
    };

    let (starts, stops, says) = (camera.clone(), camera.clone(), camera.clone());
    let tells = player.clone();

    player.set_looping(true);

    elg! {
        HStack(spacing: 16) {
            VStack(spacing: 8) {
                VideoView(&player)
                    .frame(width: 320, height: 240)
                VideoControls(&player)
                Text(move || tells.error())
            }
            VStack(spacing: 8) {
                CameraView(&camera)
                    .frame(width: 320, height: 240)
                HStack(spacing: 8) {
                    Button("Start the camera", move || starts.start())
                    Button("Stop", move || stops.stop())
                }
                Text(cameras)
                Text(move || says.error())
            }
        }
        .padding(24)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(WindowDesc::new("Media").size(720, 400), Media);
    app.run()
}
