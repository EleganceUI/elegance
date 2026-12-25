//! What the user does with a window that shows a view reaches the views in it, through the app's
//! loop: presses, keys, the time that hover waits for, and the platform's text input.

mod common;

use common::*;
use elg_app::{
    Built, FrameRequest, InputEvent, Key, Modifiers, PointerButton, ViewContent, WindowContent,
    WindowDesc, WindowHandle,
};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Event, WindowId};
use elg_reactive::State;
use elg_render::display::{Command, Scene};
use elg_ui::{
    EffectsExt, EventExt, HoverDelay, IntoView, Rectangle, ShapeExt, Text, TextField, View, ViewExt,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

fn desc() -> WindowDesc {
    WindowDesc::new("view input").size(60, 40)
}

fn red() -> Color {
    Color::hex(0xFF3B30)
}

fn blue() -> Color {
    Color::hex(0x0A84FF)
}

/// A view's content that notes each scene and lets the test act as frames are built.
struct Watched {
    inner: ViewContent,
    scenes: Rc<RefCell<Vec<Scene>>>,
    on_build: Box<dyn FnMut(usize)>,
}

impl WindowContent for Watched {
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

    fn next_deadline(&self) -> Option<f64> {
        self.inner.next_deadline()
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }
}

fn fill_of(scene: &Scene) -> ShapeStyle {
    match &scene.commands[0] {
        Command::Rect(rect) => rect.fill.clone(),
        other => panic!("not a rectangle: {other:?}"),
    }
}

fn input(event: InputEvent) -> Event {
    Event::Input {
        window: WindowId(1),
        event,
    }
}

fn moved(x: f32, y: f32) -> InputEvent {
    InputEvent::PointerMoved {
        position: (x, y),
        modifiers: Modifiers::default(),
        source: elg_app::PointerSource::Mouse,
    }
}

fn button(pressed: bool, x: f32, y: f32) -> InputEvent {
    InputEvent::PointerButton {
        pressed,
        position: (x, y),
        button: PointerButton::Left,
        clicks: 1,
        modifiers: Modifiers::default(),
        source: elg_app::PointerSource::Mouse,
    }
}

fn tab() -> InputEvent {
    InputEvent::Key {
        pressed: true,
        key: Key::Tab,
        modifiers: Modifiers::default(),
        repeat: false,
    }
}

/// Runs `view` in a window of 60 by 40, giving `act` the number of each frame built and what to
/// send. A run that does not end by itself is ended from outside, to fail and not to hang.
fn run(
    view: View,
    act: impl FnMut(usize, &dyn Fn(InputEvent), &elg_app::AppHandle) + 'static,
) -> (Vec<Scene>, Harness) {
    run_with(view, |_| {}, act)
}

/// The same, after `setup` was given what scripts the platform.
fn run_with(
    view: View,
    setup: impl FnOnce(&Control),
    mut act: impl FnMut(usize, &dyn Fn(InputEvent), &elg_app::AppHandle) + 'static,
) -> (Vec<Scene>, Harness) {
    let mut h = Harness::new();

    setup(&h.control);

    h.app.set_fonts(test_fonts());

    let handle = h.app.handle();
    let control = h.control.clone();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let send = h.control.sender();

    // Long enough for the first frames of a software adapter or of Metal, which make their pipelines as they first
    // draw; a run that is right ends long before.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(30));
        send(Event::Quit);
    });

    h.app.window(
        desc(),
        Watched {
            inner: ViewContent::new(view),
            scenes: scenes.clone(),
            on_build: Box::new(move |number| {
                act(number, &|event| control.send(input(event)), &handle);
            }),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow().clone();

    (scenes, h)
}

#[test]
fn a_click_on_a_view_runs_its_handler_and_what_it_changes_gets_a_frame() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let color = State::new(red());
    let set = color;
    let view = Rectangle
        .fill(color)
        .frame(40.0, 20.0)
        .on_click(move |_| set.set(blue()));
    let (scenes, _h) = run(view, |number, send, handle| match number {
        1 => {
            send(moved(30.0, 20.0));
            send(button(true, 30.0, 20.0));
            send(button(false, 30.0, 20.0));
        }
        _ => handle.quit(),
    });

    assert!(scenes.len() >= 2);
    assert_eq!(fill_of(&scenes[0]), ShapeStyle::Color(red()));
    assert_eq!(
        fill_of(&scenes[scenes.len() - 1]),
        ShapeStyle::Color(blue())
    );
}

