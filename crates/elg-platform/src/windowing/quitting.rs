//! Being asked before macOS ends the program: Quit in the Dock, another program that ends this one, or the user who logs
//! out. AppKit asks its delegate with `applicationShouldTerminate:`. The delegate is winit's, which does not answer, so
//! the method is added to its class.

use crate::QuitQuery;
use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use std::cell::RefCell;

thread_local! {
    /// What is asked. The delegate belongs to the main thread, which is the one that sets it.
    static MAY_QUIT: RefCell<Option<QuitQuery>> = const { RefCell::new(None) };
}

/// The method as the runtime calls it.
type ShouldTerminate =
    extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> NSApplicationTerminateReply;

/// Has AppKit ask `may_quit`, or nobody with none. Not on the main thread, which AppKit's delegate belongs to, nothing
/// is done.
pub(super) fn ask(may_quit: Option<QuitQuery>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let asks = may_quit.is_some();
    // What was asked before is dropped once the slot is free again.
    let _before = MAY_QUIT.replace(may_quit);

    if !asks {
        return;
    }

    let Some(delegate) = NSApplication::sharedApplication(mtm).delegate() else {
        return;
    };
    let class: &AnyClass = AnyObject::class((*delegate).as_ref());

    // SAFETY: the function has the signature of the method, which the encoding says: an `NSUInteger` for the object, the
    // selector and an object. Where the class has the method already, which it does the second time, it is not replaced.
    unsafe {
        let _ = class_addMethod(
            class as *const AnyClass as *mut AnyClass,
            sel!(applicationShouldTerminate:),
            std::mem::transmute::<ShouldTerminate, Imp>(should_terminate),
            c"Q@:@".as_ptr(),
        );
    }
}

extern "C-unwind" fn should_terminate(
    _delegate: *mut AnyObject,
    _selector: Sel,
    _app: *mut AnyObject,
) -> NSApplicationTerminateReply {
    let may_quit = MAY_QUIT.with(|slot| slot.borrow().clone());

    if may_quit.is_none_or(|may_quit| may_quit()) {
        NSApplicationTerminateReply::TerminateNow
    } else {
        NSApplicationTerminateReply::TerminateCancel
    }
}
