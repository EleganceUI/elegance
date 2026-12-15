//! The dialogs for files reach the portal of the desktop over D-Bus as it expects them, and what it
//! answers is what the app gets. The portal is a made up one, on a bus of the test's own.

// The bus is the Linux desktop's; this program has nothing to do on another system, and still needs
// a `main`, as its harness is its own.
#[cfg(target_os = "linux")]
#[path = "linux/bus_dialogs.rs"]
mod linux;

fn main() {
    #[cfg(target_os = "linux")]
    linux::main();
}
