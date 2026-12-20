//! A layout that an animated change causes moves what it moves over time, in the frames of the
//! app's loop.

mod common;

use common::*;
use elg_animation::{Animation, with_animation};
use elg_app::{
    Built, FrameClock, FrameRequest, InputEvent, ViewContent, WindowContent, WindowDesc,
    WindowHandle,
};
use elg_paint::{Color, ShapeStyle};
use elg_platform::Event;
use elg_reactive::State;
use elg_render::display::{Command, Scene};
use elg_ui::{
    DecorationExt, ForEach, ImplicitAnimationExt, IntoView, Rectangle, ShapeExt, VStack, ViewExt,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

type OnBuild = Box<dyn FnMut(usize)>;

/// A view's content that notes each scene and lets the test act as frames are built.
struct Spy {
    inner: ViewContent,
    scenes: Rc<RefCell<Vec<Scene>>>,
    on_build: OnBuild,
    /// Asks for one more frame though nothing the view reads changed.
    another_frame: Rc<std::cell::Cell<bool>>,
}

impl WindowContent for Spy {
    fn build(&mut self, request: &FrameRequest) -> Built {
        let built = self.inner.build(request);

        self.scenes.borrow_mut().push(built.scene.clone());

        let number = self.scenes.borrow().len();

        (self.on_build)(number);

        built
    }

    fn input(&mut self, window: &WindowHandle, event: &InputEvent) -> bool {
        self.inner.input(window, event)
    }

    fn update(&mut self, window: &WindowHandle) -> bool {
        self.inner.update(window)
    }

    fn changed(&mut self) -> bool {
        self.inner.changed() || self.another_frame.replace(false)
    }
}

fn color_of(item: i32) -> Color {
    Color::hex(0x10 * item as u32)
}

/// Where the rectangle with the colour of `item` is drawn, from the top of the scene.
fn y_of(scene: &Scene, item: i32) -> Option<f32> {
    scene.commands.iter().find_map(|command| match command {
        Command::Rect(rect) if rect.fill == ShapeStyle::Color(color_of(item)) => Some(rect.rect.y),
        _ => None,
    })
}

#[test]
fn what_an_animated_change_moves_is_drawn_on_its_way_in_the_frames_after_it() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let items = State::new(vec![1, 2, 3]);
    let change = items;
    let send = h.control.sender();

    // A frame that is not made ends the run from outside, to fail and not to hang.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        send(Event::Quit);
    });

    h.app.window(
        WindowDesc::new("layout").size(60, 80),
        Spy {
            inner: ViewContent::new(
                VStack::new()
                    .spacing(0.0)
                    .child(ForEach::new(
                        items,
                        |item| *item,
                        |item| Rectangle.fill(color_of(*item)).frame(20.0, 20.0),
                    ))
                    .into_view(),
            ),
            scenes: scenes.clone(),
            on_build: Box::new(move |number| match number {
                1 => with_animation(Animation::linear(30.0), || change.set(vec![2, 3])),
                4 => handle.quit(),
                _ => {}
            }),
            another_frame: Rc::default(),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();

    assert!(scenes.len() >= 4, "{} frames", scenes.len());

    // Three in a column, centred in 80: the third is at 50. Alone with the second it would be at
    // 40; a long animation has it still near 50 in the frames after the change, and not at once.
    assert_eq!(y_of(&scenes[0], 3), Some(50.0));

    let later = y_of(&scenes[2], 3).expect("it is drawn");

    assert!(later > 45.0 && later <= 50.0, "{later}");
}

#[test]
fn an_animated_change_made_while_the_window_is_held_back_is_animated_in_the_frame_that_follows() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let items = State::new(vec![1, 2, 3]);
    let change = items;
    let send = h.control.sender();

    let another_frame = Rc::new(std::cell::Cell::new(false));
    let another = another_frame.clone();

    // A screen of 10 Hz: a window that was built is held back for about 90 ms, and the turns in that time are
    // the ones in which the change is made and its effects are flushed.
    h.control.initial_refresh_millihertz.set(Some(10_000));

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        send(Event::Quit);
    });

    h.app.window(
        WindowDesc::new("held").size(60, 80),
        Spy {
            inner: ViewContent::new(
                VStack::new()
                    .spacing(0.0)
                    .child(ForEach::new(
                        items,
                        |item| *item,
                        |item| Rectangle.fill(color_of(*item)).frame(20.0, 20.0),
                    ))
                    .into_view(),
            ),
            scenes: scenes.clone(),
            on_build: Box::new(move |number| match number {
                // The first frame asks for a second, which is built after the window was held back.
                1 => another.set(true),
                // Made inside the second frame's build: the next turn flushes it while the window is held back
                // again, and builds no frame.
                2 => with_animation(Animation::linear(30.0), || change.set(vec![2, 3])),
                4 => handle.quit(),
                _ => {}
            }),
            another_frame: another_frame.clone(),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();

    assert!(scenes.len() >= 4, "{} frames", scenes.len());

    // The third rectangle is at 50 before the change and would be at 40 after it. A long animation has it still
    // near 50 in the frame after the change: the animation was not lost while the window waited to be built.
    assert_eq!(y_of(&scenes[1], 3), Some(50.0));

    let after = y_of(&scenes[2], 3).expect("it is drawn");

    assert!(after > 45.0 && after <= 50.0, "{after}");
}

/// How an animated change is made in the tests of a window that waits for its ticks.
#[derive(Clone, Copy)]
enum Animated {
    /// By `with_animation` around the change: the animation reaches the frame as the one of the effects' flush.
    ByTransaction,
    /// By an `animation` modifier on the view that watches the value: the animation holds for the update that the
    /// change is made in, which must go on until the frame is built.
    ByModifier,
}

/// Runs a window that its display's clock paces through three frames, the third built when the test sends the tick, and
/// returns what they drew. The second frame's build changes the list of rectangles, in the way `animated` says, and
/// the turns that flush the change are those of a window that waits for its tick: no frame is built in them.
fn three_frames_on_ticks(animated: Animated) -> Vec<Scene> {
    /// How long the window is left alone after each frame, for the turns in which a change is flushed to go by.
    const WAIT: Duration = Duration::from_millis(300);
    /// How long a frame may take to be built: a frame that is not fails the run and does not hang it.
    const DEADLINE: Duration = Duration::from_secs(60);

    let mut h = Harness::new();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let items = State::new(vec![1, 2, 3]);
    let change = items;
    let send = h.control.sender();
    let quit = h.app.handle();
    let tint = State::new(Color::hex(0xFF0000));
    let retint = tint;
    let (told, heard) = mpsc::channel();

    // A time for the tick that no run waits for: a frame that waits for a tick is built when the test sends it.
    h.app.set_frame_clock(FrameClock::Display);
    h.app.set_gate_timeout(Duration::from_secs(600));
    h.control.initial_frame_clock.set(true);

    let column = VStack::new().spacing(0.0).child(ForEach::new(
        items,
        |item| *item,
        |item| Rectangle.fill(color_of(*item)).frame(20.0, 20.0),
    ));
    let view = match animated {
        Animated::ByTransaction => column.into_view(),
        Animated::ByModifier => column.animation(Animation::linear(30.0), items),
    };

    h.app.window(
        WindowDesc::new("ticked").size(60, 80),
        Spy {
            inner: ViewContent::new(view.background(tint)),
            scenes: scenes.clone(),
            on_build: Box::new(move |number| {
                match (number, animated) {
                    // The first frame (of a window that is not shown, which waits for no tick) is followed by one that
                    // looks another way, so that the second, built at once, is shown and its tick is waited for.
                    (1, _) => retint.set(Color::hex(0x00FF00)),
                    (2, Animated::ByTransaction) => {
                        with_animation(Animation::linear(30.0), || change.set(vec![2, 3]));
                    }
                    (2, Animated::ByModifier) => change.set(vec![2, 3]),
                    _ => {}
                }

                let _ = told.send(number);
            }),
            another_frame: Rc::default(),
        },
    );

    let driver = std::thread::spawn(move || {
        let window = elg_platform::WindowId(1);
        let mut outcome = Ok(());

        for number in 1..=3 {
            if heard.recv_timeout(DEADLINE).is_err() {
                outcome = Err(format!("frame {number} was not built"));

                break;
            }

            // The first frame is built before the window is shown and the second is built with no tick to wait for; the
            // tick that is sent after the second lets the third through, which is the last: the gate it closes is not
            // opened.
            if number == 2 {
                std::thread::sleep(WAIT);
                send(Event::FrameDue(window));
            }
        }

        quit.quit();

        outcome
    });

    h.run().expect("the run ends well");
    driver
        .join()
        .expect("the driver thread")
        .expect("three frames");

    let scenes = scenes.borrow().clone();

    assert_eq!(
        scenes.len(),
        3,
        "a frame was built that no tick let through"
    );

    scenes
}

#[test]
fn an_animated_change_made_while_a_window_waits_for_its_tick_is_animated_in_the_frame_of_the_tick()
{
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let scenes = three_frames_on_ticks(Animated::ByTransaction);

    // The third rectangle is at 50 before the change and would be at 40 after it. A long animation has it still
    // near 50 in the frame of the tick after the change: the animation was not lost while the window waited.
    assert_eq!(y_of(&scenes[1], 3), Some(50.0));

    let after = y_of(&scenes[2], 3).expect("it is drawn");

    assert!(after > 45.0 && after <= 50.0, "{after}");
}

#[test]
fn a_change_that_a_modifier_animates_is_animated_in_the_frame_of_the_tick_of_a_window_that_waited_for_it()
 {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let scenes = three_frames_on_ticks(Animated::ByModifier);

    // As above, with no `with_animation` around the change: the modifier's animation holds while the update that the
    // change was made in waits for the frame, which is built when the tick comes and not in the turns before it.
    assert_eq!(y_of(&scenes[1], 3), Some(50.0));

    let after = y_of(&scenes[2], 3).expect("it is drawn");

    assert!(after > 45.0 && after <= 50.0, "{after}");
}
