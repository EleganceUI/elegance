//! An app run for real on a platform that is only data: its windows, frames, callbacks and errors.

mod common;

use common::*;
use elg_app::{App, AppError, Backend, WindowDesc};
use elg_core::{AppCode, ErrorAction, ErrorKind};
use elg_platform::{Event, WindowId};
use elg_render::gpu::{GpuContext, GpuOptions, Shown};
use elg_render::{FrameMailbox, Prepared, Presenter, RenderCommand, RenderThread};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn desc() -> WindowDesc {
    WindowDesc::new("test").size(60, 40)
}

#[test]
fn the_first_frame_is_in_the_window_before_it_is_shown_and_the_run_ends_when_the_app_quits() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let seen = Rc::new(Seen::default());
    let handle = h.app.handle();

    h.app.window(
        desc(),
        Counting::new(seen.clone(), move |_, _| {
            handle.quit();

            false
        }),
    );

    let result = h.run();

    assert!(result.is_ok(), "{result:?}");
    assert!(!seen.frames.borrow().is_empty());

    let log = h.control.log(WindowId(1));

    assert!(log.shown.get());
    assert!(
        log.images_when_shown.get().unwrap_or(0) >= 1,
        "shown with an image in it: {:?}",
        log.images_when_shown.get()
    );
    // On the screen before its first image, so that the image is drawn in a window that is there.
    assert_eq!(log.images_when_put_up_unseen.get(), Some(0));
    assert_eq!(*h.control.destroyed.borrow(), vec![WindowId(1)]);
}

#[test]
fn a_window_that_hands_its_first_frame_over_is_shown_and_then_given_it() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();

    h.control.initial_hands_first_frame_over.set(true);
    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, _| {
            handle.quit();

            false
        }),
    );

    assert!(h.run().is_ok());

    let log = h.control.log(WindowId(1));

    // Held by the render thread, not presented while the window was hidden, and presented once it was shown.
    assert_eq!(held_in(&h.shown, 1), 1);
    assert_eq!(log.images_when_shown.get(), Some(0));
    assert!(h.images(1) >= 1);
}

#[test]
fn the_window_system_is_told_the_colour_of_the_frames_before_the_window_is_shown() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let color = elg_paint::Color::new(0.2, 0.3, 0.4, 1.0);

    h.app.window(
        desc().background(color),
        Counting::new(Rc::default(), move |_, _| {
            handle.quit();

            false
        }),
    );
    h.app.window(
        desc().transparent(true),
        Counting::new(Rc::default(), |_, _| false),
    );

    assert!(h.run().is_ok());

    // Once, as it does not change; and a window that shows what is behind it has no colour to tell.
    assert_eq!(
        *h.control.log(WindowId(1)).backgrounds.borrow(),
        vec![color]
    );
    assert!(h.control.log(WindowId(2)).backgrounds.borrow().is_empty());
}

#[test]
fn a_window_that_changes_size_gets_a_frame_of_the_size_it_has() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let seen = Rc::new(Seen::default());
    let handle = h.app.handle();
    let control = h.control.clone();

    h.app.window(
        desc(),
        Counting::new(seen.clone(), move |number, request| {
            if number == 1 {
                control.resize(WindowId(1), (90, 50));
            }

            if request.pixel_size == (90, 50) {
                handle.quit();
            }

            false
        }),
    );

    assert!(h.run().is_ok());

    let frames = seen.frames.borrow();

    assert_eq!(frames[0].2, (60, 40));
    assert_eq!(frames.last().unwrap().2, (90, 50));
    // The frame of the new size was built; whether it was shown before the run ended depends on
    // how soon it was drawn, which is not promised.
    assert!(h.images(1) >= 1);
}

