//! The ticks of the display on macOS: a CVDisplayLink, which calls back on a thread of its own at each refresh of the
//! display that it follows. It is made for the displays that are active and follows the main one, whose refresh is
//! the one that windows on several displays of different rates are paced by.
//!
//! The few calls of CoreVideo that are used are declared here; the framework is the system's.

use super::Tick;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

/// A `CVDisplayLinkRef`.
type Link = *mut c_void;

/// A `CVDisplayLinkOutputCallback`. The times that it is given (`CVTimeStamp`) are not read.
type Callback = unsafe extern "C" fn(
    link: Link,
    now: *const c_void,
    output_time: *const c_void,
    flags_in: u64,
    flags_out: *mut u64,
    context: *mut c_void,
) -> i32;

/// `kCVReturnSuccess`.
const SUCCESS: i32 = 0;

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVDisplayLinkCreateWithActiveCGDisplays(link: *mut Link) -> i32;
    fn CVDisplayLinkSetOutputCallback(
        link: Link,
        callback: Option<Callback>,
        context: *mut c_void,
    ) -> i32;
    fn CVDisplayLinkStart(link: Link) -> i32;
    fn CVDisplayLinkStop(link: Link) -> i32;
    fn CVDisplayLinkRelease(link: Link);
}

/// A display link and what it calls.
pub(super) struct Source {
    link: Link,
}

/// What the link calls at each refresh, with the tick that the source was made with as its context.
unsafe extern "C" fn on_refresh(
    _link: Link,
    _now: *const c_void,
    _output_time: *const c_void,
    _flags_in: u64,
    _flags_out: *mut u64,
    context: *mut c_void,
) -> i32 {
    // SAFETY: the context is the tick that `Source::new` leaked for the link, which is never freed.
    let tick = unsafe { &*context.cast::<Tick>() };

    // Nothing unwinds into CoreVideo.
    let _ = catch_unwind(AssertUnwindSafe(tick));

    SUCCESS
}

impl Source {
    /// A link that calls `tick` at each refresh while it runs; none where the system does not make one (no display
    /// is active).
    pub(super) fn new(tick: Tick) -> Option<Self> {
        let mut link: Link = null_mut();

        // SAFETY: the out pointer is to a local that the call fills.
        let made = unsafe { CVDisplayLinkCreateWithActiveCGDisplays(&mut link) };

        if made != SUCCESS || link.is_null() {
            return None;
        }

        // The link may call it on its thread for as long as it lives, and a call may still be running when it is
        // stopped: the tick is leaked, once for the process, and not freed under it.
        let context = Box::into_raw(Box::new(tick));

        // SAFETY: the link was made above, and the context lives for as long as the process.
        let set = unsafe { CVDisplayLinkSetOutputCallback(link, Some(on_refresh), context.cast()) };

        if set != SUCCESS {
            // SAFETY: the link was made above and is not used again.
            unsafe { CVDisplayLinkRelease(link) };

            return None;
        }

        Some(Self { link })
    }

    pub(super) fn start(&self) {
        // SAFETY: the link lives as long as this.
        unsafe { CVDisplayLinkStart(self.link) };
    }

    pub(super) fn stop(&self) {
        // SAFETY: the link lives as long as this.
        unsafe { CVDisplayLinkStop(self.link) };
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: the link was made by `new` and is not used after this.
        unsafe {
            CVDisplayLinkStop(self.link);
            CVDisplayLinkRelease(self.link);
        }
    }
}

pub(super) fn source(tick: Tick) -> Option<Source> {
    Source::new(tick)
}
