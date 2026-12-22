//! Whether the person is resizing a window by hand, while the window system runs a loop of its own for it and changes
//! the window at every move of the pointer: while it lasts, the frames of the window are shown in step with its size
//! (`Window::frames_in_step`).
//!
//! - macOS: AppKit's live resize, told by the notifications of the window. The loop of the program still turns in it.
//! - Windows: the modal loop of a move or a resize (`WM_ENTERSIZEMOVE` to `WM_EXITSIZEMOVE`), which winit keeps and
//!   says (an `(Elegance)` change of `eleganceui-winit`). The loop of the program does not turn in it: what winit
//!   delivers comes from inside Windows' loop, and the platform runs the program's turns from there
//!   (`in_modal_loop`).
//! - X11: the window manager asks the window to say when it has drawn the size it is given (`_NET_WM_SYNC_REQUEST`,
//!   which winit keeps and gives back as an `(Elegance)` change of `eleganceui-winit`), and waits for it before it
//!   gives the next. While a request waits, the frame of the new size is shown in step with it, and the request is
//!   answered once it is (`answer_sync_request`).

pub(in crate::windowing) use imp::{LiveResize, commit_shown};

/// Whether the window manager waits to be told that the new size of `window` is drawn (X11's sync request).
pub(in crate::windowing) fn sync_requested(window: &winit::window::Window) -> bool {
    #[cfg(target_os = "linux")]
    {
        use winit::platform::x11::WindowExtX11;

        window.sync_request_pending()
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = window;

        false
    }
}

/// Tells the window manager that the size of `window` that it asked for is drawn, where it waits for that.
pub(in crate::windowing) fn answer_sync_request(window: &winit::window::Window) {
    #[cfg(target_os = "linux")]
    {
        use winit::platform::x11::WindowExtX11;

        window.ack_sync_request();
    }

    #[cfg(not(target_os = "linux"))]
    let _ = window;
}

/// Whether the window system runs a loop of its own for `window` now (a move or a resize by hand) in which the loop of
/// the program does not turn, so that the platform has to run its turns from inside it.
pub(in crate::windowing) fn in_modal_loop(window: &winit::window::Window) -> bool {
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowExtWindows;

        window.is_in_size_move()
    }

    #[cfg(not(windows))]
    {
        let _ = window;

        false
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{
        NSView, NSWindowDidEndLiveResizeNotification, NSWindowWillStartLiveResizeNotification,
    };
    use objc2_foundation::{
        NSNotification, NSNotificationCenter, NSNotificationName, NSObjectProtocol,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::cell::Cell;
    use std::ptr::NonNull;
    use std::rc::Rc;

    /// The live resizes of one window, for as long as this is kept.
    pub(in crate::windowing) struct LiveResize {
        active: Rc<Cell<bool>>,
        observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    }

    impl LiveResize {
        /// Follows the live resizes of `window`, calling `changed` on the main thread with true as one begins and
        /// false as it ends. None where the window is not AppKit's, or this is not the main thread.
        pub(in crate::windowing) fn new(
            window: &winit::window::Window,
            changed: impl Fn(bool) + 'static,
        ) -> Option<Self> {
            MainThreadMarker::new()?;

            let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            // SAFETY: winit's handle names a view of this window that it keeps alive, and this is the main thread.
            let view: Retained<NSView> =
                unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }?;
            let window = view.window()?;
            let active = Rc::new(Cell::new(false));
            let changed: Rc<dyn Fn(bool)> = Rc::new(changed);
            // SAFETY: the statics are the names of notifications, which AppKit defines.
            let (begins, ends) = unsafe {
                (
                    NSWindowWillStartLiveResizeNotification,
                    NSWindowDidEndLiveResizeNotification,
                )
            };

            let observers = [(begins, true), (ends, false)]
                .into_iter()
                .map(|(name, now)| observe(name, &window, &active, &changed, now))
                .collect();

            Some(Self { active, observers })
        }

        /// Whether a live resize of the window is going on.
        pub(in crate::windowing) fn active(&self) -> bool {
            self.active.get()
        }
    }

    fn observe(
        name: &NSNotificationName,
        window: &objc2_app_kit::NSWindow,
        active: &Rc<Cell<bool>>,
        changed: &Rc<dyn Fn(bool)>,
        now: bool,
    ) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
        let active = Rc::downgrade(active);
        let changed = changed.clone();
        let block = RcBlock::new(move |_: NonNull<NSNotification>| {
            // AppKit tells of its windows from the main thread; anything else is not looked at.
            if MainThreadMarker::new().is_none() {
                return;
            }

            if let Some(active) = active.upgrade()
                && active.replace(now) != now
            {
                changed(now);
            }
        });

        // SAFETY: the block is not `Send`, which AppKit asks of one that may run on another thread. It is made on the
        // main thread, and with no queue it runs on the thread that posts: the main thread, for the notifications of
        // windows, and it does nothing on another. It is removed on the main thread when `LiveResize` is dropped.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(name),
                Some(window.as_ref()),
                None,
                &block,
            )
        }
    }

    /// Commits the transaction of Core Animation that this thread has open (`[CATransaction flush]`): the images of
    /// the windows presented in it are shown with the windows as they are now.
    pub(in crate::windowing) fn commit_shown() {
        use objc2::msg_send;
        use objc2::runtime::AnyClass;

        if MainThreadMarker::new().is_none() {
            return;
        }

        // QuartzCore is linked for the layers of the windows' surfaces.
        if let Some(class) = AnyClass::get(c"CATransaction") {
            // SAFETY: `+[CATransaction flush]` takes nothing and returns nothing.
            unsafe {
                let _: () = msg_send![class, flush];
            }
        }
    }

    impl Drop for LiveResize {
        fn drop(&mut self) {
            let center = NSNotificationCenter::defaultCenter();

            for observer in self.observers.drain(..) {
                // SAFETY: the observer is the one that was added, and is removed once.
                unsafe { center.removeObserver(observer.as_ref()) };
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    /// No live resize is told on this system yet.
    pub(in crate::windowing) struct LiveResize;

    impl LiveResize {
        pub(in crate::windowing) fn new(
            _window: &winit::window::Window,
            _changed: impl Fn(bool) + 'static,
        ) -> Option<Self> {
            None
        }

        pub(in crate::windowing) fn active(&self) -> bool {
            false
        }
    }

    /// Nothing is held back for the end of the loop's turn on this system.
    pub(in crate::windowing) fn commit_shown() {}
}
