//! A sheet that opens in a window is in front of what already floats near it in windows of its own: the window shows
//! that itself, under the sheet, and the windows of its own are hidden until the sheet has gone.

mod common;

use common::*;
use elg_animation::{Animation, Transition};
use elg_app::{
    Built, FrameRequest, InputEvent, Key, Modifiers, PointerButton, ViewContent, WindowContent,
    WindowDesc, WindowHandle,
};
use elg_geometry::Rect;
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Event, WindowId};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    EventExt, FloatingExt, FloatingOptions, IntoView, LifecycleExt, Menu, MenuButton, MenuItem,
    PopupMotion, Rectangle, ShapeExt, SheetExt, TextField, View, ViewExt, ZStack,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

const MAIN: WindowId = WindowId(1);
const BEHIND: u32 = 0xFF3B30;
const PANEL: u32 = 0x0A84FF;
const CHANGED: u32 = 0xFFCC00;
const SHEET: u32 = 0x34C759;
const SCRIM: u32 = 0x5856D6;
const SECOND: u32 = 0xAF52DE;

/// What a test sees of the run from the turns of the window: what the window drew last, and the fake window system.
struct Seen {
    control: Rc<Control>,
    drawn: Rc<RefCell<Vec<(Color, Rect)>>>,
    /// How far the test is.
    step: Cell<usize>,
}

impl Seen {
    /// The popup that was made as the `nth`, from 0.
    fn popup(&self, nth: usize) -> Option<WindowId> {
        self.control
            .popup_windows
            .borrow()
            .get(nth)
            .map(|made| made.0)
    }

    fn popup_shows(&self, nth: usize) -> bool {
        self.popup(nth)
            .is_some_and(|popup| self.control.log(popup).shown.get())
    }

    /// Where the window draws a colour in the order of what it draws, and the place.
    fn find(&self, color: u32) -> Option<(usize, Rect)> {
        self.drawn
            .borrow()
            .iter()
            .enumerate()
            .find(|(_, (drawn, _))| *drawn == Color::hex(color))
            .map(|(at, (_, rect))| (at, *rect))
    }

    /// The window draws these, each over the one before.
    fn draws(&self, colors: &[u32]) -> bool {
        let at: Vec<Option<usize>> = colors
            .iter()
            .map(|color| self.find(*color).map(|found| found.0))
            .collect();

        at.iter().all(Option::is_some) && at.is_sorted()
    }

    /// Minimizes the window or puts something over all of it, or undoes that.
    fn set_visible(&self, visible: bool) {
        self.control.log(MAIN).shown.set(visible);
        self.control.send(Event::VisibilityChanged {
            window: MAIN,
            visible,
        });
    }

    fn input(&self, event: InputEvent) {
        self.control.send(Event::Input {
            window: MAIN,
            event,
        });
    }

    fn key(&self, key: Key) {
        self.input(InputEvent::Key {
            pressed: true,
            key,
            modifiers: Modifiers::default(),
            repeat: false,
        });
    }

    fn click(&self, position: (f32, f32)) {
        for pressed in [true, false] {
            self.input(InputEvent::PointerButton {
                pressed,
                position,
                button: PointerButton::Left,
                clicks: 1,
                modifiers: Modifiers::default(),
                source: elg_app::PointerSource::Mouse,
            });
        }
    }
}

/// Waits for something, and does something once it is so.
type Step = (Box<dyn Fn(&Seen) -> bool>, Box<dyn Fn(&Seen)>);

fn step(when: impl Fn(&Seen) -> bool + 'static, then: impl Fn(&Seen) + 'static) -> Step {
    (Box::new(when), Box::new(then))
}

struct Scripted {
    inner: ViewContent,
    seen: Rc<Seen>,
    steps: Vec<Step>,
    quit: Box<dyn Fn()>,
}

/// The rectangles of one colour that commands draw, in order.
fn rects(commands: &[Command], into: &mut Vec<(Color, Rect)>) {
    for command in commands {
        match command {
            Command::Rect(rect) => {
                if let ShapeStyle::Color(color) = rect.fill {
                    into.push((color, rect.rect));
                }
            }
            Command::Clip(clip) => rects(&clip.children, into),
            Command::Layer(layer) => rects(&layer.children, into),
            _ => {}
        }
    }
}

