//! A tray icon is registered with the watcher of the desktop as a StatusNotifierItem with the menu
//! of `dbusmenu`, what is chosen in the menu reaches the app, and the tooltip and the menu can be
//! changed. The watcher is a made up one, on a bus of the test's own.

// The bus is the Linux desktop's; this program has nothing to do on another system, and still needs
// a `main`, as its harness is its own.
#[cfg(target_os = "linux")]
#[path = "linux/bus_tray.rs"]
mod linux;

fn main() {
    #[cfg(target_os = "linux")]
    linux::main();
}
