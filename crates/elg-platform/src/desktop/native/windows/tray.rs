//! Tray icons, as icons of the notification area (`Shell_NotifyIconW`). A hidden window of this module, never shown,
//! is what the icons tell what is done with them; a press of either button, or the keyboard, opens the menu (a
//! Win32 popup menu, whose entries' commands are their numbers) where the pointer is. A check box is flipped here.
//! When Explorer starts again (`TaskbarCreated`) the icons are given to it again.

use super::super::flip;
use crate::desktop::{TrayConfig, TrayEntry, TrayEntryKind, TrayEvent, TrayEvents, TrayId};
use elg_core::log_warning;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, GetCursorPos, HICON, HMENU, ICONINFO, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassExW, RegisterWindowMessageW,
    SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx,
    WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WM_NULL, WNDCLASSEXW, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, w};

/// What the icons send the hidden window.
const ICON_MESSAGE: u32 = WM_APP + 1;

/// The icon was chosen with the keyboard: `NIN_SELECT | NINF_KEY`, which the bindings do not name.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// An icon in the notification area.
struct Icon {
    uid: u16,
    menu: Vec<TrayEntry>,
    events: TrayEvents,
    picture: HICON,
    tooltip: String,
}

thread_local! {
    static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
    /// The message that Explorer sends every window when it starts again, and its icons are gone.
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static ICONS: RefCell<HashMap<TrayId, Icon>> = RefCell::new(HashMap::new());
    static NEXT_UID: Cell<u16> = const { Cell::new(1) };
}

fn allocate_uid(icons: &HashMap<TrayId, Icon>) -> Option<u16> {
    let start = NEXT_UID.get();
    for offset in 0..u16::MAX {
        let candidate = start.wrapping_add(offset);
        let candidate = if candidate == 0 { 1 } else { candidate };
        if !icons.values().any(|icon| icon.uid == candidate) {
            let next = candidate.wrapping_add(1);
            NEXT_UID.set(if next == 0 { 1 } else { next });
            return Some(candidate);
        }
    }
    None
}

/// The hidden window, made the first time it is needed.
fn window() -> Option<HWND> {
    if let Some(window) = WINDOW.get() {
        return Some(window);
    }

    // SAFETY: a class and a window of this module, made on the thread that keeps them.
    let made = unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: w!("ElgTrayWindow"),
            ..Default::default()
        };

        RegisterClassExW(&class);
        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));

        // A window of the top level, so that it is told that Explorer started again (a window only for messages is
        // not); it is never shown.
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("ElgTrayWindow"),
            w!("Elegance tray"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok()
    };

    if made.is_none() {
        log_warning("tray icon: can't make the window that the icons tell");
    }

    WINDOW.set(made);

    made
}

/// What the icon is given to the system with: what is asked of it is in `flags`.
fn data(window: HWND, icon: &Icon) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: u32::from(icon.uid),
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: ICON_MESSAGE,
        hIcon: icon.picture,
        ..Default::default()
    };

    // The tooltip has room for 127 characters and the zero that ends it.
    for (to, from) in data
        .szTip
        .iter_mut()
        .zip(icon.tooltip.encode_utf16().take(127))
    {
        *to = from;
    }

    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;

    data
}

/// Gives the icon to the notification area.
fn show(window: HWND, icon: &Icon) {
    let data = data(window, icon);

    // SAFETY: the data is the icon's, alive for the calls.
    unsafe {
        if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
            log_warning("tray icon: the notification area did not take the icon");
        }

        let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
}

pub(super) fn create(id: TrayId, config: TrayConfig, events: TrayEvents) {
    let Some(window) = window() else {
        return;
    };
    let Some(uid) = ICONS.with(|icons| allocate_uid(&icons.borrow())) else {
        log_warning("tray icon: too many active tray icons");
        return;
    };
    let icon = Icon {
        uid,
        picture: picture_of(&config.picture).unwrap_or_default(),
        menu: config.menu,
        events,
        tooltip: config.tooltip,
    };

    show(window, &icon);
    ICONS.with(|icons| icons.borrow_mut().insert(id, icon));
}

pub(super) fn set_tooltip(id: TrayId, tooltip: String) {
    let Some(window) = WINDOW.get() else {
        return;
    };

    // Build `NOTIFYICONDATAW` and release the `RefCell` borrow before calling `Shell_NotifyIconW`,
    // which dispatches incoming sent messages to this thread's `WndProc` synchronously.
    let updated = ICONS.with(|icons| {
        icons.borrow_mut().get_mut(&id).map(|icon| {
            icon.tooltip = tooltip;

            data(window, icon)
        })
    });

    if let Some(data) = updated {
        // SAFETY: the data is the icon's, alive for the call.
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }
}

pub(super) fn set_menu(id: TrayId, menu: Vec<TrayEntry>) {
    ICONS.with(|icons| {
        if let Some(icon) = icons.borrow_mut().get_mut(&id) {
            icon.menu = menu;
        }
    });
}

pub(super) fn remove(id: TrayId) {
    let icon = ICONS.with(|icons| icons.borrow_mut().remove(&id));
    let (Some(window), Some(icon)) = (WINDOW.get(), icon) else {
        return;
    };
    let data = data(window, &icon);

    // SAFETY: the icon's data, and its picture, which no icon shows any more.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);

        if !icon.picture.is_invalid() {
            let _ = DestroyIcon(icon.picture);
        }
    }
}