impl WindowContent for Scripted {
    fn build(&mut self, request: &FrameRequest) -> Built {
        let built = self.inner.build(request);
        let mut drawn = Vec::new();

        rects(&built.scene.commands, &mut drawn);
        *self.seen.drawn.borrow_mut() = drawn;

        built
    }

    fn input(&mut self, window: &WindowHandle, event: &InputEvent) -> bool {
        self.inner.input(window, event)
    }

    fn update(&mut self, window: &WindowHandle) -> bool {
        let at = self.seen.step.get();

        match self.steps.get(at) {
            Some((when, then)) => {
                if when(&self.seen) {
                    then(&self.seen);
                    self.seen.step.set(at + 1);
                }
            }
            None => (self.quit)(),
        }

        self.seen.control.send(Event::Wake);

        self.inner.update(window)
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }

    fn sheet_since(&self, since: u64) -> Option<elg_ui::SheetInFront> {
        self.inner.sheet_since(since)
    }

    fn set_inlays(&mut self, inlays: Vec<elg_ui::Inlay>) {
        self.inner.set_inlays(inlays);
    }
}

/// Shows `view` in a window of 400 by 300 whose popups have windows of their own, and goes through `steps`.
fn go_through(view: View, prepare: impl FnOnce(&Control), steps: Vec<Step>) -> Rc<Control> {
    let mut h = Harness::new();

    h.control.popups_supported.set(true);
    prepare(&h.control);
    h.app.set_fonts(test_fonts());

    let (handle, send, count) = (h.app.handle(), h.control.sender(), steps.len());
    let seen = Rc::new(Seen {
        control: h.control.clone(),
        drawn: Rc::default(),
        step: Cell::new(0),
    });

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        send(Event::Quit);
    });

    h.control.send(Event::Wake);
    h.app.window(
        WindowDesc::new("Behind a sheet").size(400, 300),
        Scripted {
            inner: ViewContent::new(view),
            seen: seen.clone(),
            steps,
            quit: Box::new(move || handle.quit()),
        },
    );

    h.run().expect("the run ends well");

    assert_eq!(
        seen.step.get(),
        count,
        "a step waits for what does not come"
    );

    h.control
}

/// A view with something floating near it, and a sheet over the window.
struct Scene {
    floats: State<bool>,
    sheet: State<bool>,
    color: State<u32>,
    /// How many times the content that floats was made.
    made: Rc<Cell<u32>>,
    /// The keys that it and the sheet were given.
    keys: Rc<Cell<(u32, u32)>>,
    /// The presses on what is behind both.
    presses: Rc<Cell<u32>>,
}

impl Scene {
    fn new() -> Self {
        Self {
            floats: State::new(false),
            sheet: State::new(false),
            color: State::new(PANEL),
            made: Rc::default(),
            keys: Rc::default(),
            presses: Rc::default(),
        }
    }

    fn view(&self, motion: PopupMotion) -> View {
        let (color, made, presses) = (self.color, self.made.clone(), self.presses.clone());
        let (floating, sheet) = (self.keys.clone(), self.keys.clone());
        let near = Rectangle
            .fill(Color::hex(0xFFFFFF))
            .frame(50.0, 20.0)
            .floating(
                self.floats.binding(),
                move || {
                    let keys = floating.clone();

                    made.set(made.get() + 1);

                    Rectangle
                        .fill(move || ShapeStyle::Color(Color::hex(color.get())))
                        .frame(80.0, 40.0)
                        // Which makes it take the focus.
                        .on_text_input(|_| true)
                        .on_key(move |_| {
                            keys.set((keys.get().0 + 1, keys.get().1));

                            true
                        })
                        .focused(State::new(true).binding())
                },
                FloatingOptions::default(),
            );

        ZStack::new()
            .child(
                Rectangle
                    .fill(Color::hex(BEHIND))
                    .frame(400.0, 300.0)
                    .on_click(move |_| presses.set(presses.get() + 1)),
            )
            .child(near)
            .sheet_with(
                self.sheet.binding(),
                move || {
                    let keys = sheet.clone();
                    // A sheet takes the focus from what had it as it opens, and what is in it gets it after that.
                    let focus = State::new(false);

                    Rectangle
                        .fill(Color::hex(SHEET))
                        .frame(60.0, 30.0)
                        // Which makes it take the focus.
                        .on_text_input(|_| true)
                        .on_key(move |event| {
                            keys.set((keys.get().0, keys.get().1 + 1));

                            event.key != Key::Escape
                        })
                        .focused(focus.binding())
                        .on_appear(move || focus.set(true))
                },
                move |options| options.motion(motion).scrim(Color::hex(SCRIM)),
            )
            .into_view()
    }
}

