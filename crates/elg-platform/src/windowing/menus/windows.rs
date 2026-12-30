//! The app's menus as the Win32 menu bar of a window. An item's id is its command: choosing it sends the window
//! `WM_COMMAND`, which a subclass of the window takes before winit's procedure (winit has nothing for it), with the
//! program's id of the window as what the subclass was given. The shortcut of an item is written after its title;
//! the keys themselves come to the app as keys, which choose the item there.

use crate::win32_util::{
    append_menu_action, append_menu_separator, append_menu_submenu, is_menu_command,
    set_menu_item_state,
};
use crate::windowing::handles::hwnd_of;
use crate::{MenuEntry, WindowId};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateMenu, DestroyMenu, DrawMenuBar, GetMenu, GetSubMenu, HMENU, SetMenu, WM_COMMAND,
    WM_NCDESTROY,
};

/// The subclass's id among those of the window.
const SUBCLASS: usize = 0x454c_474d;

/// Makes `menus` the menu bar of `window`, which the program calls `id`.
pub(super) fn set(window: &winit::window::Window, id: WindowId, menus: &[MenuEntry]) {
    let Some(hwnd) = hwnd_of(window) else {
        return;
    };
    let inner = window.inner_size();

    // SAFETY: the window is a live one of this thread. The menus are made here and given to the window, which
    // destroys them with itself; the one that it had is destroyed once it has another.
    unsafe {
        let before = GetMenu(hwnd);

        if menus.is_empty() {
            if !before.is_invalid() {
                let _ = SetMenu(hwnd, None);
                let _ = DrawMenuBar(hwnd);
                let _ = DestroyMenu(before);
            }

            return;
        }

        let Ok(bar) = CreateMenu() else {
            return;
        };

        for entry in menus {
            append(bar, entry);
        }

        let _ = SetWindowSubclass(hwnd, Some(subclass), SUBCLASS, id.0 as usize);

        if SetMenu(hwnd, Some(bar)).is_err() {
            let _ = DestroyMenu(bar);

            return;
        }

        let _ = DrawMenuBar(hwnd);

        if before.is_invalid() {
            // The bar took its height from the content: the window grows by it, so that the content keeps the size
            // that the app asked for.
            let _ = window.request_inner_size(inner);
        } else {
            let _ = DestroyMenu(before);
        }
    }
}

/// Changes which items of the window's menu bar can be chosen, and their marks, to those of `menus`, which has the same
/// items. Gives whether it did: not where the window has no menu bar.
pub(super) fn update(window: &winit::window::Window, menus: &[MenuEntry]) -> bool {
    let Some(hwnd) = hwnd_of(window) else {
        return false;
    };

    // SAFETY: the window is a live one of this thread, and its menu is one that `set` made, with an item for each entry in
    // their order.
    unsafe {
        let bar = GetMenu(hwnd);

        if bar.is_invalid() {
            return false;
        }

        change(bar, menus);

        let _ = DrawMenuBar(hwnd);
    }

    true
}

/// Changes the items of `menu`, and those in them, to what `entries` say of them.
///
/// # Safety
///
/// `menu` is a menu that this thread made from the same items and has not destroyed.
unsafe fn change(menu: HMENU, entries: &[MenuEntry]) {
    for (index, entry) in entries.iter().enumerate() {
        if entry.separator {
            continue;
        }

        // SAFETY: as the caller says.
        unsafe {
            // An item that cannot be told of was made as one that cannot be chosen, and stays that.
            let can_be_told = !entry.submenu.is_empty() || is_menu_command(entry.id);

            set_menu_item_state(
                menu,
                index as u32,
                entry.enabled && can_be_told,
                entry.checked == Some(true),
            );

            if !entry.submenu.is_empty() {
                let submenu = GetSubMenu(menu, index as i32);

                if !submenu.is_invalid() {
                    change(submenu, &entry.submenu);
                }
            }
        }
    }
}

/// Adds `entry` to `menu`, with what is in it.
///
/// # Safety
///
/// `menu` is a menu that this thread made and has not destroyed.
unsafe fn append(menu: HMENU, entry: &MenuEntry) {
    // SAFETY: as the caller says.
    unsafe {
        if entry.separator {
            append_menu_separator(menu);

            return;
        }

        let checked = entry.checked == Some(true);

        if entry.submenu.is_empty() {
            append_menu_action(
                menu,
                entry.id,
                &entry.title,
                &entry.shortcut_text,
                entry.enabled,
                checked,
            );
        } else {
            append_menu_submenu(
                menu,
                &entry.title,
                &entry.shortcut_text,
                entry.enabled,
                checked,
                |popup| {
                    for child in &entry.submenu {
                        append(popup, child);
                    }
                },
            );
        }
    }
}

/// Takes the command of an item that was chosen, and passes everything else on.
unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass: usize,
    window: usize,
) -> LRESULT {
    // Never unwind across a Win32 subclass FFI boundary.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // A menu's command: 0 in the high word (1 is an accelerator's) and no control.
        if message == WM_COMMAND && (wparam.0 >> 16) & 0xFFFF == 0 && lparam.0 == 0 {
            let command = (wparam.0 & 0xFFFF) as u32;
            if command != 0 {
                super::chosen(Some(WindowId(window as u32)), command);
            }

            return LRESULT(0);
        }

        if message == WM_NCDESTROY {
            // SAFETY: the subclass of this window, taken away as the window ends.
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS) };
        }

        // SAFETY: the message as it came, to the procedure that the subclass is in front of.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }))
    .unwrap_or(LRESULT(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, GetMenuState, MF_BYPOSITION, MF_CHECKED, MF_GRAYED,
    };

    #[test]
    fn items_that_change_in_place_are_as_they_would_be_made() {
        let item = |id: u32, enabled: bool, checked: Option<bool>| MenuEntry {
            id,
            title: "Item".to_owned(),
            enabled,
            checked,
            ..MenuEntry::default()
        };
        // Of those that are never told, one has no id, and the id of the other is no command.
        let items = |enabled: bool, checked: Option<bool>| {
            [0, 1, 0xFFFF, 0x1_0000].map(|id| item(id, enabled, checked))
        };
        let (before, after) = (items(false, Some(false)), items(true, Some(true)));
        // Whether each cannot be chosen, and whether it has a mark.
        let states = |menu: HMENU| {
            [0, 1, 2, 3].map(|position| {
                // SAFETY: the menu is one that the test made.
                let state = unsafe { GetMenuState(menu, position, MF_BYPOSITION) };

                (state & MF_GRAYED.0 != 0, state & MF_CHECKED.0 != 0)
            })
        };

        // SAFETY: the menus are made and destroyed here, and no window has them.
        unsafe {
            let (changed, made) = (CreatePopupMenu().unwrap(), CreatePopupMenu().unwrap());

            for (before, after) in before.iter().zip(&after) {
                append(changed, before);
                append(made, after);
            }

            assert_eq!(states(changed), [(true, false); 4]);

            change(changed, &after);

            assert_eq!(
                states(changed),
                [(true, true), (false, true), (false, true), (true, true)]
            );
            assert_eq!(states(changed), states(made));

            let _ = DestroyMenu(changed);
            let _ = DestroyMenu(made);
        }
    }
}
