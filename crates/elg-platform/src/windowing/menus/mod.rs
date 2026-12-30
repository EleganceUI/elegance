//! The app's menus as the system shows them: the menu bar of the screen on macOS (`NSMenu`, the app's main menu),
//! the menu bar of each window on Windows (a Win32 menu of the window). Each system's part is a file of its own;
//! elsewhere the system shows none, and the app draws its menus in its windows.
//!
//! What the person chooses comes back through the loop's proxy, as the id of the item and the window it was
//! chosen in where the system says (Windows); on macOS, whose menus are the app's, it is the window that has the
//! keyboard, which the platform knows.

use crate::{MenuEntry, WindowId};
use std::cell::RefCell;
#[cfg(any(target_os = "macos", windows))]
use std::collections::HashMap;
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

#[cfg(any(target_os = "macos", windows))]
thread_local! {
    /// What the system was given: by window where the menus are a window's, and once where they are the app's.
    static GIVEN: RefCell<HashMap<Option<WindowId>, Vec<MenuEntry>>> = RefCell::default();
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

/// Whether the menus are the same items, which differ at most in whether they can be chosen and in their marks.
#[cfg(any(target_os = "macos", windows, test))]
fn are_the_same_items(before: &[MenuEntry], now: &[MenuEntry]) -> bool {
    before.len() == now.len()
        && before.iter().zip(now).all(|(before, now)| {
            let MenuEntry {
                id,
                title,
                separator,
                enabled: _,
                checked: _,
                shortcut,
                shortcut_text,
                app_has_keys_first,
                role,
                by_system,
                submenu,
            } = before;

            *id == now.id
                && *title == now.title
                && *separator == now.separator
                && *shortcut == now.shortcut
                && *shortcut_text == now.shortcut_text
                && *app_has_keys_first == now.app_has_keys_first
                && *role == now.role
                && *by_system == now.by_system
                && are_the_same_items(submenu, &now.submenu)
        })
}

/// Shows `menus` as the menus of `window` (`id` in the program), or of the app where the menu bar is the app's. Where the
/// items are those that the system has already, those are changed: other menus would close one that is open.
pub(super) fn set(window: &winit::window::Window, id: WindowId, menus: &[MenuEntry]) {
    #[cfg(any(target_os = "macos", windows))]
    {
        let of = cfg!(windows).then_some(id);
        let before = GIVEN.with(|given| given.borrow_mut().insert(of, menus.to_vec()));
        let same = before.is_some_and(|before| are_the_same_items(&before, menus));

        #[cfg(target_os = "macos")]
        if !(same && macos::update(menus)) {
            macos::set(menus);
        }

        #[cfg(windows)]
        if !(same && windows::update(window, menus)) {
            windows::set(window, id, menus);
        }

        #[cfg(target_os = "macos")]
        let _ = window;
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = (window, id, menus);
}

/// Forgets the menus of a window that is gone.
pub(super) fn forget(window: WindowId) {
    #[cfg(any(target_os = "macos", windows))]
    GIVEN.with(|given| given.borrow_mut().remove(&Some(window)));

    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = window;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menus(title: &str, enabled: bool, checked: bool) -> Vec<MenuEntry> {
        vec![MenuEntry {
            id: 1,
            title: "File".to_owned(),
            enabled: true,
            submenu: vec![MenuEntry {
                id: 2,
                title: title.to_owned(),
                enabled,
                checked: Some(checked),
                ..MenuEntry::default()
            }],
            ..MenuEntry::default()
        }]
    }

    #[test]
    fn menus_are_the_same_items_while_only_what_can_be_chosen_and_the_marks_change() {
        let before = menus("Save", false, false);

        assert!(are_the_same_items(&before, &menus("Save", true, true)));
        assert!(!are_the_same_items(
            &before,
            &menus("Save As", false, false)
        ));
        assert!(!are_the_same_items(&before, &[]));
    }
}
