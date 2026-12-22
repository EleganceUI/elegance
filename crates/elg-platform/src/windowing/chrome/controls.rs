//! The controls of a window that the window system draws over its content: on macOS the traffic
//! lights, when the content covers the title bar. They can be asked to be somewhere else than where
//! the system puts them, and where they are can be asked, for views to leave room for them.
//!
//! Nothing else draws its controls over the content, so there is nothing to do elsewhere.

pub use imp::{SystemControls, double_click};

#[cfg(target_os = "macos")]
mod imp {
    use crate::controls::{
        DoubleClick, bar_height, button_origins_x, controls_frame, double_click_for,
    };
    use block2::RcBlock;
    use elg_geometry::Rect;
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2_app_kit::{
        NSButton, NSView, NSViewFrameDidChangeNotification, NSWindow, NSWindowButton,
        NSWindowDidExitFullScreenNotification, NSWindowDidResizeNotification, NSWindowStyleMask,
    };
    use objc2_foundation::{
        NSNotification, NSNotificationCenter, NSNotificationName, NSObjectProtocol,
        NSOperationQueue, NSPoint, NSRect, NSString, NSUserDefaults, ns_string,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::cell::Cell;
    use std::ptr::NonNull;
    use std::rc::Rc;

    /// What a double press on the title bar does, by System Settings > Desktop & Dock > "Double-click a
    /// window's title bar to".
    pub fn double_click() -> DoubleClick {
        let defaults = NSUserDefaults::standardUserDefaults();
        let setting: Option<Retained<NSString>> =
            defaults.stringForKey(ns_string!("AppleActionOnDoubleClick"));

        double_click_for(setting.map(|setting| setting.to_string()).as_deref())
    }

    /// What the observers of AppKit's notifications share with the window that keeps them.
    struct Shared {
        window: Retained<NSWindow>,
        /// `(x, y)` in points from the top left corner of the content, if the system's place is not
        /// the one asked for.
        position: Option<(f32, f32)>,
        /// How far AppKit puts the left edge of a button from that of the one before, as it laid
        /// them out before anything was moved.
        spacing: Cell<f32>,
        /// Moving the buttons changes their frames, which is what is observed: it is not placed again
        /// for that.
        placing: Cell<bool>,
        /// A placement waits for AppKit's layout pass to finish.
        pending: Cell<bool>,
    }

    /// The traffic lights of one window, which are kept where they were asked to go.
    pub struct SystemControls {
        shared: Rc<Shared>,
        /// Dropped (removed from the notification center) with this.
        observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    }

    impl SystemControls {
        /// The controls of `window`, which is the one that AppKit made for the winit window. None
        /// where its handle is not an AppKit one, or this is not the main thread, which AppKit's
        /// objects belong to.
        pub fn new(window: &winit::window::Window, position: Option<(f32, f32)>) -> Option<Self> {
            MainThreadMarker::new()?;

            let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            // SAFETY: winit's handle names a view of this window that it keeps alive, and this is the
            // main thread, so it is retained for as long as this keeps it.
            let view: Retained<NSView> =
                unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }?;
            let shared = Rc::new(Shared {
                window: view.window()?,
                position,
                spacing: Cell::new(0.0),
                placing: Cell::new(false),
                pending: Cell::new(false),
            });

            shared.spacing.set(shared.read_spacing());

            let mut controls = Self {
                shared,
                observers: Vec::new(),
            };

            controls.observe_all();
            controls.shared.place();

            Some(controls)
        }

        /// Puts the buttons where they were asked to be, if they are not.
        pub fn place(&self) {
            self.shared.place();
        }

        /// Where the buttons are, in points from the top left corner of the content; empty in
        /// fullscreen.
        pub fn frame(&self) -> Rect {
            self.shared.frame()
        }

        /// AppKit lays the title bar out again on its own (the window is shown, its key state changes,
        /// it is resized): it moves the buttons, or resizes the container that holds them. Each of
        /// those is told, and the buttons are put back.
        fn observe_all(&mut self) {
            // SAFETY: the statics are the names of notifications, which AppKit defines.
            let (resized, frame_changed, left) = unsafe {
                (
                    NSWindowDidResizeNotification,
                    NSViewFrameDidChangeNotification,
                    NSWindowDidExitFullScreenNotification,
                )
            };
            let shared = self.shared.clone();
            let window: &AnyObject = shared.window.as_ref();

            self.observe(resized, window, |shared| shared.place_after_layout());
            self.observe(left, window, |shared| shared.place_after_layout());

            let buttons = shared.buttons();
            // SAFETY: only the parent views are read, on the main thread, from views that are alive.
            let container = buttons
                .first()
                .and_then(|first| unsafe { first.superview().and_then(|bar| bar.superview()) });

            for button in &buttons {
                self.observe(frame_changed, button.as_ref(), |shared| {
                    shared.place_after_layout()
                });
            }

            if let Some(container) = container {
                self.observe(frame_changed, container.as_ref(), |shared| {
                    shared.place_after_layout()
                });
            }
        }

        fn observe(
            &mut self,
            name: &NSNotificationName,
            object: &AnyObject,
            then: impl Fn(&Rc<Shared>) + 'static,
        ) {
            let weak = Rc::downgrade(&self.shared);
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                // AppKit tells of its views and windows from the main thread; anything else is not
                // looked at, as the state here is not safe to touch from another.
                if MainThreadMarker::new().is_none() {
                    return;
                }

                if let Some(shared) = weak.upgrade() {
                    then(&shared);
                }
            });
            // SAFETY: the block is not `Send`, which AppKit asks of one that may run on another thread.
            // It is made on the main thread, and with no queue it runs on the thread that posts: the
            // main thread, for the notifications of views and windows, and it does nothing on another.
            // It is removed on the main thread when `SystemControls` is dropped.
            let observer = unsafe {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(name),
                    Some(object),
                    None,
                    &block,
                )
            };

            self.observers.push(observer);
        }
    }

    impl Drop for SystemControls {
        fn drop(&mut self) {
            let center = NSNotificationCenter::defaultCenter();

            for observer in self.observers.drain(..) {
                // SAFETY: the observer is the one that was added, and is removed once.
                unsafe { center.removeObserver(observer.as_ref()) };
            }
        }
    }

    impl Shared {
        /// The close, minimize and zoom buttons that there are.
        fn buttons(&self) -> Vec<Retained<NSButton>> {
            [
                NSWindowButton::CloseButton,
                NSWindowButton::MiniaturizeButton,
                NSWindowButton::ZoomButton,
            ]
            .into_iter()
            .filter_map(|kind| self.window.standardWindowButton(kind))
            .collect()
        }

        /// Whether the window is fullscreen, as AppKit says in its style mask: it has no title bar
        /// then, and so no place for the buttons.
        fn in_fullscreen(&self) -> bool {
            self.window
                .styleMask()
                .contains(NSWindowStyleMask::FullScreen)
        }

        fn read_spacing(&self) -> f32 {
            let buttons = self.buttons();

            match buttons.as_slice() {
                [first, second, ..] => (second.frame().origin.x - first.frame().origin.x) as f32,
                _ => 0.0,
            }
        }

        /// The notifications come in the middle of AppKit's layout, which may move the other buttons
        /// afterwards: they are placed now (so that no frame is drawn with them elsewhere), and
        /// again once the layout is done.
        fn place_after_layout(self: &Rc<Self>) {
            self.place();

            if self.pending.replace(true) {
                return;
            }

            let weak = Rc::downgrade(self);
            let block = RcBlock::new(move || {
                if let Some(shared) = weak.upgrade() {
                    shared.pending.set(false);
                    shared.place();
                }
            });

            // SAFETY: the block is not `Send`, which the queue asks of it; the main queue runs it on the
            // main thread, which is where it was made, and it only reaches state that belongs there.
            unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&block) };
        }

        /// Puts the buttons where they were asked to be, if they were, and the bar that holds them
        /// as tall as they need. Does nothing in fullscreen, where the system has no bar, and does not
        /// move what is where it should be.
        fn place(&self) {
            let Some((x, y)) = self.position else {
                return;
            };

            if self.placing.get() || self.in_fullscreen() {
                return;
            }

            let buttons = self.buttons();
            let Some(first) = buttons.first() else {
                return;
            };
            // The buttons are in the title bar view, which is inside its container: that grows so
            // that they fit where they go.
            // SAFETY: only the parent views are read, on the main thread, from views that are alive.
            let container = unsafe { first.superview().and_then(|bar| bar.superview()) };
            let Some(container) = container else {
                return;
            };
            let height = f64::from(bar_height(first.frame().size.height as f32, y));
            let mut frame = container.frame();

            frame.size.height = height;
            frame.origin.y = self.window.frame().size.height - height;

            self.placing.set(true);

            if !same_rect(frame, container.frame()) {
                container.setFrame(frame);
            }

            let lefts = button_origins_x(x, self.spacing.get(), buttons.len());

            for (button, left) in buttons.iter().zip(lefts) {
                let origin = NSPoint::new(f64::from(left), f64::from(y));

                if button.frame().origin != origin {
                    button.setFrameOrigin(origin);
                }
            }

            self.placing.set(false);
        }

        fn frame(&self) -> Rect {
            if self.in_fullscreen() {
                return Rect::default();
            }

            let Some(content) = self.window.contentView() else {
                return Rect::default();
            };
            let rects: Vec<(f32, f32, f32, f32)> = self
                .buttons()
                .iter()
                .filter(|button| !button.isHidden())
                .map(|button| {
                    let rect = button.convertRect_toView(button.bounds(), None);

                    (
                        rect.origin.x as f32,
                        rect.origin.y as f32,
                        rect.size.width as f32,
                        rect.size.height as f32,
                    )
                })
                .collect();

            controls_frame(&rects, content.frame().size.height as f32)
        }
    }

    fn same_rect(a: NSRect, b: NSRect) -> bool {
        a.origin == b.origin && a.size == b.size
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use crate::controls::DoubleClick;
    use elg_geometry::Rect;

    /// There is no setting here: a double press maximizes.
    pub fn double_click() -> DoubleClick {
        DoubleClick::Maximize
    }

    /// Nothing draws its controls over the content here.
    pub struct SystemControls;

    impl SystemControls {
        pub fn new(_window: &winit::window::Window, _position: Option<(f32, f32)>) -> Option<Self> {
            None
        }

        pub fn place(&self) {}

        pub fn frame(&self) -> Rect {
            Rect::default()
        }
    }
}
