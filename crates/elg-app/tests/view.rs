//! A window that shows a view: its frames come from the view, and a change of what the view shows
//! gets a frame by itself.

mod common;

use common::*;
use elg_app::{
    Built, FrameRequest, InputEvent, Key, Modifiers, ViewContent, WindowContent, WindowDesc,
    WindowHandle,
};
use elg_geometry::Rect;
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Cursor, Event, WindowId};
use elg_reactive::State;
use elg_render::display::{Command, Scene};
use elg_ui::{
    EventExt, GeometryExt, GeometryReader, If, IntoView, PointerStyle, Rectangle, ShapeExt, ViewExt,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

fn desc() -> WindowDesc {
    WindowDesc::new("view").size(60, 40)
}

/// What the test does as the number of the frame built, from 1, is known.
type OnBuild = Box<dyn FnMut(usize, &FrameRequest)>;

/// A view's content that notes each scene and lets the test act as frames are built and as input
/// comes.
struct Spy {
    inner: ViewContent,
    scenes: Rc<RefCell<Vec<Scene>>>,
    on_build: OnBuild,
    on_input: Box<dyn FnMut()>,
}

impl WindowContent for Spy {
    fn build(&mut self, request: &FrameRequest) -> Built {
        let built = self.inner.build(request);

        self.scenes.borrow_mut().push(built.scene.clone());

        let number = self.scenes.borrow().len();

        (self.on_build)(number, request);

        built
    }

    fn input(&mut self, window: &WindowHandle, event: &InputEvent) -> bool {
        (self.on_input)();

        // The pointer is the view's; the keys are only counted.
        match event {
            InputEvent::PointerMoved { .. } => self.inner.input(window, event),
            _ => false,
        }
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }

    fn cursor(&self) -> Option<elg_platform::Cursor> {
        self.inner.cursor()
    }
}

fn fill_of(scene: &Scene) -> ShapeStyle {
    match &scene.commands[0] {
        Command::Rect(rect) => rect.fill.clone(),
        other => panic!("not a rectangle: {other:?}"),
    }
}

fn key() -> InputEvent {
    InputEvent::Key {
        pressed: true,
        key: Key::Enter,
        modifiers: Modifiers::default(),
        repeat: false,
    }
}

#[test]
fn the_first_frame_shows_the_view_centred_on_the_themes_background() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));

    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(Rectangle.fill(Color::hex(0xFF3B30)).frame(40.0, 20.0)),
            scenes: scenes.clone(),
            on_build: Box::new(move |_, _| handle.quit()),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();

    assert_eq!(scenes.len(), 1);
    assert_eq!(scenes[0].size, elg_geometry::Size::new(60.0, 40.0));
    assert_eq!(scenes[0].scale, 1.0);
    assert_eq!(scenes[0].background, Color::hex(0xF5F5F7));
    assert_eq!(scenes[0].commands.len(), 1);

    let Command::Rect(rect) = &scenes[0].commands[0] else {
        panic!("a rectangle");
    };

    assert_eq!(rect.rect, Rect::new(10.0, 10.0, 40.0, 20.0));
    assert_eq!(rect.fill, ShapeStyle::Color(Color::hex(0xFF3B30)));
}

#[test]
fn a_change_of_what_the_view_shows_gets_a_frame_without_one_being_asked_for() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let color = State::new(Color::hex(0xFF3B30));
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let set = color;

    // A frame that is not made ends the run from outside, to fail and not to hang.
    let send = h.control.sender();

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        send(Event::Quit);
    });

    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(Rectangle.fill(color).frame(40.0, 20.0)),
            scenes: scenes.clone(),
            on_build: Box::new(move |number, _| match number {
                // After the first frame the user does something, and what it does is to change a
                // colour: nothing asks for a frame.
                1 => control.send(Event::Input {
                    window: WindowId(1),
                    event: key(),
                }),
                _ => handle.quit(),
            }),
            on_input: Box::new(move || set.set(Color::hex(0x0A84FF))),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();

    assert_eq!(scenes.len(), 2);
    assert_eq!(fill_of(&scenes[0]), ShapeStyle::Color(Color::hex(0xFF3B30)));
    assert_eq!(fill_of(&scenes[1]), ShapeStyle::Color(Color::hex(0x0A84FF)));
}

#[test]
fn a_view_that_does_not_change_gets_no_frames_after_its_first() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let send = h.control.sender();

    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(Rectangle.fill(Color::hex(0xFF3B30)).frame(40.0, 20.0)),
            scenes: scenes.clone(),
            on_build: Box::new(|_, _| {}),
            on_input: Box::new(|| {}),
        },
    );

    // The loop is left idle for a while, and then ended from outside.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        send(Event::Quit);
    });

    h.run().expect("the run ends well");

    assert_eq!(scenes.borrow().len(), 1);
}

