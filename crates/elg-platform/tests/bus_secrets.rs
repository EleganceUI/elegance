//! Secrets go to the Secret Service over D-Bus and come back, with the person asked where the keyring is locked. The
//! service is a made up one, on a bus of the test's own, so that no real keyring is reached.

// The bus is the Linux desktop's; this program has nothing to do on another system, and still needs
// a `main`, as its harness is its own.
#[cfg(target_os = "linux")]
#[path = "linux/bus_secrets.rs"]
mod linux;

fn main() {
    #[cfg(target_os = "linux")]
    linux::main();
}
