//! The inspector, F12: it opens a window of its own for a window of the app, and is not one of the
//! app's windows. Run on a platform that is only data, the frames drive the test.

mod common;

use common::*;
use elg_app::{
    App, FrameRequest, InputEvent, Key, Modifiers, OffscreenBackend, ViewContent, WindowContent,
    WindowDesc,
};
use elg_core::ErrorKind;
use elg_gpu::GpuOptions;
use elg_platform::{Event, WindowId};
use elg_ui::{IntoView, Text};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What the window of the app is: a view that is mounted, which shows its tree, that also writes
/// down the keys it is given and builds frames that go on, so that the test can act on each.
struct Spy {
    inner: ViewContent,
    keys: Rc<RefCell<Vec<(bool, Key)>>>,
    frames: Rc<Cell<usize>>,
    on_frame: Box<dyn FnMut(usize)>,
}

impl Spy {
    fn new(
        keys: &Rc<RefCell<Vec<(bool, Key)>>>,
        frames: &Rc<Cell<usize>>,
        on_frame: impl FnMut(usize) + 'static,
    ) -> Self {
        Self {
            inner: ViewContent::new(Text::new("Spy").into_view()),
            keys: keys.clone(),
            frames: frames.clone(),
            on_frame: Box::new(on_frame),
        }
    }
}

impl WindowContent for Spy {
    fn build(&mut self, request: &FrameRequest) -> elg_app::Built {
        let number = self.frames.get() + 1;

        self.frames.set(number);
        (self.on_frame)(number);

        let mut built = self.inner.build(request);

        // Frames go on, one for each turn, which is what lets the test act on them.
        built.animating = true;

        built
    }

    fn input(&mut self, window: &elg_app::WindowHandle, event: &InputEvent) -> bool {
        if let InputEvent::Key { pressed, key, .. } = event {
            self.keys.borrow_mut().push((*pressed, *key));
        }

        self.inner.input(window, event)
    }

    fn update(&mut self, window: &elg_app::WindowHandle) -> bool {
        self.inner.update(window)
    }

    fn next_deadline(&self) -> Option<f64> {
        self.inner.next_deadline()
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }

    fn inspected(&self) -> Option<elg_ui::InspectedTree> {
        self.inner.inspected()
    }
}

fn f12(window: u32, pressed: bool) -> Event {
    Event::Input {
        window: WindowId(window),
        event: InputEvent::Key {
            pressed,
            key: Key::Function(12),
            modifiers: Modifiers::default(),
            repeat: false,
        },
    }
}

/// The most frames a test lets go by before it ends the run itself.
const LIMIT: usize = 400;

fn desc(title: &str) -> WindowDesc {
    WindowDesc::new(title).size(60, 40)
}

#[test]
fn f12_opens_the_inspector_for_the_window_and_f12_again_closes_it_and_the_app_sees_only_the_key_coming_up()
 {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let keys = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let handle = h.app.handle();
    let control = h.control.clone();
    let mut asked_close = false;

    h.app.window(
        desc("Notes"),
        Spy::new(&keys, &frames, move |n| {
            if n == 1 {
                control.send(f12(1, true));
                control.send(f12(1, false));
            }

            let made = control.created.borrow().len() == 2;

            if made && !asked_close {
                asked_close = true;
                control.send(f12(1, true));
            }

            if control.destroyed.borrow().contains(&WindowId(2)) || n > LIMIT {
                handle.quit();
            }
        }),
    );

    assert!(h.run().is_ok());

    let created = h.control.created.borrow().clone();

    assert_eq!(
        created,
        [
            (WindowId(1), "Notes".to_owned()),
            (WindowId(2), "Inspector — Notes".to_owned())
        ]
    );
    assert!(h.control.destroyed.borrow().contains(&WindowId(2)));

    // F12 going down was the inspector's twice; its coming up was the app's.
    assert_eq!(*keys.borrow(), [(false, Key::Function(12))]);
}

