//! Where there is no session bus, the badge and the progress bar do nothing and nothing goes wrong. A
//! program of its own, as it sets the bus of the process.
#![cfg(target_os = "linux")]

use elg_platform::desktop::native::testing::LinuxDesktop;
use elg_platform::desktop::{DesktopBackend, ProgressState};
use std::time::Duration;

fn main() {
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
