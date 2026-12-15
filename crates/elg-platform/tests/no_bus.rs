//! Where there is no session bus, the badge and the progress bar do nothing and nothing goes wrong. A
//! program of its own, as it sets the bus of the process.

// The bus is the Linux desktop's; this program has nothing to do on another system, and still needs
// a `main`, as its harness is its own.
#[cfg(target_os = "linux")]
#[path = "linux/no_bus.rs"]
mod linux;

fn main() {
    #[cfg(target_os = "linux")]
    linux::main();
}
