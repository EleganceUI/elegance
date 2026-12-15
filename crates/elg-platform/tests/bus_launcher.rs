//! The badge and the progress bar reach a launcher over D-Bus as the signals it listens for, on a bus
//! of the test's own. A program of its own, as it sets the bus of the process.

// The bus is the Linux desktop's; this program has nothing to do on another system, and still needs
// a `main`, as its harness is its own.
#[cfg(target_os = "linux")]
#[path = "linux/bus_launcher.rs"]
mod linux;

fn main() {
    #[cfg(target_os = "linux")]
    linux::main();
}