#[test]
fn a_popup_is_shown_in_its_window_under_a_sheet_and_in_its_own_again_after_it() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let scene = Scene::new();
    let (floats, sheet, made) = (scene.floats, scene.sheet, scene.made.clone());
    let place = Rc::new(Cell::new(None));
    let noted = place.clone();
    let of = |keys: &Rc<Cell<(u32, u32)>>| keys.clone();
    let (first, second, third, last) = (
        of(&scene.keys),
        of(&scene.keys),
        of(&scene.keys),
        of(&scene.keys),
    );

    let control = go_through(
        scene.view(PopupMotion::none()),
        |_| {},
        vec![
            step(|_| true, move |_| floats.set(true)),
            step(
                |seen| seen.popup_shows(0),
                move |seen| {
                    assert_eq!(seen.find(PANEL), None, "it is in its own window only");
                    sheet.set(true);
                },
            ),
            step(
                |seen| !seen.popup_shows(0),
                move |seen| {
                    assert!(seen.draws(&[BEHIND, PANEL, SCRIM, SHEET]));
                    noted.set(seen.find(PANEL).map(|found| found.1));
                    seen.key(Key::Letter('A'));
                },
            ),
            // The keys are the sheet's, and so is Escape.
            step(
                move |_| first.get().1 > 0,
                move |seen| {
                    assert_eq!(second.get().0, 0);
                    seen.key(Key::Escape);
                },
            ),
            step(
                |seen| seen.popup_shows(0) && seen.find(PANEL).is_none(),
                move |seen| {
                    assert!(!sheet.get() && floats.get());
                    seen.key(Key::Letter('A'));
                },
            ),
            // They are its own again, and then Escape closes it.
            step(
                move |_| third.get().0 > 0,
                |seen| {
                    seen.key(Key::Escape);
                },
            ),
            step(|seen| !seen.control.destroyed.borrow().is_empty(), |_| {}),
        ],
    );

    assert!(!floats.get());
    assert_eq!(made.get(), 1, "its content is the same all the time");
    assert_eq!(control.popup_windows.borrow().len(), 1);
    assert_eq!(last.get().0, 1);

    // Where its own window had it: 14 points within the frame that this was given.
    let (_, (x, y, ..)) = control.popup_frames.borrow()[0];
    let place = place.get().expect("the window drew it");

    assert_eq!(
        (place.x, place.y, place.width, place.height),
        ((x + 14.0).round(), (y + 14.0).round(), 80.0, 40.0)
    );
}

#[test]
fn what_changes_in_a_popup_behind_a_sheet_is_seen_and_it_can_close_there() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let scene = Scene::new();
    let (floats, sheet, color) = (scene.floats, scene.sheet, scene.color);

    go_through(
        scene.view(PopupMotion::none()),
        |_| {},
        vec![
            step(|_| true, move |_| floats.set(true)),
            step(|seen| seen.popup_shows(0), move |_| sheet.set(true)),
            step(|seen| !seen.popup_shows(0), move |_| color.set(CHANGED)),
            step(
                |seen| seen.draws(&[BEHIND, CHANGED, SCRIM, SHEET]),
                move |_| floats.set(false),
            ),
            step(
                |seen| seen.find(CHANGED).is_none(),
                move |seen| {
                    assert_eq!(seen.control.destroyed.borrow().len(), 1);
                    assert!(sheet.get() && seen.draws(&[BEHIND, SCRIM, SHEET]));
                },
            ),
        ],
    );
}