#[test]
fn a_frame_is_made_of_the_view_each_time_the_window_needs_one() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let counted = frames.clone();

    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(Rectangle.fill(Color::hex(0xFF3B30)).frame(40.0, 20.0)),
            scenes: scenes.clone(),
            on_build: Box::new(move |number, request| {
                counted.set(number);

                if number < 3 {
                    request.window.request_frame();
                } else {
                    handle.quit();
                }
            }),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    // The same view each time, and so the same scene.
    let scenes = scenes.borrow();

    assert_eq!(frames.get(), 3);
    assert_eq!(scenes[0], scenes[2]);
}

/// Notes how many windows were destroyed when it is dropped.
struct Note {
    control: Rc<Control>,
    destroyed_at_drop: Rc<Cell<Option<usize>>>,
}

impl Drop for Note {
    fn drop(&mut self) {
        self.destroyed_at_drop
            .set(Some(self.control.destroyed.borrow().len()));
    }
}

#[test]
fn what_a_view_made_ends_while_the_window_is_still_there() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let destroyed_at_drop = Rc::new(Cell::new(None));
    let note = Note {
        control: h.control.clone(),
        destroyed_at_drop: destroyed_at_drop.clone(),
    };

    // A view that holds `note` for as long as it is mounted, and cleans up when it ends.
    let view = elg_ui::View::component(move || {
        let held = note.destroyed_at_drop.clone();

        elg_reactive::on_scope_end(move || {
            let _ = &held;
        });

        Rectangle.fill(Color::hex(0xFF3B30)).frame(40.0, 20.0)
    });

    // The Note lives in the component's closure, which the content keeps.
    let scenes = Rc::new(RefCell::new(Vec::new()));

    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(view),
            scenes,
            on_build: Box::new(move |_, _| handle.quit()),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    // The view ended with the window's content, before the window was destroyed.
    assert_eq!(destroyed_at_drop.get(), Some(0));
}

#[test]
fn text_in_the_view_is_laid_out_with_the_fonts_of_the_app_and_drawn_with_them() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));

    h.app.set_fonts(test_fonts());
    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(elg_ui::IntoView::into_view(elg_ui::Text::new("Save"))),
            scenes: scenes.clone(),
            on_build: Box::new(move |_, _| handle.quit()),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();

    assert!(
        scenes[0]
            .commands
            .iter()
            .any(|command| matches!(command, Command::Glyphs(run) if run.glyphs.len() == 4)),
        "{:?}",
        scenes[0].commands
    );
}

/// The colour of the first rectangle of the first frame of a view that is red while the window is
/// drawn with fewer effects and blue while it is not.
fn first_color(setting: elg_render::gpu::EffectsSetting) -> Color {
    use elg_render::gpu::GpuOptions;
    use elg_ui::{EnvironmentValues, FewerEffectsKey, IntoView, Prop};

    let mut h = Harness::with_options(GpuOptions {
        effects: setting,
        ..GpuOptions::from_env()
    });
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let fill = Prop::from_environment(|environment: &EnvironmentValues| {
        ShapeStyle::Color(if environment.get::<FewerEffectsKey>() {
            Color::hex(0xFF0000)
        } else {
            Color::hex(0x0000FF)
        })
    });

    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(Rectangle.fill(fill).into_view()),
            scenes: scenes.clone(),
            on_build: Box::new(move |_, _| handle.quit()),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();

    match &scenes[0].commands[0] {
        Command::Rect(rect) => match rect.fill {
            ShapeStyle::Color(color) => color,
            _ => panic!("{rect:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn views_can_tell_whether_the_window_is_drawn_with_fewer_effects() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();

    assert_eq!(
        first_color(elg_render::gpu::EffectsSetting::Fewer),
        Color::hex(0xFF0000)
    );
    assert_eq!(
        first_color(elg_render::gpu::EffectsSetting::Full),
        Color::hex(0x0000FF)
    );
}

#[test]
fn the_largest_image_the_device_takes_is_what_views_decode_to() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let seen: Rc<Cell<Option<u32>>> = Rc::default();
    let noted = seen.clone();
    let before = elg_ui::max_texture_side();

    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(Rectangle.fill(Color::hex(0xFF3B30)).frame(40.0, 20.0)),
            scenes: Rc::default(),
            on_build: Box::new(move |_, request| {
                noted.set(request.max_texture_side);
                handle.quit();
            }),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    let side = seen.get().expect("the device is known by the first frame");

    assert!(side >= 2048);
    assert_eq!(elg_ui::max_texture_side(), side);

    elg_ui::set_max_texture_side(before);
}

#[test]
fn transparent_content_is_drawn_on_no_background() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));

    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(Rectangle.fill(Color::hex(0xFF3B30)).frame(40.0, 20.0))
                .transparent(),
            scenes: scenes.clone(),
            on_build: Box::new(move |_, _| handle.quit()),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    assert_eq!(scenes.borrow()[0].background, Color::CLEAR);
}

