//! What an app says of the frame of a window reaches the platform as it was said.

mod common;

use common::*;
use elg_app::{
    Backend, Built, FrameRequest, InputEvent, Modifiers, OffscreenBackend, TitleBar, ViewContent,
    WindowContent, WindowDesc, WindowHandle, WindowMaterial,
};
use elg_paint::Color;
use elg_platform::{Event, PointerButton, WindowId};
use elg_reactive::Scope;
use elg_render::{FrameMailbox, RenderCommand, RenderThread};
use elg_ui::{
    EventExt, HStack, IntoView, LayoutExt, Rectangle, ShapeExt, Spacer, VStack, WindowControls,
    WindowControlsStyle, WindowRef,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

#[test]
fn the_title_bar_and_what_shows_through_are_given_to_the_platform_and_a_plain_window_has_none_of_it()
 {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let seen = Rc::new(Seen::default());
    let handle = h.app.handle();
    let frames = Rc::new(Cell::new(0));
    let counted = frames.clone();

    h.app.window(
        WindowDesc::new("Plain").size(60, 40),
        Counting::new(seen.clone(), move |_, _| {
            counted.set(counted.get() + 1);
            handle.quit();

            false
        }),
    );
    h.app.window(
        WindowDesc::new("Custom")
            .size(60, 40)
            .title_bar(TitleBar::Hidden)
            .transparent(true)
            .material(WindowMaterial::Mica),
        Counting::new(seen, |_, _| false),
    );

    assert!(h.run().is_ok());

    let descs = h.control.descs.borrow().clone();

    assert_eq!(descs.len(), 2);
    assert_eq!(
        (descs[0].title_bar, descs[0].transparent, descs[0].material),
        (TitleBar::System, false, WindowMaterial::None)
    );
    assert_eq!(
        (descs[1].title_bar, descs[1].transparent, descs[1].material),
        (TitleBar::Hidden, true, WindowMaterial::Mica)
    );
}

/// What a window says of itself in each frame: maximized, active, and its title bar. The test sends
/// what the platform reports between frames, and the effect records every run.
#[test]
fn a_view_reads_whether_its_window_is_maximized_and_active_and_follows_the_platform() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let record = reads.clone();
    let scope = Rc::new(Scope::new());
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let title_bars = Rc::new(RefCell::new(Vec::new()));
    let bars = title_bars.clone();

    h.app.window(
        WindowDesc::new("Facts")
            .size(60, 40)
            .title_bar(TitleBar::Integrated),
        Counting::new(Rc::default(), move |number, request| {
            let window = request.window.clone();

            match number {
                1 => {
                    bars.borrow_mut().push(window.title_bar());

                    let record = record.clone();
                    let reading = window.clone();

                    scope.run(|| {
                        elg_reactive::effect(move || {
                            record
                                .borrow_mut()
                                .push((reading.is_maximized(), reading.is_active()));
                        });
                    });

                    control.send(Event::MaximizedChanged {
                        window: WindowId(1),
                        maximized: true,
                    });
                    window.request_frame();
                }
                2 => {
                    control.send(Event::FocusChanged {
                        window: WindowId(1),
                        focused: true,
                    });
                    window.request_frame();
                }
                3 => {
                    control.send(Event::MaximizedChanged {
                        window: WindowId(1),
                        maximized: false,
                    });
                    window.request_frame();
                }
                4 => {
                    control.send(Event::MaximizedChanged {
                        window: WindowId(1),
                        maximized: true,
                    });
                    window.request_frame();
                }
                5 => {
                    window.close();
                    window.request_frame();
                }
                _ => handle.quit(),
            }

            false
        }),
    );

    assert!(h.run().is_ok());

    // Not maximized and not active at first; each report is one run of the effect, and the window
    // going is one more, which leaves both false.
    assert_eq!(
        *reads.borrow(),
        vec![
            (false, false),
            (true, false),
            (true, true),
            (false, true),
            (true, true),
            (false, false)
        ]
    );
    assert_eq!(*title_bars.borrow(), vec![TitleBar::Integrated]);
}