#[test]
fn a_popup_goes_back_once_the_sheet_has_faded_and_a_press_on_it_until_then_does_nothing() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let scene = Scene::new();
    let (floats, sheet, presses) = (scene.floats, scene.sheet, scene.presses.clone());
    let closed = Rc::new(Cell::new(None));
    let (closing, faded) = (closed.clone(), closed);
    let motion = PopupMotion::new(Transition::opacity(), Animation::linear(0.4));

    go_through(
        scene.view(motion),
        |_| {},
        vec![
            step(|_| true, move |_| floats.set(true)),
            step(|seen| seen.popup_shows(0), move |_| sheet.set(true)),
            step(
                |seen| !seen.popup_shows(0),
                move |_| {
                    closing.set(Some(Instant::now()));
                    sheet.set(false);
                },
            ),
            step(
                move |_| !sheet.get(),
                |seen| {
                    let place = seen.find(PANEL).expect("the window still shows it").1;

                    seen.click((place.x + place.width / 2.0, place.y + place.height / 2.0));
                },
            ),
            step(
                |seen| seen.popup_shows(0),
                move |seen| {
                    let took = faded.get().expect("it was closed").elapsed();

                    assert!(took >= Duration::from_millis(400), "{took:?}");
                    assert!(floats.get(), "the press was not outside of it");
                    assert_eq!(presses.get(), 0, "nor for what is behind it");
                    seen.click((10.0, 290.0));
                },
            ),
            step(move |_| !floats.get(), |_| {}),
        ],
    );
}

#[test]
fn a_popup_of_a_sheet_keeps_its_window_until_another_sheet_opens() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let (first, second, floats) = (State::new(true), State::new(false), State::new(false));
    let view = Rectangle
        .fill(Color::hex(BEHIND))
        .frame(400.0, 300.0)
        .sheet_with(
            first.binding(),
            move || {
                Rectangle
                    .fill(Color::hex(SHEET))
                    .frame(60.0, 30.0)
                    .floating(
                        floats.binding(),
                        || Rectangle.fill(Color::hex(PANEL)).frame(80.0, 40.0),
                        FloatingOptions::default(),
                    )
            },
            |options| options.motion(PopupMotion::none()),
        )
        .sheet_with(
            second.binding(),
            || Rectangle.fill(Color::hex(SECOND)).frame(60.0, 30.0),
            |options| options.motion(PopupMotion::none()).scrim(Color::hex(SCRIM)),
        )
        .into_view();
    let since = Rc::new(Cell::new(None));
    let (opened, waited) = (since.clone(), since);

    go_through(
        view,
        |_| {},
        vec![
            step(|seen| seen.draws(&[SHEET]), move |_| floats.set(true)),
            step(
                |seen| seen.popup_shows(0),
                move |_| opened.set(Some(Instant::now())),
            ),
            step(
                move |_| {
                    waited
                        .get()
                        .is_some_and(|since: Instant| since.elapsed().as_millis() > 200)
                },
                move |seen| {
                    assert!(seen.popup_shows(0) && seen.find(PANEL).is_none());
                    second.set(true);
                },
            ),
            step(
                |seen| !seen.popup_shows(0),
                move |seen| {
                    assert!(seen.draws(&[BEHIND, SHEET, PANEL, SCRIM, SECOND]));
                    // The sheet that it belongs to goes, and it with that.
                    first.set(false);
                },
            ),
            step(
                |seen| seen.find(PANEL).is_none(),
                move |seen| {
                    assert!(!floats.get());
                    assert_eq!(seen.control.destroyed.borrow().len(), 1);
                },
            ),
        ],
    );
}

#[test]
fn a_menu_near_a_popup_goes_behind_the_sheet_with_it() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let (outer, inner, sheet) = (State::new(false), State::new(false), State::new(false));
    let near = Rectangle
        .fill(Color::hex(0xFFFFFF))
        .frame(50.0, 20.0)
        .floating(
            outer.binding(),
            move || {
                Rectangle
                    .fill(Color::hex(PANEL))
                    .frame(80.0, 40.0)
                    .floating(
                        inner.binding(),
                        || Rectangle.fill(Color::hex(CHANGED)).frame(30.0, 10.0),
                        FloatingOptions::default(),
                    )
            },
            FloatingOptions::default(),
        );
    let view = ZStack::new()
        .child(Rectangle.fill(Color::hex(BEHIND)).frame(400.0, 300.0))
        .child(near)
        .sheet_with(
            sheet.binding(),
            || Rectangle.fill(Color::hex(SHEET)).frame(60.0, 30.0),
            |options| options.motion(PopupMotion::none()).scrim(Color::hex(SCRIM)),
        )
        .into_view();

    go_through(
        view,
        |_| {},
        vec![
            step(|_| true, move |_| outer.set(true)),
            step(|seen| seen.popup_shows(0), move |_| inner.set(true)),
            step(|seen| seen.popup_shows(1), move |_| sheet.set(true)),
            step(
                |seen| !seen.popup_shows(0) && !seen.popup_shows(1),
                move |seen| {
                    assert!(seen.draws(&[BEHIND, PANEL, CHANGED, SCRIM, SHEET]));

                    let (panel, inner) = (seen.find(PANEL), seen.find(CHANGED));
                    let (panel, inner) = (panel.expect("there").1, inner.expect("there").1);

                    // Under the one that it is near, from its middle.
                    assert!(inner.y >= panel.y + panel.height, "{panel:?} {inner:?}");
                    assert!(inner.x >= panel.x && inner.x < panel.x + panel.width);
                    sheet.set(false);
                },
            ),
            step(
                |seen| seen.popup_shows(0) && seen.popup_shows(1) && seen.find(CHANGED).is_none(),
                move |seen| {
                    assert!(outer.get() && inner.get());
                    assert!(seen.control.destroyed.borrow().is_empty());
                },
            ),
        ],
    );
}

