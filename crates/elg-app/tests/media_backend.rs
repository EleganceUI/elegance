//! Making an app gives it the media of the system: a camera made afterwards asks the system for
//! cameras, and with none says so.

use elg_app::App;
use elg_core::ui_tasks::run_ui_tasks;
use elg_media::{Camera, CameraOptions, camera_devices, media_backend};

#[test]
fn an_app_installs_the_media_of_the_system_and_a_camera_without_a_device_says_so() {
    let _app = App::new();

    // A system that the platform has no cameras for yet gives no backend.
    if media_backend().is_none() {
        println!("media_backend: this system has no media backend yet");

        return;
    }

    if !camera_devices().is_empty() {
        println!("media_backend: this machine has a camera, which is not opened by a test");

        return;
    }

    // Made with the backend, so it does not say that cameras are unavailable.
    let camera = Camera::new(CameraOptions::default());

    assert_eq!(camera.error(), "");

    camera.start();

    // The thread that looks for a camera finds none, and says so and then that it is not running: two tasks.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);

    while (camera.error().is_empty() || camera.is_running()) && std::time::Instant::now() < deadline
    {
        run_ui_tasks();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    assert_eq!(camera.error(), "no camera was found");
    assert!(!camera.is_running());

    camera.stop();
}