pub(super) fn remove_all() {
    let all: Vec<TrayId> = ICONS.with(|icons| icons.borrow().keys().copied().collect());

    for id in all {
        remove(id);
    }
}

/// What the icons and Explorer tell the hidden window.
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Never unwind across a Win32 WndProc FFI boundary.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if message == ICON_MESSAGE {
            // Version 4: what was done in the low word, the icon's `uID` in the high.
            let event = (lparam.0 & 0xFFFF) as u32;
            let uid = ((lparam.0 >> 16) & 0xFFFF) as u16;

            if matches!(event, WM_CONTEXTMENU | NIN_SELECT | NIN_KEYSELECT)
                && let Some(id) = ICONS.with(|icons| {
                    icons
                        .borrow()
                        .iter()
                        .find_map(|(&id, icon)| (icon.uid == uid).then_some(id))
                })
            {
                open_menu(window, id);
            }

            return LRESULT(0);
        }

        if message != 0 && message == TASKBAR_CREATED.get() {
            // Snapshot `NOTIFYICONDATAW` before releasing the `ICONS` borrow so re-entrant messages
            // dispatched during `Shell_NotifyIconW` cannot trigger a `RefCell` borrow panic.
            let snapshot: Vec<NOTIFYICONDATAW> = ICONS.with(|icons| {
                icons
                    .borrow()
                    .values()
                    .map(|icon| data(window, icon))
                    .collect()
            });

            for data in &snapshot {
                // SAFETY: `data` is alive for the duration of the calls.
                unsafe {
                    if !Shell_NotifyIconW(NIM_ADD, data).as_bool() {
                        log_warning("tray icon: the notification area did not take the icon");
                    }

                    let _ = Shell_NotifyIconW(NIM_SETVERSION, data);
                }
            }
        }

        // SAFETY: the message as it came, to the system's procedure.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }))
    .unwrap_or(LRESULT(0))
}

/// Opens the menu of the icon where the pointer is, and does what was chosen in it.
fn open_menu(window: HWND, id: TrayId) {
    let Some(entries) = ICONS.with(|icons| icons.borrow().get(&id).map(|icon| icon.menu.clone()))
    else {
        return;
    };

    // SAFETY: a menu made and destroyed here, shown for the window of this module, which is brought to the front
    // first and sent a message after, as the menu needs to close when the person presses elsewhere.
    let command = unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };

        append_all(menu, &entries);

        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let _ = SetForegroundWindow(window);
        let chosen = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON).0,
            at.x,
            at.y,
            window,
            None,
        );
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        chosen.0 as u32
    };

    if command != 0 {
        chosen(id, command);
    }
}

/// An entry of the icon with number `id` was chosen: a check box is flipped, and the app is told.
fn chosen(id: TrayId, entry: u32) {
    let told = ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        let icon = icons.get_mut(&id)?;
        let checked = flip(&mut icon.menu, entry);

        Some((icon.events.clone(), checked))
    });

    // Told with no borrow held: what the app does may change the icons.
    if let Some((events, checked)) = told {
        events(TrayEvent { entry, checked });
    }
}

/// Adds the entries to `menu`.
///
/// # Safety
///
/// `menu` is a menu that this thread made and has not destroyed.
unsafe fn append_all(menu: HMENU, entries: &[TrayEntry]) {
    for entry in entries {
        let title: Vec<u16> = entry
            .title
            .replace('&', "&&")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut flags = MF_STRING;

        if !entry.enabled {
            flags |= MF_GRAYED;
        }

        // SAFETY: as the caller says; the title ends with a zero and outlives each call, which copies it.
        unsafe {
            let _ = match &entry.kind {
                TrayEntryKind::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()),
                TrayEntryKind::Action => {
                    AppendMenuW(menu, flags, entry.id as usize, PCWSTR(title.as_ptr()))
                }
                TrayEntryKind::Check { checked } => {
                    if *checked {
                        flags |= MF_CHECKED;
                    }

                    AppendMenuW(menu, flags, entry.id as usize, PCWSTR(title.as_ptr()))
                }
                TrayEntryKind::Submenu(inner) => {
                    let Ok(popup) = CreatePopupMenu() else {
                        continue;
                    };

                    append_all(popup, inner);

                    AppendMenuW(
                        menu,
                        flags | MF_POPUP,
                        popup.0 as usize,
                        PCWSTR(title.as_ptr()),
                    )
                }
            };
        }
    }
}

/// The picture as an icon: its pixels in a bitmap of 32 bits, blue, green, red and alpha, from the top down.
fn picture_of(picture: &elg_render::display::Image) -> Option<HICON> {
    let width = i32::try_from(picture.width).ok()?;
    let height = i32::try_from(picture.height).ok()?;
    let total = usize::try_from(picture.width)
        .ok()?
        .checked_mul(usize::try_from(picture.height).ok()?)?
        .checked_mul(4)?;

    if width <= 0 || height <= 0 || picture.rgba.len() < total {
        return None;
    }

    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();

    // SAFETY: GDI objects made and let go of here; the bitmap's bits are written within its size.
    unsafe {
        let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(color.0));
            return None;
        }
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u8>(), total);

        for (to, from) in pixels.chunks_exact_mut(4).zip(picture.rgba.chunks_exact(4)) {
            to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
        }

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