#[test]
fn a_popup_whose_sheet_closes_while_the_window_cannot_be_seen_closes_too() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let scene = Scene::new();
    let (floats, sheet) = (scene.floats, scene.sheet);

    let control = go_through(
        scene.view(PopupMotion::none()),
        |_| {},
        vec![
            step(|_| true, move |_| floats.set(true)),
            step(|seen| seen.popup_shows(0), move |_| sheet.set(true)),
            step(|seen| !seen.popup_shows(0), |seen| seen.set_visible(false)),
            step(
                |_| true,
                move |seen| {
                    assert!(floats.get() && seen.control.destroyed.borrow().is_empty());
                    sheet.set(false);
                },
            ),
            step(|seen| !seen.control.destroyed.borrow().is_empty(), |_| {}),
        ],
    );
    let popup = control.popup_windows.borrow()[0].0;

    assert!(!floats.get(), "its views know");
    assert_eq!(
        control.log(popup).shown_count.get(),
        1,
        "it did not come back over what is there now"
    );
}

#[test]
fn a_popup_behind_a_sheet_comes_back_though_the_window_was_minimized_meanwhile() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let scene = Scene::new();
    let (floats, sheet) = (scene.floats, scene.sheet);

    go_through(
        scene.view(PopupMotion::none()),
        |_| {},
        vec![
            step(|_| true, move |_| floats.set(true)),
            step(|seen| seen.popup_shows(0), move |_| sheet.set(true)),
            step(|seen| !seen.popup_shows(0), |seen| seen.set_visible(false)),
            step(|_| true, |seen| seen.set_visible(true)),
            step(|_| true, move |_| sheet.set(false)),
            step(
                |seen| seen.popup_shows(0) && seen.find(PANEL).is_none(),
                move |seen| {
                    assert!(floats.get());
                    assert!(seen.control.destroyed.borrow().is_empty());
                },
            ),
        ],
    );
}

#[test]
fn a_menu_behind_a_sheet_stays_as_the_window_changes_and_as_another_opens_in_the_sheet() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let sheet = State::new(false);
    let button = |title: &'static str| {
        MenuButton::new(title, || {
            Menu::new().child(MenuItem::new("Item", || {})).into_view()
        })
    };
    let view = ZStack::new()
        .child(Rectangle.fill(Color::hex(BEHIND)).frame(400.0, 300.0))
        .child(button("Behind"))
        .sheet_with(
            sheet.binding(),
            move || button("In front"),
            |options| options.motion(PopupMotion::none()),
        )
        .into_view();
    let gone = |seen: &Seen| seen.control.destroyed.borrow().clone();

    go_through(
        view,
        |_| {},
        vec![
            step(|_| true, |seen| seen.click((200.0, 150.0))),
            step(|seen| seen.popup_shows(0), move |_| sheet.set(true)),
            step(
                |seen| !seen.popup_shows(0),
                move |seen| {
                    assert_eq!(gone(seen), []);
                    seen.control.send(Event::Moved(MAIN));
                    seen.control.resize(MAIN, (440, 320));
                },
            ),
            // The sheet is in the middle, and the button in the middle of that.
            step(
                |_| true,
                move |seen| {
                    assert_eq!(gone(seen), [], "it stays as a popover does");
                    seen.click((220.0, 160.0));
                },
            ),
            step(
                |seen| seen.popup(1).is_some() && seen.popup_shows(1),
                move |seen| {
                    assert_eq!(gone(seen), [], "the menus of the sheet are its own");
                    seen.key(Key::Escape);
                },
            ),
            step(
                move |seen| !gone(seen).is_empty(),
                move |seen| {
                    assert_eq!(gone(seen), [seen.popup(1).expect("it was made")]);
                    sheet.set(false);
                },
            ),
            step(
                |seen| seen.popup_shows(0),
                move |seen| assert_eq!(gone(seen).len(), 1),
            ),
        ],
    );
}