#[test]
fn a_view_reads_where_the_controls_of_the_system_are_and_follows_them_and_a_window_that_asked_for_a_place_says_so()
 {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let record = reads.clone();
    let scope = Rc::new(Scope::new());
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let traffic_lights = elg_geometry::Rect::new(20.0, 12.0, 54.0, 14.0);
    let moved = elg_geometry::Rect::new(30.0, 30.0, 54.0, 14.0);

    h.app.window(
        WindowDesc::new("Controls")
            .size(60, 40)
            .title_bar(TitleBar::Integrated)
            .system_controls_position(20.0, 12.0),
        Counting::new(Rc::default(), move |number, request| {
            let window = request.window.clone();

            match number {
                1 => {
                    let record = record.clone();
                    let reading = window.clone();
                    // As a view has the window, which says the same.
                    let from_a_view = WindowRef::new(Rc::new(window.clone()));

                    scope.run(|| {
                        elg_reactive::effect(move || {
                            let frame = from_a_view.system_controls_frame();

                            assert_eq!(frame, reading.system_controls_frame());
                            record.borrow_mut().push(frame);
                        });
                    });

                    control.log(WindowId(1)).system_controls.set(traffic_lights);
                    window.request_frame();
                }
                2 => {
                    control.log(WindowId(1)).system_controls.set(moved);
                    window.request_frame();
                }
                3 => {
                    // The same again is not a change.
                    control.log(WindowId(1)).system_controls.set(moved);
                    window.request_frame();
                }
                _ => handle.quit(),
            }

            false
        }),
    );

    assert!(h.run().is_ok());

    // Empty at first, then where they are, then where they moved: each change is one run, and the
    // same again is none. The window going is one more, which leaves them empty.
    assert_eq!(
        *reads.borrow(),
        vec![
            elg_geometry::Rect::default(),
            traffic_lights,
            moved,
            elg_geometry::Rect::default()
        ]
    );
    assert_eq!(
        h.control.descs.borrow()[0].system_controls_position,
        Some((20.0, 12.0))
    );
}

