//! Per-window background brush on Windows, installed via a window subclass handling `WM_ERASEBKGND`.
//! Windows shows what is behind the app's frame (the surface that GDI paints) while composing the
//! window without one; storing the brush per-window avoids mutating winit's shared window class
//! (`GCLP_HBRBACKGROUND`) across opaque windows in multi-window apps, and frees each brush on
//! `WM_NCDESTROY`.

use raw_window_handle::RawWindowHandle;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, FillRect, GdiFlush, GetDC, HBRUSH, HDC, HGDIOBJ, ReleaseDC,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, WM_ERASEBKGND, WM_NCDESTROY};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::WindowAttributes;

/// The class of the windows that show what is behind them, kept distinct from opaque windows.
const SEE_THROUGH_CLASS: &str = "Elegance see-through window";

/// Subclass identifier for per-window background painting ("ELGB").
const SUBCLASS: usize = 0x454c_4742;

/// Tracks the live `HBRUSH` per `HWND` so we can replace/paint/destroy brushes without importing
/// `GetWindowSubclass` (which ComCtl32 v5 only exports by ordinal, causing loader failures on
/// executables without a ComCtl32 v6 manifest).
fn brushes() -> &'static Mutex<HashMap<isize, usize>> {
    static BRUSHES: OnceLock<Mutex<HashMap<isize, usize>>> = OnceLock::new();
    BRUSHES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The attributes of a window that shows what is behind it, which nothing paints the background of.
pub(in crate::windowing) fn see_through(attributes: WindowAttributes) -> WindowAttributes {
    attributes.with_class_name(SEE_THROUGH_CLASS)
}

fn hwnd(window: RawWindowHandle) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = window else {
        return None;
    };

    Some(HWND(handle.hwnd.get() as *mut c_void))
}

/// Sets a solid per-window background brush of `rgb`, used to erase the window background on
/// `WM_ERASEBKGND` and deleted cleanly on replacement or `WM_NCDESTROY`, then paints now.
pub(super) fn set(window: RawWindowHandle, [r, g, b]: [u8; 3]) {
    let Some(hwnd) = hwnd(window) else {
        return;
    };

    // SAFETY: `hwnd` is a live window of this process. Any previous brush stored in `brushes()`
    // was created by `set`, and is deleted only after replacing the subclass reference data.
    unsafe {
        let brush = CreateSolidBrush(COLORREF(
            u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16,
        ));

        if brush.is_invalid() {
            return;
        }

        if !SetWindowSubclass(hwnd, Some(subclass), SUBCLASS, brush.0 as usize).as_bool() {
            let _ = DeleteObject(HGDIOBJ(brush.0));
            return;
        }

        // Track the previous brush in `brushes()` instead of calling `GetWindowSubclass`, which
        // ComCtl32 v5 only exports by ordinal and fails to load without a ComCtl32 v6 manifest.
        let old = brushes()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(hwnd.0 as isize, brush.0 as usize);

        if let Some(old) = old
            && old != 0
        {
            let _ = DeleteObject(HGDIOBJ(old as *mut c_void));
        }
    }

    paint(window);
}

/// Paints what Windows shows behind the app's frame in the window with its brush, if set.
pub(super) fn paint(window: RawWindowHandle) {
    let Some(hwnd) = hwnd(window) else {
        return;
    };

    // Read the window's brush from `brushes()` rather than `GetWindowSubclass` so binaries without
    // a ComCtl32 v6 manifest do not fail at startup with a missing named entry point.
    let Some(brush) = brushes()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(hwnd.0 as isize))
        .copied()
        .filter(|&brush| brush != 0)
    else {
        return;
    };

    // SAFETY: `hwnd` is a live window of this process; the DC is released and the brush belongs to
    // the subclass until replaced or destroyed on this UI thread.
    unsafe {
        let mut client = RECT::default();

        if GetClientRect(hwnd, &mut client).is_err() {
            return;
        }

        let dc = GetDC(Some(hwnd));

        if dc.is_invalid() {
            return;
        }

        FillRect(dc, &client, HBRUSH(brush as *mut c_void));
        ReleaseDC(Some(hwnd), dc);
        let _ = GdiFlush();
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match msg {
        WM_ERASEBKGND if data != 0 => {
            let dc = HDC(wparam.0 as *mut c_void);
            if !dc.is_invalid() {
                let mut client = RECT::default();
                // SAFETY: `hwnd` and `dc` come from Windows' `WM_ERASEBKGND` dispatch, and `data`
                // is the live `HBRUSH` installed by `set`.
                if unsafe { GetClientRect(hwnd, &mut client) }.is_ok() {
                    unsafe { FillRect(dc, &client, HBRUSH(data as *mut c_void)) };
                    return LRESULT(1);
                }
            }
            // SAFETY: delegates unhandled messages to the next window procedure.
            unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
        }
        WM_NCDESTROY => {
            let removed = brushes()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&(hwnd.0 as isize));
            // SAFETY: window is being destroyed; remove our subclass and free the owned brush.
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS);
                let brush = removed.unwrap_or(data);
                if brush != 0 {
                    let _ = DeleteObject(HGDIOBJ(brush as *mut c_void));
                }
                DefSubclassProc(hwnd, msg, wparam, lparam)
            }
        }
        // SAFETY: delegates all other messages to the next window procedure.
        _ => unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) },
    }));

    result.unwrap_or_else(|_| {
        // SAFETY: fallback to default subclass proc if a panic was caught at the FFI boundary.
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    })
}
