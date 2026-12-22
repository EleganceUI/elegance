//! The brush that the class of the window paints its background with. Windows shows what is behind the app's frame (the
//! surface that GDI paints) while it composes the window without one; winit's class has no brush, and nothing painted
//! that surface, which was shown white.

use raw_window_handle::RawWindowHandle;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, FillRect, GdiFlush, GetDC, HBRUSH, HGDIOBJ, ReleaseDC,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GCLP_HBRBACKGROUND, GetClassLongPtrW, GetClientRect, SetClassLongPtrW,
};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::WindowAttributes;

/// The class of the windows that show what is behind them. winit makes every window of one class, whose brush is the
/// one the last window set (`set`): a see-through window of that class was painted with the colour of another window
/// where it is clear. This class is never given a brush.
const SEE_THROUGH_CLASS: &str = "Elegance see-through window";

/// The attributes of a window that shows what is behind it, which nothing paints the background of.
pub(in crate::windowing) fn see_through(attributes: WindowAttributes) -> WindowAttributes {
    attributes.with_class_name(SEE_THROUGH_CLASS)
}

fn hwnd(window: RawWindowHandle) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = window else {
        return None;
    };

    Some(HWND(handle.hwnd.get() as *mut std::ffi::c_void))
}

/// Makes a brush of `rgb` the class's, which the window's background is erased with (`WM_ERASEBKGND`, which winit
/// leaves to `DefWindowProcW`) as it is shown and resized, and paints the window with it now.
pub(super) fn set(window: RawWindowHandle, [r, g, b]: [u8; 3]) {
    let Some(hwnd) = hwnd(window) else {
        return;
    };

    // SAFETY: the window is a live one of this process. The brush that the class had is one that this made (winit's
    // class has none), and no window paints with it once the class has another.
    unsafe {
        let brush = CreateSolidBrush(COLORREF(
            u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16,
        ));

        if brush.is_invalid() {
            return;
        }

        let old = SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush.0 as isize);

        if old != 0 {
            let _ = DeleteObject(HGDIOBJ(old as *mut std::ffi::c_void));
        }
    }

    paint(window);
}

/// Paints what Windows shows behind the app's frame in the window with the class's brush, where it has one.
pub(super) fn paint(window: RawWindowHandle) {
    let Some(hwnd) = hwnd(window) else {
        return;
    };

    // SAFETY: the window is a live one of this process; its device context is released as it was taken, and the brush
    // is the class's, which this does not delete.
    unsafe {
        let brush = GetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND);

        if brush == 0 {
            return;
        }

        let mut client = RECT::default();

        if GetClientRect(hwnd, &mut client).is_err() {
            return;
        }

        let dc = GetDC(Some(hwnd));

        if dc.is_invalid() {
            return;
        }

        FillRect(dc, &client, HBRUSH(brush as *mut std::ffi::c_void));
        ReleaseDC(Some(hwnd), dc);
        let _ = GdiFlush();
    }
}