#[test]
fn an_app_that_does_not_let_it_open_gets_f12_as_any_key_and_no_window_is_made() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let keys = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let handle = h.app.handle();
    let control = h.control.clone();

    h.app.inspector(false);
    h.app.window(
        desc("Notes"),
        Spy::new(&keys, &frames, move |n| {
            if n == 1 {
                control.send(f12(1, true));
                control.send(f12(1, false));
            }

            if n > 10 {
                handle.quit();
            }
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(h.control.created.borrow().len(), 1);
    assert_eq!(
        *keys.borrow(),
        [(true, Key::Function(12)), (false, Key::Function(12))]
    );
}

#[test]
fn closing_the_inspector_does_not_end_the_app() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let keys = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let handle = h.app.handle();
    let control = h.control.clone();
    let counted = frames.clone();
    let closed_at = Rc::new(Cell::new(None));
    let noted = closed_at.clone();
    let mut sent = (false, false);

    h.app.window(
        desc("Notes"),
        Spy::new(&keys, &frames, move |n| {
            if n == 1 {
                control.send(f12(1, true));
            }

            if control.created.borrow().len() == 2 && !sent.0 {
                sent.0 = true;
                control.send(Event::CloseRequested(WindowId(2)));
            }

            if control.destroyed.borrow().contains(&WindowId(2)) && !sent.1 {
                sent.1 = true;
                noted.set(Some(counted.get()));
            }

            // Some turns after, the app is still there, and it is the test that ends it.
            let enough = noted.get().is_some_and(|at| n >= at + 5);

            if enough || n > LIMIT {
                handle.quit();
            }
        }),
    );

    assert!(h.run().is_ok());

    let at = closed_at.get().expect("the inspector was closed");

    assert!(
        frames.get() >= at + 5,
        "the app went on after the inspector closed"
    );
    assert!(frames.get() < LIMIT);
}

#[test]
fn closing_the_window_it_shows_closes_it_and_closing_the_last_window_of_the_app_ends_the_run() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let keys = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let control = h.control.clone();
    let mut state = 0;

    // Two windows of the app: the inspector shows the first, which is closed, and then the second.
    h.app.window(
        desc("First"),
        Spy::new(&keys, &frames, move |n| match state {
            0 if n == 1 => {
                control.send(f12(1, true));
                state = 1;
            }
            1 if control.created.borrow().len() == 3 => {
                control.send(Event::CloseRequested(WindowId(1)));
                state = 2;
            }
            _ => {}
        }),
    );

    let second_frames = Rc::new(Cell::new(0));
    let second_control = h.control.clone();
    let second_handle = h.app.handle();
    let mut closed_second = false;

    h.app.window(
        desc("Second"),
        Spy::new(&keys, &second_frames, move |n| {
            // The inspector of the first is gone with it: close the last window, which ends the run.
            if second_control.destroyed.borrow().contains(&WindowId(3)) && !closed_second {
                closed_second = true;
                second_control.send(Event::CloseRequested(WindowId(2)));
            }

            // A run that does not end by itself is ended, and the test says it did not.
            if n > LIMIT {
                second_handle.quit();
            }
        }),
    );

    assert!(h.run().is_ok());

    let created = h.control.created.borrow().clone();

    assert_eq!(created[2].1, "Inspector — First");
    assert!(h.control.destroyed.borrow().contains(&WindowId(3)));
    assert!(
        second_frames.get() <= LIMIT,
        "the run ended by itself when the last window closed"
    );
}

#[test]
fn the_setting_cannot_change_while_the_app_runs_and_can_before_and_after() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let app = Rc::new(App::new());
    let (backend, shown) = OffscreenBackend::new(GpuOptions::from_env());
    let (platform, _control) = FakePlatform::new(shown);
    let keys = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let outcome = Rc::new(RefCell::new(None));
    let (inside, kept, handle) = (app.clone(), outcome.clone(), app.handle());

    app.inspector(false).inspector(true);
    app.window(
        desc("Notes"),
        Spy::new(&keys, &frames, move |_| {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                inside.inspector(false);
            }));

            *kept.borrow_mut() = Some(
                result
                    .err()
                    .and_then(|payload| payload.downcast::<elg_core::Error>().ok())
                    .map(|error| error.kind()),
            );
            handle.quit();
        }),
    );

    assert!(app.run_with(Box::new(platform), Box::new(backend)).is_ok());
    assert_eq!(*outcome.borrow(), Some(Some(ErrorKind::Usage)));

    // Set again once it has ended.
    app.inspector(false);
}