#[test]
fn a_popup_that_cannot_be_hidden_stays_as_it_is() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let scene = Scene::new();
    let (floats, sheet) = (scene.floats, scene.sheet);
    let since = Rc::new(Cell::new(None));
    let (opened, waited) = (since.clone(), since);

    go_through(
        scene.view(PopupMotion::none()),
        |control| control.initial_cannot_hide.set(true),
        vec![
            step(|_| true, move |_| floats.set(true)),
            step(|seen| seen.popup_shows(0), move |_| sheet.set(true)),
            step(
                |seen| seen.draws(&[BEHIND, SCRIM, SHEET]),
                move |_| opened.set(Some(Instant::now())),
            ),
            step(
                move |_| {
                    waited
                        .get()
                        .is_some_and(|since: Instant| since.elapsed().as_millis() > 200)
                },
                |seen| assert!(seen.popup_shows(0) && seen.find(PANEL).is_none()),
            ),
        ],
    );
}

#[test]
fn a_field_in_a_popup_gives_the_text_input_to_a_field_in_the_sheet_and_gets_it_back() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let (floats, sheet) = (State::new(false), State::new(false));
    let (near_text, sheet_text) = (State::new(String::new()), State::new(String::new()));
    // The window has a field with focus as well, all along.
    let (main_text, main_focus) = (State::new(String::new()), State::new(false));
    let field = |text: State<String>| {
        move || {
            let focus = State::new(false);

            TextField::new("", text.binding())
                .focused(focus.binding())
                .on_appear(move || focus.set(true))
                .frame(90.0, 30.0)
        }
    };
    let near = Rectangle
        .fill(Color::hex(0xFFFFFF))
        .frame(50.0, 20.0)
        .floating(
            floats.binding(),
            field(near_text),
            FloatingOptions::default(),
        );
    let view = ZStack::new()
        .child(Rectangle.fill(Color::hex(BEHIND)).frame(400.0, 300.0))
        .child(near)
        .child(
            TextField::new("", main_text.binding())
                .focused(main_focus.binding())
                .on_appear(move || main_focus.set(true))
                .frame(90.0, 30.0),
        )
        .sheet_with(sheet.binding(), field(sheet_text), |options| {
            options.motion(PopupMotion::none())
        })
        .into_view();
    let typed =
        |text: &'static str| move |seen: &Seen| seen.input(InputEvent::TextCommit(text.into()));

    let control = go_through(
        view,
        |_| {},
        vec![
            step(move |_| main_focus.get(), typed("m")),
            step(move |_| main_text.get() == "m", move |_| floats.set(true)),
            step(|seen| seen.popup_shows(0), typed("a")),
            step(move |_| near_text.get() == "a", move |_| sheet.set(true)),
            step(|seen| !seen.popup_shows(0), typed("b")),
            step(
                move |_| sheet_text.get() == "b",
                move |seen| {
                    let log = seen.control.log(MAIN);

                    assert_eq!(near_text.get(), "a");
                    assert_ne!(
                        log.text_input.borrow().last().map(String::as_str),
                        Some("stop"),
                        "the field in the sheet has it"
                    );
                    sheet.set(false);
                },
            ),
            step(|seen| seen.popup_shows(0), typed("c")),
            step(
                move |_| near_text.get() == "ac",
                move |_| {
                    assert_eq!((main_text.get().as_str(), main_focus.get()), ("m", true));
                    floats.set(false);
                },
            ),
            // The popup is gone, and what is typed is for the window again.
            step(
                |seen| !seen.control.destroyed.borrow().is_empty(),
                typed("n"),
            ),
            step(move |_| main_text.get() == "mn", |_| {}),
        ],
    );
    let log = control.log(MAIN);
    let asked = log.text_input.borrow();
    let last = |what: &str| asked.iter().rposition(|asked| asked.starts_with(what));

    assert!(last("start") > last("stop"), "{asked:?}");
}
