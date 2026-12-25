//! An app run a turn at a time by a host that does the waiting, as a page does: nothing waits, the
//! renderer draws on the thread of the host, and each turn says when the next is due.

mod common;

use common::*;
use elg_app::{App, OffscreenBackend, Step, SteppedRun, WindowDesc};
use elg_core::{ErrorKind, seconds_now};
use elg_platform::{Event, InputEvent, Modifiers, NextTurn, PointerButton, WindowId};
use elg_reactive::Timer;
use elg_render::gpu::GpuOptions;
use std::cell::RefCell;
use std::rc::Rc;

fn desc() -> WindowDesc {
    WindowDesc::new("hosted").size(60, 40)
}

struct Hosted {
    run: SteppedRun,
    control: Rc<Control>,
    shown: elg_app::Shown,
}

/// A run of `app` on the fake platform, which cannot wait, and the renderer that has no thread.
fn start(app: App) -> Hosted {
    let (backend, shown) = OffscreenBackend::new(GpuOptions::from_env());
    let (platform, control) = FakePlatform::new(shown.clone());

    control.hosted.set(true);

    let run = app
        .start_stepped(Box::new(platform), Box::new(backend.inline()))
        .expect("the run starts");

    Hosted {
        run,
        control,
        shown,
    }
}

impl Hosted {
    fn images(&self) -> u64 {
        self.shown
            .lock()
            .unwrap()
            .get(&elg_render::WindowId(1))
            .map_or(0, |record| record.lock().unwrap().count)
    }

    fn next(&mut self) -> NextTurn {
        match self.run.step() {
            Step::Next(next) => next,
            Step::Finished(result) => panic!("the run ended: {result:?}"),
        }
    }
}

fn click() -> Event {
    let press = |pressed| InputEvent::PointerButton {
        pressed,
        position: (10.0, 10.0),
        button: PointerButton::Left,
        clicks: 1,
        modifiers: Modifiers::default(),
        source: elg_app::PointerSource::Mouse,
    };

    Event::Input {
        window: WindowId(1),
        event: press(true),
    }
}

#[test]
fn the_first_frame_is_drawn_while_starting_and_an_idle_turn_waits_for_an_event() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let app = App::new();
    let seen = Rc::new(Seen::default());

    app.window(desc(), Counting::new(seen.clone(), |_, _| false));

    let mut host = start(app);

    // Starting drew the first frame and showed the window, with no thread and no wait.
    assert_eq!(seen.frames.borrow().len(), 1);
    assert!(host.images() >= 1);
    assert!(host.control.log(WindowId(1)).shown.get());

    // Nothing to do: the host is told to wait for an event, and the platform is not.
    assert_eq!(host.next(), NextTurn::OnEvent);
    assert_eq!(host.next(), NextTurn::OnEvent);
    assert_eq!(
        host.control.waits.get(),
        0,
        "the platform was never waited on"
    );
    assert_eq!(
        host.run.blocked_waits(),
        0,
        "the renderer was never waited on"
    );
}

#[test]
fn input_makes_a_frame_in_the_turn_that_handles_it_and_the_next_turn_is_due_again_when_content_animates()
 {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let app = App::new();
    let seen = Rc::new(Seen::default());

    app.window(
        desc(),
        Counting::new(seen.clone(), |frame, _| frame < 4).with_input(|_, event| {
            matches!(event, InputEvent::PointerButton { pressed: true, .. })
        }),
    );

    let mut host = start(app);
    let before = host.images();

    // The first build said it animates (frame 1 < 4), so the next turn is due at once.
    assert_eq!(host.next(), NextTurn::Now);

    // Animating turns go on, each drawing a frame, until the content stops.
    let mut turns = 0;

    while host.next() == NextTurn::Now && turns < 20 {
        turns += 1;
    }

    assert!((1..20).contains(&turns), "{turns} turns of animation");
    assert_eq!(host.next(), NextTurn::OnEvent);

    let frames = seen.frames.borrow().len();

    assert!(host.images() > before);

    // A press is input, and what it asked for is drawn in the turn that handles it.
    host.control.send(click());

    host.next();

    assert!(seen.frames.borrow().len() > frames, "a frame for the press");
    assert_eq!(host.control.waits.get(), 0);
    assert_eq!(host.run.blocked_waits(), 0);
}

#[test]
fn a_timer_is_a_turn_at_its_time() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let app = App::new();
    let seen = Rc::new(Seen::default());
    let timer: Rc<RefCell<Option<Timer>>> = Rc::default();
    let keep = timer.clone();

    app.window(
        desc(),
        Counting::new(seen, move |frame, _| {
            if frame == 1 {
                *keep.borrow_mut() = Some(elg_reactive::after(30.0, || {}));
            }

            false
        }),
    );

    let mut host = start(app);
    let started = seconds_now();

    let NextTurn::At(due) = host.next() else {
        panic!("a timer is pending, so the next turn is at its time");
    };

    assert!(
        due > started + 20.0 && due < started + 40.0,
        "{due} from {started}"
    );
}

#[test]
fn the_run_ends_with_the_result_of_a_run_when_the_app_quits() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let app = App::new();
    let handle = app.handle();
    let seen = Rc::new(Seen::default());

    app.window(desc(), Counting::new(seen, |_, _| false));

    let mut host = start(app);

    assert_eq!(host.next(), NextTurn::OnEvent);

    handle.quit();

    match host.run.step() {
        Step::Finished(result) => assert!(result.is_ok(), "{result:?}"),
        Step::Next(next) => panic!("it went on: {next:?}"),
    }

    assert_eq!(*host.control.destroyed.borrow(), vec![WindowId(1)]);
    assert_eq!(host.run.blocked_waits(), 0);

    // A step after the end says so, and does not run anything.
    assert!(
        matches!(host.run.step(), Step::Finished(Err(error)) if error.kind() == ErrorKind::Usage)
    );
}

#[test]
fn a_platform_that_cannot_wait_is_refused_by_the_loop_that_does() {
    let mut h = Harness::new();

    h.control.hosted.set(true);
    h.app.window(
        desc(),
        Counting::new(Rc::new(Seen::default()), |_, _| false),
    );

    let result = h.run();

    assert!(
        matches!(&result, Err(error) if error.kind() == ErrorKind::Usage),
        "{result:?}"
    );
}

#[test]
fn the_blocking_loop_runs_on_an_inline_renderer_too() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let seen = Rc::new(Seen::default());

    h.app.window(
        desc(),
        Counting::new(seen.clone(), move |_, _| {
            handle.quit();

            false
        }),
    );

    h.inline_renderer();

    let result = h.run();

    assert!(result.is_ok(), "{result:?}");
    assert!(!seen.frames.borrow().is_empty());
    assert!(
        h.control
            .log(WindowId(1))
            .images_when_shown
            .get()
            .unwrap_or(0)
            >= 1
    );
}
