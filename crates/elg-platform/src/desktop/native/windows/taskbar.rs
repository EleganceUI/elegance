//! The app's buttons on the taskbar: the bar of progress that a button shows (`ITaskbarList3`), and a badge, which
//! Windows shows as an icon over the button's (`SetOverlayIcon`), drawn here: a red disc with the text in white.
//!
//! Both are a window's: they are given to each of the app's windows that the taskbar shows, which are the visible
//! windows of this thread that have no owner.

use crate::desktop::ProgressState;
use elg_core::log_warning;
use std::cell::RefCell;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
    CreateFontW, DIB_RGB_COLORS, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, FW_BOLD, GdiFlush, GetDC, HDC, HGDIOBJ, ReleaseDC, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{
    ITaskbarList3, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED,
    TaskbarList,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, EnumThreadWindows, GW_OWNER, GetSystemMetrics, GetWindow,
    HICON, ICONINFO, IsWindowVisible, SM_CXSMICON,
};
use windows::core::{BOOL, PCWSTR, w};

/// The steps that a fraction of progress is given in.
const STEPS: u64 = 10_000;

/// The badge's colour, as Windows' own badges have it.
const BADGE_RED: [u8; 3] = [0xC4, 0x2B, 0x1C];

thread_local! {
    static TASKBAR: RefCell<Option<ITaskbarList3>> = const { RefCell::new(None) };
    /// The icon of the badge that the buttons show, destroyed when another takes its place.
    static BADGE: RefCell<Option<HICON>> = const { RefCell::new(None) };
}

/// The taskbar's interface, made the first time it is needed. Winit initialised COM on the thread of the windows.
fn taskbar() -> Option<ITaskbarList3> {
    TASKBAR.with(|cell| {
        let mut cell = cell.borrow_mut();

        if cell.is_none() {
            // SAFETY: a COM object of the system, made on the thread that uses it.
            let made: Option<ITaskbarList3> = unsafe {
                CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                    .ok()
                    .filter(|list: &ITaskbarList3| list.HrInit().is_ok())
            };

            if made.is_none() {
                log_warning("desktop: the taskbar can't be reached");
            }

            *cell = made;
        }

        cell.clone()
    })
}

/// The windows that the taskbar shows a button for.
fn app_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the list that `app_windows` gave, alive for the call.
        let found = unsafe { &mut *(found.0 as *mut Vec<HWND>) };

        // SAFETY: a window of this thread, as the system gives it.
        let shown =
            unsafe { IsWindowVisible(window).as_bool() && GetWindow(window, GW_OWNER).is_err() };

        if shown {
            found.push(window);
        }

        BOOL(1)
    }

    let mut found: Vec<HWND> = Vec::new();

    // SAFETY: the callback is given the list for as long as the call lasts.
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(collect),
            LPARAM(&mut found as *mut Vec<HWND> as isize),
        );
    }

    found
}

pub(super) fn set_progress(fraction: Option<f64>, state: ProgressState) {
    let Some(taskbar) = taskbar() else {
        return;
    };

    for window in app_windows() {
        // SAFETY: a live window of this thread, and the taskbar's interface.
        unsafe {
            let _ = match (fraction, state) {
                (_, ProgressState::Indeterminate) => {
                    taskbar.SetProgressState(window, TBPF_INDETERMINATE)
                }
                (None, _) => taskbar.SetProgressState(window, TBPF_NOPROGRESS),
                (Some(fraction), state) => {
                    let done = (fraction.clamp(0.0, 1.0) * STEPS as f64).round() as u64;
                    let flag = match state {
                        ProgressState::Paused => TBPF_PAUSED,
                        ProgressState::Error => TBPF_ERROR,
                        _ => TBPF_NORMAL,
                    };

                    let _ = taskbar.SetProgressValue(window, done, STEPS);

                    taskbar.SetProgressState(window, flag)
                }
            };
        }
    }
}

