//! Notifications reach a server of the notification service over D-Bus as it expects them, and a
//! click or a closing is told to the app. The server is a made up one, on a bus of the test's own.

// The bus is the Linux desktop's; this program has nothing to do on another system, and still needs
// a `main`, as its harness is its own.
#[cfg(target_os = "linux")]
#[path = "linux/bus_notify.rs"]
mod linux;

fn main() {
    #[cfg(target_os = "linux")]
    linux::main();
}