#[test]
fn a_click_outside_the_view_does_nothing() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let clicked = State::new(false);
    let set = clicked;
    let seen = clicked;
    let view = Rectangle
        .fill(red())
        .frame(40.0, 20.0)
        .on_click(move |_| set.set(true));
    let (scenes, _h) = run(view, |_, send, handle| {
        send(moved(2.0, 2.0));
        send(button(true, 2.0, 2.0));
        send(button(false, 2.0, 2.0));
        send(InputEvent::Key {
            pressed: true,
            key: Key::Space,
            modifiers: Modifiers::default(),
            repeat: false,
        });
        handle.quit();
    });

    assert!(!seen.get());
    assert_eq!(scenes.len(), 1);
}

#[test]
fn hover_that_waits_is_told_when_its_time_comes_though_nothing_else_wakes_the_loop() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let color = State::new(red());
    let set = color;
    let view = Rectangle
        .fill(color)
        .frame(40.0, 20.0)
        .on_hover_change(move |inside| {
            if inside {
                set.set(blue());
            }
        })
        .hover_delay(HoverDelay {
            enter: 0.5,
            exit: 0.0,
        });
    let started = std::time::Instant::now();
    let (scenes, _h) = run(view, |number, send, handle| match number {
        1 => send(moved(30.0, 20.0)),
        _ => handle.quit(),
    });

    // Told when it was due, and not when the run was ended from outside, which `run` does after 30 s. The time is
    // not that of the hover (half a second after the frame of the move): the first frames of a software adapter or
    // of Metal are slow, and the last frame being blue says that the hover was told.
    assert!(started.elapsed() < Duration::from_secs(20));

    assert_eq!(fill_of(&scenes[0]), ShapeStyle::Color(red()));
    assert_eq!(
        fill_of(&scenes[scenes.len() - 1]),
        ShapeStyle::Color(blue())
    );
}

#[test]
fn tab_moves_focus_to_a_view_and_what_follows_focus_is_shown() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let focused = State::new(false);
    let shown = focused;
    let view = Rectangle
        .fill(move || ShapeStyle::Color(if shown.get() { blue() } else { red() }))
        .frame(40.0, 20.0)
        .focusable(true)
        .focused(focused.binding());
    let (scenes, _h) = run(view, |number, send, handle| match number {
        1 => send(tab()),
        _ => handle.quit(),
    });

    assert_eq!(fill_of(&scenes[0]), ShapeStyle::Color(red()));
    assert_eq!(
        fill_of(&scenes[scenes.len() - 1]),
        ShapeStyle::Color(blue())
    );
}

#[test]
fn the_platforms_text_input_follows_the_view_that_has_focus() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let view = Rectangle
        .fill(red())
        .frame(40.0, 20.0)
        .on_text_input(|_| true);
    let (scenes, h) = run(view, |number, send, handle| match number {
        1 => {
            send(moved(30.0, 20.0));
            send(button(true, 30.0, 20.0));
            send(button(false, 30.0, 20.0));
        }
        2 => {
            send(moved(2.0, 2.0));
            send(button(true, 2.0, 2.0));
            send(button(false, 2.0, 2.0));
        }
        _ => handle.quit(),
    });

    assert!(scenes.len() >= 3);
    assert_eq!(
        *h.control.log(WindowId(1)).text_input.borrow(),
        ["start false", "stop"]
    );
}

#[test]
fn what_is_under_the_pointer_is_looked_at_again_when_the_views_move_and_it_stays_still() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let color = State::new(red());
    let padding = State::new(0.0_f32);
    let (shrink, left) = (padding, color);
    let view = Rectangle
        .fill(color)
        .frame(20.0, 20.0)
        .on_pointer_enter(move || shrink.set(20.0))
        .on_pointer_leave(move || left.set(blue()))
        .padding_edges(elg_geometry::Edges::LEADING, padding);
    let (scenes, _h) = run(view, |number, send, handle| match number {
        // At (25, 20) the pointer is over the view, which moves away from under it.
        1 => send(moved(25.0, 20.0)),
        _ => handle.quit(),
    });

    assert_eq!(fill_of(&scenes[0]), ShapeStyle::Color(red()));
    assert_eq!(
        fill_of(&scenes[scenes.len() - 1]),
        ShapeStyle::Color(blue())
    );
}