#[test]
fn a_callback_asked_for_a_frame_hears_that_it_was_presented_and_one_asked_from_it_is_asked_later() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let heard: Rc<RefCell<Vec<(&str, bool)>>> = Rc::default();
    let handle = h.app.handle();
    let inside = heard.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, request| {
            if number == 1 {
                let window = request.window.clone();
                let first = inside.clone();
                let second = inside.clone();
                let quit = handle.clone();

                request.window.on_presented(move |presented| {
                    first.borrow_mut().push(("first", presented));

                    // Asked from a callback, it is called in a later turn.
                    window.on_presented(move |presented| {
                        second.borrow_mut().push(("second", presented));
                        quit.quit();
                    });
                });
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(*heard.borrow(), vec![("first", true), ("second", true)]);
}

#[test]
fn an_error_in_content_is_reported_to_the_handler_and_the_app_goes_on() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let heard: Rc<RefCell<Vec<(AppCode, bool, String)>>> = Rc::default();
    let handle = h.app.handle();
    let log = heard.clone();

    h.app.on_error(move |error: &AppError| {
        log.borrow_mut()
            .push((error.code(), error.panicked(), error.message().to_owned()));

        ErrorAction::Resume
    });

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, request| {
            request.window.request_frame();

            match number {
                2 => panic!("the content is broken"),
                4.. => handle.quit(),
                _ => {}
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(
        *heard.borrow(),
        vec![(AppCode::Body, true, "the content is broken".to_owned())]
    );
}

#[test]
fn a_handler_that_quits_ends_the_run_with_a_panic_raised_again_or_an_error_returned() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();

    // A plain panic comes out of the run.
    let mut h = Harness::new();

    h.app.on_error(|_| ErrorAction::Quit);
    h.app.window(
        desc(),
        Counting::new(Rc::default(), |_, _| panic!("the content panics")),
    );

    let raised = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.run()));
    let payload = raised.expect_err("the panic comes out");

    assert_eq!(payload.downcast_ref::<&str>(), Some(&"the content panics"));

    // One of Elegance's own errors is returned.
    let mut h = Harness::new();

    h.app.on_error(|_| ErrorAction::Quit);
    h.app.window(
        desc(),
        Counting::new(Rc::default(), |_, _| elg_core::throw_usage("used wrongly")),
    );

    let error = h.run().expect_err("an error");

    assert_eq!(error.kind(), ErrorKind::Usage);
    assert_eq!(error.message(), "used wrongly");
}

#[test]
fn a_task_posted_from_another_thread_runs_on_the_ui_thread_and_wakes_an_idle_loop() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let running = Arc::new(AtomicBool::new(false));
    let ran_on = Arc::new(std::sync::Mutex::new(None));
    let started = running.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, _| {
            started.store(true, Ordering::SeqCst);

            false
        }),
    );

    let ui = std::thread::current().id();
    let slot = ran_on.clone();

    let poster = std::thread::spawn(move || {
        // A run that failed before it began would leave this waiting for ever.
        let give_up = std::time::Instant::now() + Duration::from_secs(20);

        while !running.load(Ordering::SeqCst) && std::time::Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(5));
        }

        std::thread::sleep(Duration::from_millis(100));

        elg_core::post_to_ui_thread(move || {
            *slot.lock().unwrap() = Some(std::thread::current().id());
        });
        handle.quit();
    });

    assert!(h.run().is_ok());

    poster.join().unwrap();

    assert_eq!(*ran_on.lock().unwrap(), Some(ui));
    assert!(
        h.control.waits.get() < 20,
        "an idle loop waits: {} waits",
        h.control.waits.get()
    );
}

#[test]
fn closing_a_window_that_is_not_the_last_removes_it_and_the_app_goes_on() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, request| {
            request.window.request_frame();

            if control.destroyed.borrow().contains(&WindowId(2)) {
                handle.quit();
            }

            false
        }),
    );
    h.app.window(
        desc(),
        Counting::new(Rc::default(), |number, request| {
            if number == 1 {
                request.window.close();
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    // The second went first, while the app ran; the first with the app.
    assert_eq!(
        *h.control.destroyed.borrow(),
        vec![WindowId(2), WindowId(1)]
    );
}

#[test]
fn a_window_that_closes_is_hidden_before_what_it_shows_is_let_go_of() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, request| {
            request.window.request_frame();

            if control.destroyed.borrow().contains(&WindowId(2)) {
                handle.quit();
            }

            false
        }),
    );
    h.app.window(
        desc(),
        Counting::new(Rc::default(), |number, request| {
            if number == 1 {
                request.window.close();
            }

            false
        }),
    );

    assert!(h.run().is_ok());

    let closed = h.control.log(WindowId(2));

    // It was shown, and then hidden before it went: a window whose surface goes while it is shown shows the window
    // system's blank until it is destroyed.
    assert_eq!(closed.shown_count.get(), 1);
    assert!(!closed.shown.get());
}

