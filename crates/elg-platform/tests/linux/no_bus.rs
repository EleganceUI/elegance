use elg_platform::desktop::native::testing::LinuxDesktop;
use elg_platform::desktop::{DesktopBackend, ProgressState};
use std::time::Duration;

pub fn main() {
    // SAFETY: nothing has started a thread yet.
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/no/such/bus") };

    let desktop = LinuxDesktop::with_app_id("elg-test".to_owned());

    desktop.set_badge(Some("1".to_owned()));
    desktop.set_progress(Some(0.1), ProgressState::Normal);
    desktop.set_badge(None);

    // The thread of the desktop has had its turn.
    std::thread::sleep(Duration::from_millis(300));

    drop(desktop);

    println!("no_bus: ok");
}
