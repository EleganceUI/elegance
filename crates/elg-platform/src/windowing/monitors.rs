//! Converting winit `MonitorHandle`s into [`MonitorInfo`] with OS work areas where available.

use crate::MonitorInfo;
use elg_geometry::Rect;
use winit::monitor::MonitorHandle;

/// Builds a [`MonitorInfo`] for `monitor`, marking it primary if it matches `primary`.
pub(super) fn from_winit(monitor: &MonitorHandle, primary: Option<&MonitorHandle>) -> MonitorInfo {
    let raw_scale = monitor.scale_factor();
    let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
        raw_scale
    } else {
        1.0
    };
    let pos = monitor.position();
    let size = monitor.size();
    let bounds = Rect::new(
        (f64::from(pos.x) / scale) as f32,
        (f64::from(pos.y) / scale) as f32,
        (f64::from(size.width) / scale) as f32,
        (f64::from(size.height) / scale) as f32,
    );
    let work_area = work_area_of(monitor, scale).unwrap_or(bounds);

    MonitorInfo {
        name: monitor.name(),
        bounds,
        work_area,
        scale_factor: scale as f32,
        refresh_rate_millihertz: monitor.refresh_rate_millihertz(),
        is_primary: primary.is_some_and(|p| p == monitor),
    }
}

#[cfg(windows)]
fn work_area_of(monitor: &MonitorHandle, scale: f64) -> Option<Rect> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
    use winit::platform::windows::MonitorHandleExtWindows;

    let hmonitor = HMONITOR(monitor.hmonitor() as *mut core::ffi::c_void);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };

    // SAFETY: `hmonitor` came from winit's `MonitorHandle`; `info` is initialized with `cbSize`.
    if !unsafe { GetMonitorInfoW(hmonitor, &mut info) }.as_bool() {
        return None;
    }

    let work = info.rcWork;

    Some(Rect::new(
        (f64::from(work.left) / scale) as f32,
        (f64::from(work.top) / scale) as f32,
        (f64::from(work.right - work.left) / scale) as f32,
        (f64::from(work.bottom - work.top) / scale) as f32,
    ))
}

#[cfg(target_os = "macos")]
fn work_area_of(monitor: &MonitorHandle, _scale: f64) -> Option<Rect> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSScreen;
    use winit::platform::macos::MonitorHandleExtMacOS;

    let mtm = MainThreadMarker::new()?;
    let ptr = monitor.ns_screen()?;

    if ptr.is_null() {
        return None;
    }

    // SAFETY: `ns_screen()` returns a live `NSScreen` pointer on the main thread.
    let screen: &NSScreen = unsafe { &*(ptr as *const NSScreen) };
    let screens = NSScreen::screens(mtm);
    let primary_height = screens
        .iter()
        .next()
        .map(|s| s.frame().size.height)
        .unwrap_or_else(|| screen.frame().size.height);
    let visible = screen.visibleFrame();

    // AppKit uses bottom-left origin on the primary screen; convert to top-left desktop points.
    Some(Rect::new(
        visible.origin.x as f32,
        (primary_height - (visible.origin.y + visible.size.height)) as f32,
        visible.size.width as f32,
        visible.size.height as f32,
    ))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn work_area_of(_monitor: &MonitorHandle, _scale: f64) -> Option<Rect> {
    None
}
