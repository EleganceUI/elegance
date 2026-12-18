//! The accent colour of the system reaches the app from the settings portal over D-Bus, and what the portal
//! says is what the app gets. The portal is a made up one, on a bus of the test's own.

// The bus is the Linux desktop's; this program has nothing to do on another system, and still needs
// a `main`, as its harness is its own.
#[cfg(target_os = "linux")]
#[path = "linux/bus_accent.rs"]
mod linux;

fn main() {
    #[cfg(target_os = "linux")]
    linux::main();
}
