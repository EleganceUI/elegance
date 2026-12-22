//! Popups on macOS. winit's windows can always become the key window, so a click in a popup would take the keyboard
//! from its parent (and the look of an active window, and its focus). The class of winit's windows has its answers
//! to `canBecomeKeyWindow` and `canBecomeMainWindow` replaced, once, by ones that say no for a popup and give winit's
//! for any other window: a popup cannot be given a class of its own, as AppKit stopped (in its dynamic properties)
//! on a window whose class was changed after it was made. A popup is made a child window of its parent as it is shown
//! and not as it is made: a child window is ordered in with its parent, and a popup is hidden until its first frame is
//! drawn. AppKit takes it from its parent again when it is ordered out.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{msg_send, sel};
use objc2_app_kit::{NSView, NSWindow, NSWindowOrderingMode};
use objc2_foundation::NSRect;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::window::{Window, WindowAttributes};

pub(super) fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    attributes.with_has_shadow(false)
}

/// The NSWindow of a window of winit.
fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: the view of a window of this thread, which is alive while the window is.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };

    view.window()
}

pub(super) struct Popup {
    window: Option<Retained<NSWindow>>,
    parent: Option<Retained<NSWindow>>,
}

impl Popup {
    pub(super) fn made(window: &Window, parent: &Window) -> Self {
        let made = ns_window(window);

        if let Some(made) = &made {
            never_key(made);
        }

        Self {
            window: made,
            parent: ns_window(parent),
        }
    }

    pub(super) fn shown(&self) {
        if let (Some(window), Some(parent)) = (&self.window, &self.parent) {
            // SAFETY: two windows of this thread; the parent was made before the popup, so it is none of the popup's
            // children and there is no cycle.
            unsafe { parent.addChildWindow_ordered(window, NSWindowOrderingMode::Above) };
        }
    }
}

/// The popups, by the address of their NSWindow.
static POPUPS: Mutex<Option<HashSet<usize>>> = Mutex::new(None);

/// What a window answers to `canBecomeKeyWindow` and `canBecomeMainWindow`, as an IMP of the runtime has it.
type Answer = unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool;

/// winit's answers, which windows that are not popups give: to key, and to main.
static WINIT_ANSWERS: OnceLock<Option<(Imp, Imp)>> = OnceLock::new();

fn is_popup(window: *mut AnyObject) -> bool {
    POPUPS.lock().is_ok_and(|popups| {
        popups
            .as_ref()
            .is_some_and(|popups| popups.contains(&(window as usize)))
    })
}

/// The answer of a popup, no, or else winit's.
fn answer(window: *mut AnyObject, selector: Sel, winit: impl FnOnce(&(Imp, Imp)) -> Imp) -> Bool {
    if is_popup(window) {
        return Bool::NO;
    }

    match WINIT_ANSWERS.get().copied().flatten() {
        Some(answers) => {
            // SAFETY: the implementation that the class had for this selector, which has this signature.
            let winit: Answer = unsafe { std::mem::transmute::<Imp, Answer>(winit(&answers)) };

            // SAFETY: the method as the runtime would have called it.
            unsafe { winit(window, selector) }
        }
        None => Bool::YES,
    }
}

extern "C-unwind" fn can_become_key(window: *mut AnyObject, selector: Sel) -> Bool {
    answer(window, selector, |answers| answers.0)
}

extern "C-unwind" fn can_become_main(window: *mut AnyObject, selector: Sel) -> Bool {
    answer(window, selector, |answers| answers.1)
}

/// Reads a class's current method implementation and type encoding for `selector` (including
/// inherited implementations).
unsafe fn method_info(class: &AnyClass, selector: Sel) -> Option<(Imp, *const std::ffi::c_char)> {
    // SAFETY: `class` is a valid ObjC class.
    unsafe {
        let method = objc2::ffi::class_getInstanceMethod(class, selector);

        if method.is_null() {
            return None;
        }

        let imp = objc2::ffi::method_getImplementation(method)?;
        let types = objc2::ffi::method_getTypeEncoding(method);

        Some((imp, types))
    }
}

/// Makes `window` a popup, which cannot become the key or the main window.
fn never_key(window: &NSWindow) {
    WINIT_ANSWERS.get_or_init(|| {
        let class: &AnyClass = AnyObject::class(window);

        // SAFETY: both selectors' methods take the window and the selector and give a BOOL, as the
        // answers do. Read BOTH existing implementations (including inherited ones, for which
        // `class_replaceMethod` returns `None`) before modifying the class so neither selector is
        // left half-swizzled.
        unsafe {
            let (key_imp, key_types) = method_info(class, sel!(canBecomeKeyWindow))?;
            let (main_imp, main_types) = method_info(class, sel!(canBecomeMainWindow))?;

            let _ = objc2::ffi::class_replaceMethod(
                class as *const AnyClass as *mut AnyClass,
                sel!(canBecomeKeyWindow),
                std::mem::transmute::<Answer, Imp>(can_become_key),
                key_types,
            );
            let _ = objc2::ffi::class_replaceMethod(
                class as *const AnyClass as *mut AnyClass,
                sel!(canBecomeMainWindow),
                std::mem::transmute::<Answer, Imp>(can_become_main),
                main_types,
            );

            Some((key_imp, main_imp))
        }
    });

    if let Ok(mut popups) = POPUPS.lock() {
        popups
            .get_or_insert_with(HashSet::new)
            .insert(window as *const NSWindow as usize);
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        let Some(window) = &self.window else {
            return;
        };

        if let Ok(mut popups) = POPUPS.lock()
            && let Some(popups) = popups.as_mut()
        {
            popups.remove(&(&**window as *const NSWindow as usize));
        }
    }
}

pub(super) fn work_area(window: &Window) -> Option<(f32, f32, f32, f32)> {
    let window = ns_window(window)?;
    let screen = window.screen()?;
    let visible = screen.visibleFrame();
    // SAFETY: a property of a window of this thread.
    let content: NSRect = unsafe { msg_send![&*window, contentLayoutRect] };
    let frame = window.frame();
    // The content's top left on the screen. AppKit's points go up from the bottom of the screen; the window's go down.
    let left = frame.origin.x + content.origin.x;
    let top = frame.origin.y + content.origin.y + content.size.height;

    Some((
        (visible.origin.x - left) as f32,
        (top - (visible.origin.y + visible.size.height)) as f32,
        visible.size.width as f32,
        visible.size.height as f32,
    ))
}