pub(super) fn set_badge(text: Option<String>) {
    let Some(taskbar) = taskbar() else {
        return;
    };
    let text: Option<String> = text
        .map(|text| text.trim().chars().take(2).collect())
        .filter(|text: &String| !text.is_empty());
    let icon = text.as_deref().and_then(badge_icon);
    let wide: Vec<u16> = text
        .unwrap_or_default()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    for window in app_windows() {
        // SAFETY: a live window of this thread; the icon and the text outlive the call, which copies the icon.
        unsafe {
            let _ = taskbar.SetOverlayIcon(window, icon.unwrap_or_default(), PCWSTR(wide.as_ptr()));
        }
    }

    let before = BADGE.with(|cell| cell.replace(icon));

    if let Some(before) = before {
        // SAFETY: an icon that this made, which no button shows any more.
        let _ = unsafe { DestroyIcon(before) };
    }
}

/// Releases the COM taskbar pointer and destroys any cached badge icon while COM is still active
/// on the UI thread (before winit tears down the event loop and calls `OleUninitialize`).
pub(super) fn end_session() {
    let _ = TASKBAR.try_with(|cell| {
        drop(cell.borrow_mut().take());
    });

    if let Ok(Some(before)) = BADGE.try_with(|cell| cell.borrow_mut().take()) {
        // SAFETY: an icon that this module created and owns.
        let _ = unsafe { DestroyIcon(before) };
    }
}

/// The icon of a badge: a red disc the size of a small icon, with `text` in white over it.
fn badge_icon(text: &str) -> Option<HICON> {
    // SAFETY: the metrics of the system.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64);
    let wide: Vec<u16> = text.encode_utf16().collect();

    // SAFETY: GDI objects made here and let go of here, the bitmap's bits written within its size.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let icon = if dc.is_invalid() {
            None
        } else {
            let icon = draw_badge(dc, size, wide);
            let _ = DeleteDC(dc);
            icon
        };

        ReleaseDC(None, screen);

        icon
    }
}

/// Draws the badge in a bitmap selected into `dc`, and makes the icon of it.
///
/// # Safety
///
/// `dc` is a memory device context of this thread.
unsafe fn draw_badge(dc: HDC, size: i32, mut text: Vec<u16>) -> Option<HICON> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            // From the top down.
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();

    // SAFETY: as the caller says.
    unsafe {
        let color = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let before = SelectObject(dc, HGDIOBJ(color.0));
        let side = size as usize;
        // Blue, green, red and alpha, premultiplied, from the top left corner.
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u8>(), side * side * 4);
        let coverage = disc_coverage(side);

        for (pixel, cover) in pixels.chunks_exact_mut(4).zip(&coverage) {
            let [red, green, blue] = BADGE_RED;

            pixel.copy_from_slice(&[blue, green, red, 255].map(|c| (f32::from(c) * cover) as u8));
        }

        let font = CreateFontW(
            -(size * 3 / 4),
            0,
            0,
            0,
            FW_BOLD.0 as i32,
            0,
            0,
            0,
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            0,
            w!("Segoe UI"),
        );
        let old_font = SelectObject(dc, HGDIOBJ(font.0));
        let mut area = RECT {
            left: 0,
            top: 0,
            right: size,
            bottom: size,
        };

        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        DrawTextW(
            dc,
            &mut text,
            &mut area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let _ = GdiFlush();

        // GDI draws text with no alpha: the disc's is put back, and no colour is more than it.
        for (pixel, cover) in pixels.chunks_exact_mut(4).zip(&coverage) {
            let alpha = (255.0 * cover) as u8;

            pixel[3] = alpha;
            pixel[..3].iter_mut().for_each(|c| *c = (*c).min(alpha));
        }

        SelectObject(dc, old_font);
        let _ = DeleteObject(HGDIOBJ(font.0));
        SelectObject(dc, before);

        // The mask is not used where the colour has alpha, but an icon has to have one.
        let mask = CreateBitmap(size, size, 1, 1, None);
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

/// How much of each pixel of a square `side` pixels wide the disc in it covers, from 0 to 1, row by row.
fn disc_coverage(side: usize) -> Vec<f32> {
    let radius = side as f32 / 2.0;

    (0..side * side)
        .map(|index| {
            let x = (index % side) as f32 + 0.5 - radius;
            let y = (index / side) as f32 + 0.5 - radius;
            let distance = (x * x + y * y).sqrt();

            (radius - distance + 0.5).clamp(0.0, 1.0)
        })
        .collect()
}