#[test]
fn closing_the_last_window_ends_the_run_and_calls_its_callbacks() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let heard: Rc<RefCell<Vec<bool>>> = Rc::default();
    let log = heard.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, request| {
            if number == 1 {
                let log = log.clone();

                request
                    .window
                    .on_presented(move |presented| log.borrow_mut().push(presented));
                request.window.close();
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(
        heard.borrow().len(),
        1,
        "called once, before the run returned"
    );
}

#[test]
fn a_window_that_animates_gets_frames_until_it_says_it_does_not() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let seen = Rc::new(Seen::default());
    let handle = h.app.handle();

    h.app.window(
        desc(),
        Counting::new(seen.clone(), move |number, _| {
            if number == 6 {
                handle.quit();
            }

            number < 6
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(seen.frames.borrow().len(), 6);
}

#[test]
fn a_frame_of_a_hidden_window_is_not_presented() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let heard: Rc<RefCell<Vec<bool>>> = Rc::default();
    let handle = h.app.handle();
    let control = h.control.clone();
    let log = heard.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |number, request| {
            if number == 1 {
                control.send(Event::VisibilityChanged {
                    window: WindowId(1),
                    visible: false,
                });
            }

            if number == 2 {
                let log = log.clone();
                let quit = handle.clone();

                request.window.on_presented(move |presented| {
                    log.borrow_mut().push(presented);
                    quit.quit();
                });
            }

            // The second frame is asked for once the window is hidden.
            if number == 1 {
                request.window.request_frame();
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(*heard.borrow(), vec![false]);
}

#[test]
fn only_one_app_runs_at_a_time_and_an_app_with_no_window_does_not_run() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let inner: Rc<RefCell<Option<String>>> = Rc::default();
    let slot = inner.clone();
    let from_entry: Rc<RefCell<Option<ErrorKind>>> = Rc::default();
    let entry = from_entry.clone();

    h.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, _| {
            // Another app, run from inside this one.
            let mut other = Harness::new();

            other.app.window(
                WindowDesc::new("other"),
                Counting::new(Rc::default(), |_, _| false),
            );

            *slot.borrow_mut() = other.run().err().map(|e| e.message().to_owned());

            // The run through the real entry point says the same, before it makes a platform.
            *entry.borrow_mut() = App::new().run().err().map(|e| e.kind());
            handle.quit();

            false
        }),
    );

    assert!(h.run().is_ok());
    assert!(
        inner
            .borrow()
            .as_deref()
            .unwrap_or("")
            .contains("already running"),
        "{:?}",
        inner.borrow()
    );

    assert_eq!(*from_entry.borrow(), Some(ErrorKind::Usage));

    let mut empty = Harness::new();
    let error = empty.run().expect_err("no windows");

    assert_eq!(error.kind(), ErrorKind::Usage);

    // And a run that failed to start leaves the process as it found it.
    let mut again = Harness::new();
    let handle = again.app.handle();

    again.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, _| {
            handle.quit();

            false
        }),
    );

    assert!(again.run().is_ok());
}

#[test]
fn a_handle_to_no_window_does_nothing() {
    let none = elg_app::WindowHandle::none();
    let called = Rc::new(Cell::new(false));
    let flag = called.clone();

    none.on_presented(move |_| flag.set(true));
    none.request_frame();
    none.close();

    assert!(none.is_none());
    assert!(!called.get());
    assert_eq!(none, elg_app::WindowHandle::none());

    let _ = App::new();
}

#[test]
fn a_run_that_cannot_open_all_its_windows_ends_at_once_and_puts_the_first_away() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();

    h.control.window_limit.set(Some(1));

    for _ in 0..2 {
        h.app
            .window(desc(), Counting::new(Rc::default(), |_, _| false));
    }

    let begun = std::time::Instant::now();
    let error = h.run().expect_err("the second window fails");

    assert_eq!(error.kind(), ErrorKind::Platform);

    // Nothing waited for a render thread that was never there to answer.
    assert!(
        begun.elapsed() < Duration::from_secs(3),
        "{:?}",
        begun.elapsed()
    );

    // The window that was made was destroyed, and a later run is not refused.
    assert_eq!(h.control.destroyed.borrow().len(), 1);

    let mut again = Harness::new();
    let handle = again.app.handle();

    again.app.window(
        desc(),
        Counting::new(Rc::default(), move |_, _| {
            handle.quit();

            false
        }),
    );

    assert!(again.run().is_ok());
}

/// A presenter that shows its first image and panics on the second, which ends the render thread.
struct Dying {
    shown: u32,
}

impl Presenter for Dying {
    fn show(
        &mut self,
        _context: &GpuContext,
        _image: &elg_render::gpu::Target,
        _damage: &[elg_render::display::PixelRect],
    ) -> Shown {
        self.shown += 1;

        assert!(self.shown < 2, "the presenter dies");

        Shown::Presented
    }

    fn surfaces_made(&self) -> u64 {
        1
    }
}

struct DyingBackend;

