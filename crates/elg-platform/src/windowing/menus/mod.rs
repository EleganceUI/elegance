//! The app's menus as the system shows them: the menu bar of the screen on macOS (`NSMenu`, the app's main menu),
//! the menu bar of each window on Windows (a Win32 menu of the window). Each system's part is a file of its own;
//! elsewhere the system shows none, and the app draws its menus in its windows.
//!
//! What the person chooses comes back through the loop's proxy, as the id of the item and the window it was
//! chosen in where the system says (Windows); on macOS, whose menus are the app's, it is the window that has the
//! keyboard, which the platform knows.

use crate::{MenuEntry, WindowId};
use std::cell::RefCell;
use std::rc::Rc;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// What is told of an item that was chosen: the window, where the system says which, and the item's id.
pub(super) type Chooser = Rc<dyn Fn(Option<WindowId>, u32)>;

thread_local! {
    /// How a choice reaches the loop. The menus belong to the thread of the windows, which is the one that sets it.
    static CHOOSER: RefCell<Option<Chooser>> = const { RefCell::new(None) };
}

/// Whether the system shows the menus of the app.
pub(super) const SHOWN: bool = cfg!(any(target_os = "macos", windows));

/// Makes `chooser` what an item that is chosen is told to.
pub(super) fn set_chooser(chooser: Chooser) {
    CHOOSER.with(|slot| *slot.borrow_mut() = Some(chooser));
}

/// Tells the loop that the item with `id` was chosen.
#[cfg(any(target_os = "macos", windows))]
fn chosen(window: Option<WindowId>, id: u32) {
    let chooser = CHOOSER.with(|slot| slot.borrow().clone());

    if let Some(chooser) = chooser {
        chooser(window, id);
    }
}

/// Shows `menus` as the menus of `window` (`id` in the program), or of the app where the menu bar is the app's.
pub(super) fn set(window: &winit::window::Window, id: WindowId, menus: &[MenuEntry]) {
    #[cfg(target_os = "macos")]
    {
        let _ = (window, id);
        macos::set(menus);
    }

    #[cfg(windows)]
    windows::set(window, id, menus);

    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = (window, id, menus);
}
