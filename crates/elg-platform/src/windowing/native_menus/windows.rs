//! The app's menus as the Win32 menu bar of a window. An item's id is its command: choosing it sends the window
//! `WM_COMMAND`, which a subclass of the window takes before winit's procedure (winit has nothing for it), with the
//! program's id of the window as what the subclass was given. The shortcut of an item is written after its title;
//! the keys themselves come to the app as keys, which choose the item there.

use crate::{MenuEntry, WindowId};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateMenu, CreatePopupMenu, DestroyMenu, DrawMenuBar, GetMenu, HMENU,
    MENU_ITEM_FLAGS, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, SetMenu, WM_COMMAND,
    WM_NCDESTROY,
};
use windows::core::PCWSTR;

/// The subclass's id among those of the window.
const SUBCLASS: usize = 0x454c_474d;

/// The largest id that `WM_COMMAND` carries: an item past it is shown, not enabled.
const LARGEST_COMMAND: u32 = 0xFFFF;

fn hwnd(window: &winit::window::Window) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };

    Some(HWND(handle.hwnd.get() as *mut std::ffi::c_void))
}

/// Makes `menus` the menu bar of `window`, which the program calls `id`.
pub(super) fn set(window: &winit::window::Window, id: WindowId, menus: &[MenuEntry]) {
    let Some(hwnd) = hwnd(window) else {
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

/// Adds `entry` to `menu`, with what is in it.
///
/// # Safety
///
/// `menu` is a menu that this thread made and has not destroyed.
unsafe fn append(menu: HMENU, entry: &MenuEntry) {
    if entry.separator {
        // SAFETY: as the caller says.
        let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };

        return;
    }

    let mut flags = MF_STRING;

    if !entry.enabled || (entry.submenu.is_empty() && (entry.id == 0 || entry.id > LARGEST_COMMAND))
    {
        flags |= MF_GRAYED;
    }

    if entry.checked == Some(true) {
        flags |= MF_CHECKED;
    }

    let mut text = entry.title.replace('&', "&&");

    if !entry.shortcut_text.is_empty() {
        text.push('\t');
        text.push_str(&entry.shortcut_text);
    }

    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();

    if entry.submenu.is_empty() {
        let command = if entry.id > LARGEST_COMMAND {
            0
        } else {
            entry.id
        };

        // SAFETY: as the caller says; the text ends with a zero and outlives the call, which copies it.
        let _ = unsafe { AppendMenuW(menu, flags, command as usize, PCWSTR(wide.as_ptr())) };

        return;
    }

    // SAFETY: as the caller says. A popup that is appended belongs to the menu, which destroys it with itself.
    unsafe {
        let Ok(popup) = CreatePopupMenu() else {
            return;
        };

        for child in &entry.submenu {
            append(popup, child);
        }

        let flags: MENU_ITEM_FLAGS = flags | MF_POPUP;

        if AppendMenuW(menu, flags, popup.0 as usize, PCWSTR(wide.as_ptr())).is_err() {
            let _ = DestroyMenu(popup);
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