#[test]
fn a_view_that_becomes_disabled_while_it_has_focus_loses_it_before_the_next_frame() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let focused = State::new(false);
    let off = State::new(false);
    let (shown, disable) = (focused, off);
    let view = Rectangle
        .fill(move || ShapeStyle::Color(if shown.get() { blue() } else { red() }))
        .frame(40.0, 20.0)
        .focusable(true)
        .focused(focused.binding())
        .disabled(off);
    let mut tabbed = false;
    let (scenes, _h) = run(view, move |number, send, handle| {
        if number == 1 {
            send(tab());
        } else if !tabbed {
            // The view has focus, and is shown that way: now it becomes disabled.
            tabbed = true;
            disable.set(true);
        } else {
            handle.quit();
        }
    });

    let fills: Vec<ShapeStyle> = scenes.iter().map(fill_of).collect();

    assert_eq!(fills.first(), Some(&ShapeStyle::Color(red())));
    assert!(fills.contains(&ShapeStyle::Color(blue())));
    assert_eq!(fills.last(), Some(&ShapeStyle::Color(red())));
}

#[test]
fn what_is_under_the_pointer_is_looked_at_again_when_views_are_only_drawn_somewhere_else() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let color = State::new(red());
    let offset = State::new(0.0_f32);
    let (away, left) = (offset, color);
    let view = Rectangle
        .fill(color)
        .frame(20.0, 20.0)
        .on_pointer_enter(move || away.set(30.0))
        .on_pointer_leave(move || left.set(blue()))
        .offset(offset, 0.0);
    let (scenes, _h) = run(view, |number, send, handle| match number {
        // The view is laid out in the middle and drawn there; it is then drawn 30 to the right.
        1 => send(moved(30.0, 20.0)),
        _ => handle.quit(),
    });

    assert_eq!(fill_of(&scenes[0]), ShapeStyle::Color(red()));
    assert_eq!(
        fill_of(&scenes[scenes.len() - 1]),
        ShapeStyle::Color(blue())
    );
}

fn primary_key(letter: char) -> InputEvent {
    InputEvent::Key {
        pressed: true,
        key: Key::Letter(letter),
        modifiers: elg_app::primary_modifier(),
        repeat: false,
    }
}

#[test]
fn the_selected_text_of_a_window_is_put_on_the_clipboard_by_the_key_for_copying() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let view = Text::new("Hello world").selectable(true).frame(60.0, 40.0);
    let (_, h) = run(view, |number, send, handle| match number {
        1 => {
            // A key with nothing selected is not a copy.
            send(primary_key('C'));
            send(moved(30.0, 10.0));
            send(button(true, 30.0, 10.0));
            send(button(false, 30.0, 10.0));
            send(primary_key('A'));
            send(primary_key('C'));
        }
        _ => handle.quit(),
    });

    assert_eq!(*h.control.clipboard.borrow(), ["Hello world"]);
}

#[test]
fn a_focused_text_field_starts_the_platforms_text_input_tells_it_where_the_caret_is_and_pastes() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let content = State::new("ab".to_owned());
    let view = TextField::new("", content).into_view();
    let (_, h) = run_with(
        view,
        |control| *control.clipboard_now.borrow_mut() = Some("XY".to_owned()),
        |number, send, handle| match number {
            1 => {
                send(tab());
                send(primary_key('A'));
                send(primary_key('V'));
            }
            _ => handle.quit(),
        },
    );

    assert_eq!(content.get(), "XY");

    let log = h.control.log(WindowId(1)).text_input.borrow().clone();

    assert_eq!(log[0], "start false");
    assert!(log.iter().any(|entry| entry.starts_with("area")), "{log:?}");
}

#[test]
fn a_focused_secure_field_starts_a_secure_text_input_and_gives_the_clipboard_nothing() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let content = State::new("secret".to_owned());
    let view = TextField::new("", content).secure(true).into_view();
    let (_, h) = run(view, |number, send, handle| match number {
        1 => {
            send(tab());
            send(primary_key('A'));
            send(primary_key('C'));
        }
        _ => handle.quit(),
    });

    assert_eq!(
        h.control.log(WindowId(1)).text_input.borrow()[0],
        "start true"
    );
    assert!(h.control.clipboard.borrow().is_empty());
}

#[test]
fn a_caret_that_blinks_wakes_the_loop_for_a_frame_each_time_it_changes_with_nothing_else_going_on()
{
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let view = TextField::new("", State::new("ab".to_owned())).into_view();
    let (scenes, _) = run(view, move |number, send, handle| {
        if number == 1 {
            // A press puts the caret in, where Tab would have selected all of the text.
            send(moved(30.0, 20.0));
            send(button(true, 30.0, 20.0));
            send(button(false, 30.0, 20.0));
        }

        // The frame of the focus and two more, which only the caret can ask for: they are waited for and not
        // counted in a time, which a slow first frame would take. A caret that does not wake the loop leaves the
        // run to the watchdog of `run`, and the assertion below fails.
        if number >= 3 {
            handle.quit();
        }
    });

    // The frame of the focus, and one for each time the caret hid and showed again.
    assert!(scenes.len() >= 3, "{}", scenes.len());
}