impl Backend for DyingBackend {
    unsafe fn start(
        &mut self,
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        first: (elg_render::WindowId, &dyn elg_platform::Window),
        _see_through: bool,
    ) -> Result<RenderThread, elg_render::StartError> {
        let id = first.0;

        Ok(RenderThread::start_with_context(mailbox, move || {
            Ok(Prepared {
                context: GpuContext::new(GpuOptions::from_env())?,
                first: Some((id, Box::new(Dying { shown: 0 }))),
            })
        })?)
    }

    unsafe fn add_window(
        &mut self,
        _id: elg_render::WindowId,
        _window: &dyn elg_platform::Window,
        _see_through: bool,
    ) -> Result<RenderCommand, elg_core::Error> {
        Err(elg_core::Error::new(ErrorKind::Usage, "one window only"))
    }
}

#[test]
fn a_render_thread_that_dies_ends_the_run_with_its_error_even_when_the_loop_is_idle() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();

    // One frame, then nothing: the loop is idle when the second, asked for from outside, kills the
    // render thread.
    h.app
        .window(desc(), Counting::new(Rc::default(), |_, _| false));

    let send = h.control.sender();
    let over = Arc::new(AtomicBool::new(false));
    let ended = over.clone();

    let sender = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        send(Event::Exposed(WindowId(1)));

        // If the loop does not notice the death, this gets it going, to fail rather than hang.
        let give_up = std::time::Instant::now() + Duration::from_secs(4);

        while !ended.load(Ordering::SeqCst) && std::time::Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(20));
        }

        send(Event::Wake);
    });

    let begun = std::time::Instant::now();
    let error = h.run_on(Box::new(DyingBackend)).expect_err("the run fails");

    let took = begun.elapsed();

    over.store(true, Ordering::SeqCst);
    sender.join().unwrap();

    assert_eq!(error.kind(), ErrorKind::Gpu);
    assert!(took < Duration::from_secs(3), "{took:?}");
}

/// A window that draws the same thing each time, so that no frame has anything new to draw.
struct Still {
    on_build: Box<dyn FnMut(&elg_app::FrameRequest)>,
}

impl elg_app::WindowContent for Still {
    fn build(&mut self, request: &elg_app::FrameRequest) -> elg_app::Built {
        (self.on_build)(request);

        let bar = elg_render::display::Command::Rect(elg_render::display::RectCommand {
            rect: elg_geometry::Rect::new(2.0, 2.0, 10.0, 10.0),
            radii: elg_geometry::CornerRadii::default(),
            fill: elg_paint::ShapeStyle::Color(elg_paint::Color::new(0.9, 0.2, 0.2, 1.0)),
            border: elg_paint::Color::CLEAR,
            border_width: 0.0,
        });

        elg_app::Built {
            scene: elg_render::display::Scene {
                size: request.size,
                scale: request.scale,
                background: elg_paint::Color::BLACK,
                commands: vec![bar],
            },
            animating: false,
        }
    }
}

/// Runs a window of a still picture until its first image is shown, then sends `after` and keeps
/// asking for frames of the same picture for 3 seconds, and says how many images were shown in all
/// and when the first was.
fn run_still(after: impl Fn(&Control) + 'static) -> (u64, u64) {
    let mut h = Harness::new();
    let shown = h.shown.clone();
    let handle = h.app.handle();
    let control = h.control.clone();
    let images = move || {
        shown
            .lock()
            .unwrap()
            .get(&elg_render::WindowId(1))
            .map_or(0, |record| record.lock().unwrap().count)
    };
    let first = Rc::new(Cell::new(None::<(u64, std::time::Instant)>));
    let end = Rc::new(Cell::new((0, 0)));
    let (marked, ended) = (first.clone(), end.clone());

    h.app.window(
        desc(),
        Still {
            on_build: Box::new(move |request| {
                let now = images();

                match marked.get() {
                    None if now >= 1 => {
                        marked.set(Some((now, std::time::Instant::now())));
                        after(&control);
                    }
                    Some((before, at)) if at.elapsed() > Duration::from_secs(3) => {
                        ended.set((before, now));
                        handle.quit();
                    }
                    _ => {}
                }

                request.window.request_frame();
            }),
        },
    );

    assert!(h.run().is_ok());

    end.get()
}

#[test]
fn a_window_that_is_asked_for_the_same_picture_again_shows_no_new_image() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let (before, after) = run_still(|_| {});

    assert!(before >= 1);
    assert_eq!(after, before, "a frame with nothing new was shown");
}

#[test]
fn an_expose_shows_the_window_again_though_nothing_in_it_changed() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let (before, after) = run_still(|control| control.send(Event::Exposed(WindowId(1))));

    assert!(before >= 1);
    assert!(
        after > before,
        "an exposed window was not shown again: {before} images, then {after}"
    );
}