#[test]
fn a_window_asked_to_be_see_through_is_drawn_on_no_background_and_a_plain_one_on_the_theme() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let other_scenes = Rc::new(RefCell::new(Vec::new()));
    let content = || ViewContent::new(Rectangle.fill(Color::hex(0xFF3B30)).frame(40.0, 20.0));

    h.app.window(
        desc().transparent(true),
        Spy {
            inner: content(),
            scenes: scenes.clone(),
            on_build: Box::new(|_, _| {}),
            on_input: Box::new(|| {}),
        },
    );
    h.app.window(
        desc(),
        Spy {
            inner: content(),
            scenes: other_scenes.clone(),
            on_build: Box::new(move |_, _| handle.quit()),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    assert_eq!(scenes.borrow()[0].background, Color::CLEAR);
    assert_ne!(other_scenes.borrow()[0].background, Color::CLEAR);
}

#[test]
fn the_mouse_pointer_takes_the_shape_of_the_view_under_it_and_is_set_only_when_that_changes() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let move_to = move |x: f32, y: f32| {
        control.send(Event::Input {
            window: WindowId(1),
            event: InputEvent::PointerMoved {
                position: (x, y),
                modifiers: Modifiers::default(),
                source: elg_app::PointerSource::Mouse,
            },
        });
    };

    h.app.window(
        desc(),
        Spy {
            inner: ViewContent::new(
                Rectangle
                    .fill(Color::hex(0xFF3B30))
                    .pointer_style(PointerStyle::Pointer)
                    .frame(40.0, 20.0),
            ),
            scenes,
            on_build: Box::new(move |number, request| {
                match number {
                    // Over the view, and then still over it, and then beside it.
                    1 => move_to(30.0, 20.0),
                    2 => move_to(31.0, 21.0),
                    3 => move_to(2.0, 2.0),
                    _ => handle.quit(),
                }

                request.window.request_frame();
            }),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    assert_eq!(
        *h.control.log(WindowId(1)).cursors.borrow(),
        vec![Cursor::Pointer, Cursor::Default]
    );
}

#[test]
fn a_window_asked_for_a_background_is_drawn_on_it_whether_it_shows_through_or_not() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let (given, see_through) = (
        Rc::new(RefCell::new(Vec::new())),
        Rc::new(RefCell::new(Vec::new())),
    );
    let blue = Color::new(0.0, 0.0, 1.0, 1.0);
    let content = || ViewContent::new(Rectangle.fill(Color::hex(0xFF3B30)).frame(40.0, 20.0));

    h.app.window(
        desc().background(blue),
        Spy {
            inner: content(),
            scenes: given.clone(),
            on_build: Box::new(|_, _| {}),
            on_input: Box::new(|| {}),
        },
    );
    h.app.window(
        desc().transparent(true).background(blue),
        Spy {
            inner: content(),
            scenes: see_through.clone(),
            on_build: Box::new(move |_, _| handle.quit()),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    assert_eq!(given.borrow()[0].background, blue);
    assert_eq!(see_through.borrow()[0].background, blue);
}

#[test]
fn a_window_with_an_opacity_below_1_is_drawn_in_a_faded_layer_with_its_background() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));

    h.app.window(
        desc().opacity(0.4),
        Spy {
            inner: ViewContent::new(Rectangle.fill(Color::hex(0xFF3B30)).frame(40.0, 20.0)),
            scenes: scenes.clone(),
            on_build: Box::new(move |_, _| handle.quit()),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();

    assert_eq!(scenes[0].background, Color::CLEAR);

    let [elg_render::display::Command::Layer(layer)] = &scenes[0].commands[..] else {
        panic!("one layer: {:?}", scenes[0].commands);
    };

    assert_eq!(layer.opacity, 0.4);

    // The window has its background, which fades with the rest: only the surface is see-through.
    let Some(elg_render::display::Command::Rect(background)) = layer.children.first() else {
        panic!("the background first: {:?}", layer.children);
    };

    assert_eq!(
        background.fill,
        elg_paint::ShapeStyle::Color(Color::hex(0xF5F5F7))
    );
}

#[test]
fn a_window_that_is_transparent_and_faded_has_no_background_in_its_layer() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let scenes = Rc::new(RefCell::new(Vec::new()));

    h.app.window(
        desc().transparent(true).opacity(0.4),
        Spy {
            inner: ViewContent::new(Rectangle.fill(Color::hex(0xFF3B30)).frame(40.0, 20.0)),
            scenes: scenes.clone(),
            on_build: Box::new(move |_, _| handle.quit()),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();
    let [elg_render::display::Command::Layer(layer)] = &scenes[0].commands[..] else {
        panic!("one layer");
    };

    // What the view draws, and no rectangle of a background behind it.
    assert_eq!(layer.children.len(), 1, "{:?}", layer.children);
}

fn first_rect(scene: &Scene) -> (Rect, ShapeStyle) {
    match &scene.commands[0] {
        Command::Rect(rect) => (rect.rect, rect.fill.clone()),
        other => panic!("expected rectangle command, got {other:?}"),
    }
}

#[test]
fn on_geometry_change_responsive_breakpoint_settles_on_first_frame_and_resize_without_flicker() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let compact = State::new(false);
    let compact_color = Color::hex(0xFF3B30);
    let wide_color = Color::hex(0x007AFF);

    let view = If::new(compact, Rectangle.fill(compact_color).frame(80.0, 40.0))
        .otherwise(Rectangle.fill(wide_color).frame(240.0, 40.0))
        .into_view()
        .frame_with(|o| o.max_width(f32::INFINITY).max_height(f32::INFINITY))
        .on_geometry_change_of(
            |geo| geo.size().width < 400.0,
            move |is_compact| compact.set(is_compact),
        );

    h.app.window(
        WindowDesc::new("responsive").size(300, 120),
        Spy {
            inner: ViewContent::new(view),
            scenes: scenes.clone(),
            on_build: Box::new(move |number, request| {
                if number == 1 {
                    control.resize(WindowId(1), (600, 120));
                } else if request.pixel_size == (600, 120) {
                    handle.quit();
                }
            }),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();

    // Frame 1 starts at 300pt (< 400pt) and must already paint the compact branch with zero flicker.
    assert!(scenes.len() >= 2, "expected launch and resize scenes");
    let (rect_launch, fill_launch) = first_rect(&scenes[0]);
    assert_eq!(fill_launch, ShapeStyle::Color(compact_color));
    assert_eq!(rect_launch.width, 80.0);

    // The very first scene at 600pt (>= 400pt) must already paint the wide branch.
    let first_wide = scenes
        .iter()
        .find(|scene| (scene.size.width - 600.0).abs() < 0.5)
        .expect("a scene built at the resized 600pt width");
    let (rect_wide, fill_wide) = first_rect(first_wide);
    assert_eq!(fill_wide, ShapeStyle::Color(wide_color));
    assert_eq!(rect_wide.width, 240.0);
}

#[test]
fn geometry_reader_settles_on_first_frame_and_resize_without_flicker() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let compact_color = Color::hex(0xFF3B30);
    let wide_color = Color::hex(0x34C759);

    let view = GeometryReader::new(move |geo| {
        If::new(
            move || geo.size().width < 400.0,
            Rectangle
                .fill(compact_color)
                .frame_with(move |o| o.width(move || geo.size().width * 0.5).height(40.0)),
        )
        .otherwise(
            Rectangle
                .fill(wide_color)
                .frame_with(move |o| o.width(move || geo.size().width * 0.5).height(40.0)),
        )
    })
    .into_view();

    h.app.window(
        WindowDesc::new("geo-reader").size(500, 120),
        Spy {
            inner: ViewContent::new(view),
            scenes: scenes.clone(),
            on_build: Box::new(move |number, request| {
                if number == 1 {
                    control.resize(WindowId(1), (260, 120));
                } else if request.pixel_size == (260, 120) {
                    handle.quit();
                }
            }),
            on_input: Box::new(|| {}),
        },
    );

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();

    // Frame 1 at 500pt must paint the wide branch at 250pt width (never 0pt or compact).
    assert!(scenes.len() >= 2, "expected launch and resize scenes");
    let (rect_launch, fill_launch) = first_rect(&scenes[0]);
    assert_eq!(fill_launch, ShapeStyle::Color(wide_color));
    assert_eq!(rect_launch.width, 250.0);

    // The very first scene at 260pt must paint the compact branch at 130pt width.
    let first_compact = scenes
        .iter()
        .find(|scene| (scene.size.width - 260.0).abs() < 0.5)
        .expect("a scene built at the resized 260pt width");
    let (rect_compact, fill_compact) = first_rect(first_compact);
    assert_eq!(fill_compact, ShapeStyle::Color(compact_color));
    assert_eq!(rect_compact.width, 130.0);
}
