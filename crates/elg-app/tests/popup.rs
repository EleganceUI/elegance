//! Content that floats for the screen is shown in a window of its own where the platform has
//! them: put by what it is near, away when it closes, and gone with the window it is near.

mod common;

use common::*;
use elg_app::{
    AppHandle, Built, FrameRequest, InputEvent, ViewContent, WindowContent, WindowDesc,
    WindowHandle,
};
use elg_paint::Color;
use elg_platform::Event;
use elg_reactive::State;
use elg_ui::{FloatingExt, FloatingOptions, IntoView, Rectangle, ShapeExt, ViewExt};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// A view's content that lets the test act as the turns of the loop go by.
struct Scripted {
    inner: ViewContent,
    turns: usize,
    act: Box<dyn FnMut(usize)>,
}

impl WindowContent for Scripted {
    fn build(&mut self, request: &FrameRequest) -> Built {
        self.inner.build(request)
    }

    fn input(&mut self, window: &WindowHandle, event: &InputEvent) -> bool {
        self.inner.input(window, event)
    }

    fn update(&mut self, window: &WindowHandle) -> bool {
        self.turns += 1;
        (self.act)(self.turns);

        self.inner.update(window)
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }
}

fn view(shown: &State<bool>) -> elg_ui::View {
    Rectangle
        .fill(Color::hex(0xFF3B30))
        .frame(50.0, 20.0)
        .floating(
            shown.binding(),
            || Rectangle.fill(Color::hex(0x0A84FF)).frame(80.0, 40.0),
            FloatingOptions::default(),
        )
        .into_view()
}

#[test]
fn content_for_the_screen_gets_a_window_by_its_view_and_loses_it_when_it_closes() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();

    h.control.popups_supported.set(true);
    h.app.set_fonts(test_fonts());

    let shown = State::new(false);
    let toggle = shown.clone();
    let handle: AppHandle = h.app.handle();
    let log = h.control.clone();
    let send = h.control.sender();
    let seen: Rc<RefCell<Vec<(usize, usize, usize)>>> = Rc::default();
    let noted = seen.clone();

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        send(Event::Quit);
    });

    // The loop idles until something happens: one wake gets the script going.
    h.control.send(Event::Wake);
    h.app.window(
        WindowDesc::new("Popups").size(400, 300),
        Scripted {
            inner: ViewContent::new(view(&shown)),
            turns: 0,
            act: Box::new(move |turn| match turn {
                2 => {
                    toggle.set(true);
                    log.send(Event::Wake);
                }
                6 => {
                    // Made by then, and put by the view.
                    noted.borrow_mut().push((
                        log.popup_windows.borrow().len(),
                        log.popup_frames.borrow().len(),
                        log.destroyed.borrow().len(),
                    ));
                    toggle.set(false);
                    log.send(Event::Wake);
                }
                10 => {
                    noted.borrow_mut().push((
                        log.popup_windows.borrow().len(),
                        log.popup_frames.borrow().len(),
                        log.destroyed.borrow().len(),
                    ));
                    handle.quit();
                }
                _ => log.send(Event::Wake),
            }),
        },
    );

    h.run().expect("the run ends well");

    // Made and put when it opened, and destroyed when the view closed it.
    assert_eq!(*seen.borrow(), [(1, 1, 0), (1, 1, 1)]);

    let windows = h.control.popup_windows.borrow();
    let (popup, spec) = windows[0];
    let frames = h.control.popup_frames.borrow();
    let (put, (x, y, width, height)) = frames[0];

    assert_eq!(spec.parent, elg_platform::WindowId(1));
    assert_eq!(put, popup);

    // The panel is 80 by 40 with 14 points of room around it, by the view: centred under it.
    assert_eq!((width, height), (108.0, 68.0));
    assert!(x < 200.0 && y > 100.0, "{:?}", (x, y));
}

#[test]
fn where_the_platform_has_no_popups_content_for_the_screen_is_drawn_in_the_window() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();

    h.app.set_fonts(test_fonts());

    let shown = State::new(true);
    let handle: AppHandle = h.app.handle();
    let log = h.control.clone();
    let send = h.control.sender();

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        send(Event::Quit);
    });

    h.control.send(Event::Wake);
    h.app.window(
        WindowDesc::new("No popups").size(400, 300),
        Scripted {
            inner: ViewContent::new(view(&shown)),
            turns: 0,
            act: Box::new(move |turn| match turn {
                5 => handle.quit(),
                _ => log.send(Event::Wake),
            }),
        },
    );

    h.run().expect("the run ends well");

    assert!(h.control.popup_windows.borrow().is_empty());
}

/// Opens the popup at the second turn, does `dismiss` at the sixth, and says what was left at the
/// tenth: whether the binding is still true, and how many windows were destroyed.
fn dismissed_by(dismiss: impl Fn(&Control) + 'static) -> (bool, usize) {
    let mut h = Harness::new();

    h.control.popups_supported.set(true);
    h.app.set_fonts(test_fonts());

    let shown = State::new(false);
    let toggle = shown.clone();
    let handle: AppHandle = h.app.handle();
    let log = h.control.clone();
    let send = h.control.sender();
    let left: Rc<RefCell<(bool, usize)>> = Rc::default();
    let noted = left.clone();
    let reading = shown.clone();

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        send(Event::Quit);
    });

    h.control.send(Event::Wake);
    h.app.window(
        WindowDesc::new("Popups").size(400, 300),
        Scripted {
            inner: ViewContent::new(view(&shown)),
            turns: 0,
            act: Box::new(move |turn| {
                match turn {
                    2 => toggle.set(true),
                    6 => dismiss(&log),
                    10 => {
                        *noted.borrow_mut() = (reading.get(), log.destroyed.borrow().len());
                        handle.quit();
                    }
                    _ => {}
                }

                log.send(Event::Wake);
            }),
        },
    );

    h.run().expect("the run ends well");

    left.take()
}

#[test]
fn a_press_in_the_window_outside_the_popup_closes_it_and_so_does_escape() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let window = elg_platform::WindowId(1);

    let (shown, destroyed) = dismissed_by(move |control| {
        control.send(Event::Input {
            window,
            event: InputEvent::PointerButton {
                pressed: true,
                position: (5.0, 5.0),
                button: elg_app::PointerButton::Left,
                clicks: 1,
                modifiers: elg_app::Modifiers::default(),
            },
        });
    });

    assert!(!shown, "the binding went false");
    assert_eq!(destroyed, 1, "the window went");

    let (shown, destroyed) = dismissed_by(move |control| {
        control.send(Event::Input {
            window,
            event: InputEvent::Key {
                pressed: true,
                key: elg_app::Key::Escape,
                modifiers: elg_app::Modifiers::default(),
                repeat: false,
            },
        });
    });

    assert!(!shown);
    assert_eq!(destroyed, 1);
}
