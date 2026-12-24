//! How the content of a window moves it: where the app says so (`Window::request_drag_move`), and nowhere else.
//!
//! On macOS there is more to it than asking for the move:
//!
//! - A title bar moves its window even where it cannot be seen, over content that goes under it: a press on what is
//!   drawn there, a button as well, would move the window as soon as the pointer does. AppKit asks the view that is
//!   there whether it may (`mouseDownCanMoveWindow`), and one that is not opaque says yes, so winit's says no.
//!   (`NSWindow::setMovable(false)` would do as much, but AppKit does not tile such a window either: what is in
//!   Window > Move & Resize is then disabled.)
//! - AppKit wants the press that a move begins with. winit gives it the event that AppKit is at, which can be a later
//!   one by the time the app has heard of the press. So the press is kept while the button is held.
//! - macOS 27 can refuse the moves that programs ask for, and does not tell them: "Window move completed without
//!   beginning" is all there is, in the log. The window follows the pointer from here then. It is not tiled at the
//!   edges of the screen that way, so macOS is always asked first.
//!
//! Nowhere else is there a title bar over the content, and winit begins a move at any time while a button is held.

pub use imp::{begin, prepare};

#[cfg(target_os = "macos")]
mod imp {
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::{MainThreadMarker, Message, sel};
    use objc2_app_kit::{
        NSEvent, NSEventMask, NSEventType, NSScreen, NSView, NSWindow, NSWindowStyleMask,
        NSWindowWillMoveNotification,
    };
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSPoint, NSRect};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::cell::RefCell;
    use std::ptr::NonNull;
    use std::sync::Once;
    use winit::window::Window;

    /// How long after the press, in seconds, and how far from it, in points, a drag has to be for macOS to have
    /// begun the move if it is going to. It begins one some 12 points into the drag.
    const BEGUN_AFTER: f64 = 0.1;
    const BEGUN_WITHIN: f64 = 16.0;

    thread_local! {
        /// The press of the left button, while it is held. Events are the main thread's.
        static PRESS: RefCell<Option<Press>> = const { RefCell::new(None) };
    }

    struct Press {
        event: Retained<NSEvent>,
        window: Retained<NSWindow>,
        /// Where on the screens the pointer was, and the window.
        pointer: NSPoint,
        origin: NSPoint,
        mover: Mover,
    }

    /// Who moves the window of a press.
    #[derive(Clone, Copy, PartialEq)]
    enum Mover {
        /// Nobody: the app has not asked for it.
        Nobody,
        /// macOS was asked, and has not begun.
        Asked,
        System,
        /// macOS did not begin: the window is put where the pointer is.
        Here,
    }

    /// Makes `window` one that `begin` moves, and that nothing else moves by what is in it.
    pub fn prepare(window: &Window) {
        static ONCE: Once = Once::new();

        if let Some(view) = view_of(window) {
            // All windows of winit have views of one class.
            ONCE.call_once(|| {
                never_moves(AnyObject::class(&view));
                watch();
            });
        }
    }

    /// Moves `window` with the pointer until the button that is held is let go. Nothing happens if none is.
    pub fn begin(window: &Window) {
        let Some(window) = view_of(window).and_then(|view| view.window()) else {
            return;
        };
        let event = PRESS.with_borrow_mut(|press| {
            let press = press.as_mut().filter(|press| {
                press.mover == Mover::Nobody
                    && press.window == window
                    && window.isMovable()
                    && !window.styleMask().contains(NSWindowStyleMask::FullScreen)
            })?;

            press.mover = Mover::Asked;

            Some(press.event.clone())
        });

        // Not with the press borrowed: AppKit may tell of the move from in here.
        if let Some(event) = event {
            window.performWindowDragWithEvent(&event);
        }
    }

    fn view_of(window: &Window) -> Option<Retained<NSView>> {
        MainThreadMarker::new()?;

        let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };

        // SAFETY: winit's handle names a view of this window that it keeps alive, and this is the main thread.
        unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }
    }

    /// Has the views of `class`, which leaves the answer to NSView, say that a press on them moves no window.
    fn never_moves(class: &AnyClass) {
        type Answer = extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool;

        extern "C-unwind" fn no(_: *mut AnyObject, _: Sel) -> Bool {
            Bool::NO
        }

        let selector = sel!(mouseDownCanMoveWindow);

        // SAFETY: the method that the class has from NSView takes the view and the selector and gives a BOOL, as
        // this one does, so its types are the ones of both.
        unsafe {
            let inherited = objc2::ffi::class_getInstanceMethod(class, selector);

            if !inherited.is_null() {
                objc2::ffi::class_addMethod(
                    class as *const AnyClass as *mut AnyClass,
                    selector,
                    std::mem::transmute::<Answer, Imp>(no),
                    objc2::ffi::method_getTypeEncoding(inherited),
                );
            }
        }
    }

    /// Looks at what the left button does on its way to the windows of the program, and at the moves that macOS
    /// begins. Both are the program's, not one window's, and are never taken back.
    fn watch() {
        let look = RcBlock::new(|event: NonNull<NSEvent>| {
            // SAFETY: AppKit gives an event that is alive for the call.
            if passes_on(unsafe { event.as_ref() }) {
                event.as_ptr()
            } else {
                std::ptr::null_mut()
            }
        });
        let begun = RcBlock::new(|_: NonNull<NSNotification>| {
            PRESS.with_borrow_mut(|press| {
                if let Some(press) = press {
                    press.mover = Mover::System;
                }
            });
        });

        // SAFETY: the first block gives back the event that it was given, or null. The second is called on the
        // thread that posts, which for a window is the main one.
        unsafe {
            std::mem::forget(NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::LeftMouseDown
                    | NSEventMask::LeftMouseDragged
                    | NSEventMask::LeftMouseUp,
                &look,
            ));
            std::mem::forget(
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(NSWindowWillMoveNotification),
                    None,
                    None,
                    &begun,
                ),
            );
        }
    }

    /// Takes note of an event of the left button, and says whether it goes on to its window: a drag that moves the
    /// window from here does not, as one that macOS moves it for does not.
    fn passes_on(event: &NSEvent) -> bool {
        let kind = event.r#type();

        if kind == NSEventType::LeftMouseDown {
            PRESS.set(pressed(event));

            return true;
        }

        let to = PRESS.with_borrow_mut(|press| {
            let press = press.as_mut()?;
            let pointer = NSEvent::mouseLocation();
            let way = NSPoint::new(pointer.x - press.pointer.x, pointer.y - press.pointer.y);

            if press.mover == Mover::Asked {
                if press.window.frame().origin != press.origin {
                    press.mover = Mover::System;
                } else if refused(event.timestamp() - press.event.timestamp(), way) {
                    press.mover = Mover::Here;
                }
            }

            (press.mover == Mover::Here).then(|| {
                let to = NSPoint::new(press.origin.x + way.x, press.origin.y + way.y);
                let to = NSRect::new(to, press.window.frame().size);

                (
                    press.window.clone(),
                    below_menu_bar(to, menu_bar_at(pointer)),
                )
            })
        });
        let released = kind == NSEventType::LeftMouseUp;

        if released {
            PRESS.set(None);
        }

        // Not with the press borrowed: the window tells of its move from in here.
        let Some((window, to)) = to else {
            return true;
        };

        window.setFrameOrigin(to);

        released
    }

    fn pressed(event: &NSEvent) -> Option<Press> {
        let window = event.window(MainThreadMarker::new()?)?;

        Some(Press {
            event: event.retain(),
            pointer: window.convertPointToScreen(event.locationInWindow()),
            origin: window.frame().origin,
            window,
            mover: Mover::Nobody,
        })
    }

    /// Whether macOS, which has not begun a move that it was asked for, is not going to: the drag is `waited` long
    /// and has come this `way`.
    fn refused(waited: f64, way: NSPoint) -> bool {
        waited >= BEGUN_AFTER && way.x.hypot(way.y) >= BEGUN_WITHIN
    }

    /// The lower edge of the menu bar on the screen with `pointer`.
    fn menu_bar_at(pointer: NSPoint) -> Option<f64> {
        NSScreen::screens(MainThreadMarker::new()?)
            .iter()
            .find(|screen| {
                let (from, size) = (screen.frame().origin, screen.frame().size);

                (from.x..=from.x + size.width).contains(&pointer.x)
                    && (from.y..=from.y + size.height).contains(&pointer.y)
            })
            .map(|screen| {
                let free = screen.visibleFrame();

                free.origin.y + free.size.height
            })
    }

    /// Where a window that is moved to `frame` goes: its top stays below the menu bar, as macOS keeps it. The y of
    /// AppKit goes up.
    fn below_menu_bar(frame: NSRect, menu_bar: Option<f64>) -> NSPoint {
        let highest = menu_bar.map_or(f64::INFINITY, |edge| edge - frame.size.height);

        NSPoint::new(frame.origin.x, frame.origin.y.min(highest))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use objc2_foundation::NSSize;

        #[test]
        fn macos_is_given_the_time_and_the_way_to_begin_a_move() {
            assert!(!refused(0.05, NSPoint::new(200.0, 0.0)));
            assert!(!refused(3.0, NSPoint::new(9.0, -9.0)));
            assert!(refused(0.15, NSPoint::new(12.0, -12.0)));
        }

        #[test]
        fn a_window_stays_below_the_menu_bar() {
            let at = |y| NSRect::new(NSPoint::new(-40.0, y), NSSize::new(600.0, 400.0));

            assert_eq!(
                below_menu_bar(at(300.0), Some(1000.0)),
                NSPoint::new(-40.0, 300.0)
            );
            assert_eq!(
                below_menu_bar(at(700.0), Some(1000.0)),
                NSPoint::new(-40.0, 600.0)
            );
            assert_eq!(below_menu_bar(at(700.0), None), NSPoint::new(-40.0, 700.0));
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use winit::window::Window;

    pub fn prepare(_: &Window) {}

    pub fn begin(window: &Window) {
        // Refused where the system does not know the press: nothing to do then.
        let _ = window.drag_window();
    }
}