#[test]
fn the_first_frame_of_a_window_leaves_room_for_the_controls_of_the_system() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let traffic_lights = elg_geometry::Rect::new(20.0, 12.0, 54.0, 14.0);
    let seen = Rc::new(Cell::new(None));
    let noted = seen.clone();

    h.control.initial_system_controls.set(traffic_lights);
    h.app.window(
        WindowDesc::new("First")
            .size(60, 40)
            .title_bar(TitleBar::Integrated),
        Counting::new(Rc::default(), move |number, request| {
            if number == 1 {
                noted.set(Some(request.window.system_controls_frame()));
            }

            handle.quit();

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(seen.get(), Some(traffic_lights));
}

#[test]
fn a_window_that_did_not_ask_for_integrated_controls_asks_the_platform_for_no_place_and_is_not_asked_about_them()
 {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let seen = Rc::new(RefCell::new(None));
    let noted = seen.clone();

    h.app.window(
        WindowDesc::new("System").size(60, 40),
        Counting::new(Rc::default(), move |number, request| {
            if number == 1 {
                // The platform says there are controls, which this window has no say in.
                control
                    .log(WindowId(1))
                    .system_controls
                    .set(elg_geometry::Rect::new(1.0, 1.0, 1.0, 1.0));
                request.window.request_frame();
            } else {
                *noted.borrow_mut() = Some(request.window.system_controls_frame());
                handle.quit();
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(*seen.borrow(), Some(elg_geometry::Rect::default()));
    assert_eq!(h.control.descs.borrow()[0].system_controls_position, None);
}

#[test]
fn a_handle_to_no_window_is_not_maximized_nor_active_and_has_the_system_frame() {
    let none = WindowHandle::none();

    assert_eq!(none.system_controls_frame(), elg_geometry::Rect::default());

    assert!(!none.is_maximized());
    assert!(!none.is_active());
    assert_eq!(none.title_bar(), TitleBar::System);
}

/// A backend that is the offscreen one and notes which windows it was told were see-through, in the
/// order it was told.
struct Noting {
    inside: OffscreenBackend,
    told: Rc<RefCell<Vec<bool>>>,
}

impl Backend for Noting {
    unsafe fn start(
        &mut self,
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        first: (elg_render::WindowId, &dyn elg_platform::Window),
        see_through: bool,
    ) -> Result<RenderThread, elg_render::StartError> {
        self.told.borrow_mut().push(see_through);

        // SAFETY: upheld by `Backend::start`'s caller contract.
        unsafe { self.inside.start(mailbox, first, see_through) }
    }

    unsafe fn add_window(
        &mut self,
        id: elg_render::WindowId,
        window: &dyn elg_platform::Window,
        see_through: bool,
    ) -> Result<RenderCommand, elg_core::Error> {
        self.told.borrow_mut().push(see_through);

        // SAFETY: upheld by `Backend::add_window`'s caller contract.
        unsafe { self.inside.add_window(id, window, see_through) }
    }
}

#[test]
fn the_renderer_is_told_which_windows_are_see_through_the_first_and_those_added_after() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let told = Rc::new(RefCell::new(Vec::new()));
    let (inside, _) = OffscreenBackend::new(elg_render::gpu::GpuOptions::from_env());
    let seen = Rc::new(Seen::default());

    h.app.window(
        WindowDesc::new("A").size(60, 40).transparent(true),
        Counting::new(seen.clone(), |_, _| false),
    );
    h.app.window(
        WindowDesc::new("B").size(60, 40),
        Counting::new(seen.clone(), move |_, _| {
            handle.quit();

            false
        }),
    );
    h.app.window(
        WindowDesc::new("C").size(60, 40).transparent(true),
        Counting::new(seen, |_, _| false),
    );

    let backend = Noting {
        inside,
        told: told.clone(),
    };

    assert!(h.run_on(Box::new(backend)).is_ok());
    assert_eq!(*told.borrow(), vec![true, false, true]);
}

/// What a test does as a frame is built.
type Step = Box<dyn FnMut(&Control)>;

/// What a run of a framed window left: what the platform was asked to move or resize by, what the
/// content heard of the buttons, the cursors it was given, and the requests of the title bar.
type Left = (
    Vec<String>,
    Vec<String>,
    Vec<elg_platform::Cursor>,
    Vec<&'static str>,
);

/// A view window whose frame is the app's, and the steps of a test: each is run as a frame is built
/// and sends what the user does.
struct Framed {
    inner: ViewContent,
    steps: Vec<Step>,
    control: Rc<Control>,
    handle: elg_app::AppHandle,
    pressed: Rc<RefCell<Vec<String>>>,
}

impl WindowContent for Framed {
    fn build(&mut self, request: &FrameRequest) -> Built {
        let built = self.inner.build(request);

        if self.steps.is_empty() {
            self.handle.quit();
        } else {
            let mut step = self.steps.remove(0);

            step(&self.control);
            request.window.request_frame();
        }

        built
    }

    fn input(&mut self, window: &WindowHandle, event: &InputEvent) -> bool {
        if let InputEvent::PointerButton { pressed, .. } = event {
            self.pressed.borrow_mut().push(format!("pressed {pressed}"));
        }

        self.inner.input(window, event)
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }

    fn drags_window_at(&self, point: elg_geometry::Point) -> bool {
        self.inner.drags_window_at(point)
    }

    fn cursor(&self) -> Option<elg_platform::Cursor> {
        self.inner.cursor()
    }
}

fn pointer(control: &Control, x: f32, y: f32) {
    control.send(Event::Input {
        window: WindowId(1),
        event: InputEvent::PointerMoved {
            position: (x, y),
            modifiers: Modifiers::default(),
            source: elg_app::PointerSource::Mouse,
        },
    });
}

fn press(control: &Control, x: f32, y: f32, clicks: u32, pressed: bool) {
    control.send(Event::Input {
        window: WindowId(1),
        event: InputEvent::PointerButton {
            pressed,
            position: (x, y),
            button: PointerButton::Left,
            clicks,
            modifiers: Modifiers::default(),
            source: elg_app::PointerSource::Mouse,
        },
    });
}

/// Runs a window of 60 by 40 points with a drag area above and plain content under it, with
/// `title_bar`, and says what it was asked to do, what the content heard of the buttons, and the
/// cursors it was given.
fn run_framed(title_bar: TitleBar, steps: Vec<Step>) -> Left {
    let mut h = Harness::new();
    let pressed = Rc::new(RefCell::new(Vec::new()));
    let view = VStack::new()
        .spacing(0.0)
        .child(
            Rectangle
                .fill(Color::hex(0xFF3B30))
                .window_drag_area(true)
                .frame(60.0, 20.0),
        )
        .child(Rectangle.fill(Color::hex(0x34C759)).frame(60.0, 20.0));

    h.app.window(
        WindowDesc::new("Framed").size(60, 40).title_bar(title_bar),
        Framed {
            inner: ViewContent::new(view.into_view()),
            steps,
            control: h.control.clone(),
            handle: h.app.handle(),
            pressed: pressed.clone(),
        },
    );

    assert!(h.run().is_ok());

    let log = h.control.log(WindowId(1));
    let drags = log.drags.borrow().clone();
    let cursors = log.cursors.borrow().clone();
    let chrome = log.chrome_requests.borrow().clone();
    let heard = pressed.borrow().clone();

    (drags, heard, cursors, chrome)
}

#[test]
fn a_double_press_on_a_drag_area_does_what_the_person_set_for_a_title_bar() {
    use elg_platform::controls::DoubleClick;

    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let double = |setting: DoubleClick| -> Left {
        let steps: Vec<Step> = vec![
            Box::new(move |c| c.log(WindowId(1)).double_click.set(setting)),
            Box::new(|c| press(c, 30.0, 12.0, 2, true)),
        ];

        run_framed(TitleBar::Hidden, steps)
    };

    let (drags, _, _, chrome) = double(DoubleClick::Minimize);

    assert_eq!(chrome, ["minimize"]);
    assert!(drags.is_empty(), "it is not a move: {drags:?}");

    let (drags, heard, _, chrome) = double(DoubleClick::Nothing);

    assert!(
        chrome.is_empty() && drags.is_empty(),
        "{chrome:?} {drags:?}"
    );
    assert!(heard.is_empty(), "the press is still not the content's");

    let (_, _, _, chrome) = double(DoubleClick::Maximize);

    assert_eq!(chrome, ["toggle maximize"]);
}

#[test]
fn a_press_on_a_drag_area_or_an_edge_of_a_window_with_no_frame_is_the_window_systems_and_not_the_contents()
 {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let steps: Vec<Step> = vec![
        // On the drag area, and its release.
        Box::new(|c| press(c, 30.0, 12.0, 1, true)),
        Box::new(|c| press(c, 30.0, 12.0, 1, false)),
        // On the plain content under it, which is the content's.
        Box::new(|c| press(c, 30.0, 30.0, 1, true)),
        Box::new(|c| press(c, 30.0, 30.0, 1, false)),
        // At the left edge, and the top left corner.
        Box::new(|c| press(c, 2.0, 30.0, 1, true)),
        Box::new(|c| press(c, 2.0, 30.0, 1, false)),
        Box::new(|c| press(c, 1.0, 1.0, 1, true)),
        Box::new(|c| press(c, 1.0, 1.0, 1, false)),
        // Twice on the drag area.
        Box::new(|c| press(c, 30.0, 12.0, 2, true)),
    ];

    let (drags, heard, _, chrome) = run_framed(TitleBar::Hidden, steps);

    assert_eq!(drags, ["move", "Left", "TopLeft"]);
    assert_eq!(chrome, ["toggle maximize"]);
    // Only the press and the release on the plain content reached it.
    assert_eq!(heard, ["pressed true", "pressed false"]);
}

#[test]
fn a_window_with_the_frame_of_the_system_leaves_every_press_to_the_content() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let steps: Vec<Step> = vec![
        Box::new(|c| press(c, 30.0, 12.0, 1, true)),
        Box::new(|c| press(c, 2.0, 30.0, 1, true)),
    ];

    let (drags, heard, cursors, chrome) = run_framed(TitleBar::System, steps);

    assert!(drags.is_empty() && chrome.is_empty());
    assert_eq!(heard, ["pressed true", "pressed true"]);
    assert!(cursors.iter().all(|c| *c == elg_platform::Cursor::Default));
}

#[test]
fn the_pointer_shows_the_shape_of_the_edge_it_is_on_and_a_press_that_was_taken_is_forgotten() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let steps: Vec<Step> = vec![
        Box::new(|c| pointer(c, 2.0, 30.0)),
        Box::new(|c| pointer(c, 58.0, 38.0)),
        Box::new(|c| pointer(c, 30.0, 12.0)),
        // A press that the window system took, whose release never came, and then a press that
        // is the content's, with its release.
        Box::new(|c| press(c, 30.0, 12.0, 1, true)),
        Box::new(|c| press(c, 30.0, 30.0, 1, true)),
        Box::new(|c| press(c, 30.0, 30.0, 1, false)),
    ];

    let (_, heard, cursors, _) = run_framed(TitleBar::Hidden, steps);

    assert_eq!(
        cursors,
        [
            elg_platform::Cursor::ResizeHorizontal,
            elg_platform::Cursor::ResizeNwse,
            elg_platform::Cursor::Default,
        ]
    );
    assert_eq!(heard, ["pressed true", "pressed false"]);
}

#[test]
fn the_window_controls_of_a_window_with_no_title_bar_act_on_that_window() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let view = HStack::new()
        .child(WindowControls::new().style(WindowControlsStyle::Caption))
        .child(Spacer::new());
    let click = |x: f32| -> Vec<Step> {
        vec![
            Box::new(move |c| pointer(c, x, 16.0)),
            Box::new(move |c| press(c, x, 16.0, 1, true)),
            Box::new(move |c| press(c, x, 16.0, 1, false)),
        ]
    };
    let mut steps: Vec<Step> = Vec::new();

    // Minimize, then maximize.
    steps.extend(click(23.0));
    steps.extend(click(69.0));

    h.app.window(
        WindowDesc::new("Controls")
            .size(300, 32)
            .title_bar(TitleBar::Hidden),
        Framed {
            inner: ViewContent::new(view.into_view()),
            steps,
            control: h.control.clone(),
            handle: h.app.handle(),
            pressed: Rc::default(),
        },
    );

    assert!(h.run().is_ok());
    assert_eq!(
        *h.control.log(WindowId(1)).chrome_requests.borrow(),
        ["minimize", "toggle maximize"]
    );
}

#[test]
fn the_close_control_closes_the_window_and_so_ends_the_run() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let view = HStack::new()
        .child(WindowControls::new().style(WindowControlsStyle::Caption))
        .child(Spacer::new());
    let reached = Rc::new(Cell::new(false));
    let marking = reached.clone();
    let steps: Vec<Step> = vec![
        Box::new(|c| pointer(c, 115.0, 16.0)),
        Box::new(|c| press(c, 115.0, 16.0, 1, true)),
        Box::new(|c| press(c, 115.0, 16.0, 1, false)),
        // Not reached if the window closes: no frame is made for it after that.
        Box::new(move |_| marking.set(true)),
    ];

    h.app.window(
        WindowDesc::new("Controls")
            .size(300, 32)
            .title_bar(TitleBar::Hidden),
        Framed {
            inner: ViewContent::new(view.into_view()),
            steps,
            control: h.control.clone(),
            handle: h.app.handle(),
            pressed: Rc::default(),
        },
    );

    assert!(h.run().is_ok());
    assert!(h.control.destroyed.borrow().contains(&WindowId(1)));
    assert!(
        !reached.get(),
        "frames were made after the window was closed"
    );
}

#[test]
fn controls_in_a_drag_area_take_their_clicks_and_the_rest_of_the_bar_moves_the_window() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let view = HStack::new()
        .child(WindowControls::new().style(WindowControlsStyle::Caption))
        .child(Spacer::new())
        .frame(300.0, 32.0)
        .window_drag_area(true);
    let reached = Rc::new(Cell::new(false));
    let marking = reached.clone();
    let steps: Vec<Step> = vec![
        // The empty part of the bar, which moves the window.
        Box::new(|c| pointer(c, 200.0, 16.0)),
        Box::new(|c| press(c, 200.0, 16.0, 1, true)),
        Box::new(|c| press(c, 200.0, 16.0, 1, false)),
        // The close button, which is a control inside the drag area and takes its click.
        Box::new(|c| pointer(c, 115.0, 16.0)),
        Box::new(|c| press(c, 115.0, 16.0, 1, true)),
        Box::new(|c| press(c, 115.0, 16.0, 1, false)),
        Box::new(move |_| marking.set(true)),
    ];

    h.app.window(
        WindowDesc::new("Controls")
            .size(300, 32)
            .title_bar(TitleBar::Hidden),
        Framed {
            inner: ViewContent::new(view.into_view()),
            steps,
            control: h.control.clone(),
            handle: h.app.handle(),
            pressed: Rc::default(),
        },
    );

    assert!(h.run().is_ok());

    let log = h.control.log(WindowId(1));

    assert_eq!(*log.drags.borrow(), ["move"]);
    assert!(h.control.destroyed.borrow().contains(&WindowId(1)));
    assert!(!reached.get(), "the close click was taken for a move");
}
