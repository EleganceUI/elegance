//! Shared Win32 RAII and GDI/menu helpers used across `windowing`, `desktop::native`, and `media`.

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, DeleteObject, HBITMAP, HGDIOBJ,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuItem, CreateIconIndirect, CreatePopupMenu, DestroyMenu, EnableMenuItem,
    HICON, HMENU, ICONINFO, MENU_ITEM_FLAGS, MF_BYPOSITION, MF_CHECKED, MF_ENABLED, MF_GRAYED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
};
use windows::core::{BOOL, PCWSTR};

/// Largest command id carried by `WM_COMMAND` (16-bit word).
const LARGEST_MENU_COMMAND: u32 = 0xFFFF;

/// Whether an item of a menu with this id can be told of by `WM_COMMAND`, where 0 is none. One that cannot is shown as
/// one that cannot be chosen.
pub(crate) fn is_menu_command(id: u32) -> bool {
    id != 0 && id <= LARGEST_MENU_COMMAND
}

/// RAII MTA COM apartment guard for worker threads using WinRT or Media Foundation.
pub(crate) struct ComGuard(bool);

impl ComGuard {
    /// Initializes MTA COM on the current thread; if this thread already has a COM apartment
    /// (`RPC_E_CHANGED_MODE`), [`Drop`] will not call `CoUninitialize`.
    pub(crate) fn enter() -> Self {
        // SAFETY: initialize MTA COM if this thread has no apartment yet.
        let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();

        Self(ok)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: paired with a successful `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Builds a top-down 32-bit BGRA [`BITMAPINFO`] header for `CreateDIBSection`.
pub(crate) fn bgra_dib_info(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative height selects a top-down DIB.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Converts a 32-bit BGRA color `HBITMAP` into an `HICON` and deletes `color` (and the temporary
/// 1-bpp mask bitmap).
///
/// # Safety
///
/// `color` must be a valid `HBITMAP` of dimensions `width x height` owned by the caller (not
/// currently selected into a device context).
pub(crate) unsafe fn hicon_from_color_bitmap(
    color: HBITMAP,
    width: i32,
    height: i32,
) -> Option<HICON> {
    // SAFETY: GDI objects created and released here; `color` is owned by the caller.
    unsafe {
        let mask = CreateBitmap(width, height, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        })
        .ok();

        let _ = DeleteObject(HGDIOBJ(mask.0));
        let _ = DeleteObject(HGDIOBJ(color.0));

        icon
    }
}

/// Encodes a menu item title (escaping `&` as `&&`, with optional tab-separated shortcut text) as a
/// NUL-terminated UTF-16 buffer for Win32 `AppendMenuW`.
pub(crate) fn escape_menu_title_wide(title: &str, shortcut: &str) -> Vec<u16> {
    let mut text = title.replace('&', "&&");

    if !shortcut.is_empty() {
        text.push('\t');
        text.push_str(shortcut);
    }

    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Appends a separator to `menu`.
///
/// # Safety
///
/// `menu` must be a live `HMENU` created on this thread.
pub(crate) unsafe fn append_menu_separator(menu: HMENU) {
    // SAFETY: caller guarantees `menu` is valid.
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
}

/// Appends a leaf command item to `menu`, disabling items whose `id` is no command ([`is_menu_command`]) so Win32 never
/// silently truncates a command id.
///
/// # Safety
///
/// `menu` must be a live `HMENU` created on this thread.
pub(crate) unsafe fn append_menu_action(
    menu: HMENU,
    id: u32,
    title: &str,
    shortcut: &str,
    enabled: bool,
    checked: bool,
) {
    let valid_id = is_menu_command(id);
    let mut flags: MENU_ITEM_FLAGS = MF_STRING;

    if !enabled || !valid_id {
        flags |= MF_GRAYED;
    }

    if checked {
        flags |= MF_CHECKED;
    }

    let wide = escape_menu_title_wide(title, shortcut);
    let command = if valid_id { id as usize } else { 0 };

    // SAFETY: `menu` is valid; `wide` is NUL-terminated and outlives `AppendMenuW`.
    let _ = unsafe { AppendMenuW(menu, flags, command, PCWSTR(wide.as_ptr())) };
}

/// Creates a popup submenu, populates it with `populate`, and attaches it to `menu`. Destroys the
/// child `HMENU` if `AppendMenuW` fails so no handle leaks.
///
/// # Safety
///
/// `menu` must be a live `HMENU` created on this thread.
pub(crate) unsafe fn append_menu_submenu(
    menu: HMENU,
    title: &str,
    shortcut: &str,
    enabled: bool,
    checked: bool,
    populate: impl FnOnce(HMENU),
) {
    // SAFETY: `menu` is valid; child popup is destroyed if attaching it fails.
    unsafe {
        let Ok(popup) = CreatePopupMenu() else {
            return;
        };

        populate(popup);

        let mut flags: MENU_ITEM_FLAGS = MF_STRING | MF_POPUP;

        if !enabled {
            flags |= MF_GRAYED;
        }

        if checked {
            flags |= MF_CHECKED;
        }

        let wide = escape_menu_title_wide(title, shortcut);

        if AppendMenuW(menu, flags, popup.0 as usize, PCWSTR(wide.as_ptr())).is_err() {
            let _ = DestroyMenu(popup);
        }
    }
}

/// Changes whether the item at `position` in `menu` can be chosen, and its mark.
///
/// # Safety
///
/// `menu` must be a live `HMENU` created on this thread.
pub(crate) unsafe fn set_menu_item_state(menu: HMENU, position: u32, enabled: bool, checked: bool) {
    let enabled = if enabled { MF_ENABLED } else { MF_GRAYED };
    let checked = if checked { MF_CHECKED } else { MF_UNCHECKED };

    // SAFETY: `menu` is valid; a position with no item is refused.
    unsafe {
        let _ = EnableMenuItem(menu, position, MF_BYPOSITION | enabled);

        CheckMenuItem(menu, position, (MF_BYPOSITION | checked).0);
    }
}
