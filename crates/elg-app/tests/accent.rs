//! The accent colour of the system, which a view can read: the app asks for it when it starts, when a window
//! gets the keyboard focus and when the system theme changes, and a view that reads it is drawn
//! again when it changes.

mod common;

use common::*;
use elg_app::{Built, FrameRequest, ViewContent, WindowContent, WindowDesc, system_accent_color};
use elg_paint::{Color, ShapeStyle};
use elg_platform::Event;
use elg_render::display::{Command, Scene};
use elg_ui::{IntoView, LayoutExt, Prop, Rectangle, ShapeExt};
use std::cell::RefCell;
use std::rc::Rc;

const RED: Color = Color::rgb(1.0, 0.0, 0.0);
const GREEN: Color = Color::rgb(0.0, 1.0, 0.0);
const BLUE: Color = Color::rgb(0.0, 0.0, 1.0);
const UNKNOWN: Color = Color::rgb(0.5, 0.5, 0.5);

/// A view's content that keeps each scene it made and tells the test what number it is.
struct Spy {
    inner: ViewContent,
    scenes: Rc<RefCell<Vec<Scene>>>,
    on_build: Box<dyn FnMut(usize)>,
}

impl WindowContent for Spy {
    fn build(&mut self, request: &FrameRequest) -> Built {
        let built = self.inner.build(request);

        self.scenes.borrow_mut().push(built.scene.clone());

        let number = self.scenes.borrow().len();

        (self.on_build)(number);

        built
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }
}

/// The colour that the first rectangle of the scene is filled with.
fn fill_of(scene: &Scene) -> Option<Color> {
    scene.commands.iter().find_map(|command| match command {
        Command::Rect(rect) => match rect.fill {
            ShapeStyle::Color(color) => Some(color),
            _ => None,
        },
        _ => None,
    })
}

#[test]
fn a_view_that_reads_the_accent_follows_it_when_the_app_starts_and_when_a_window_gets_the_focus() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let scenes = Rc::new(RefCell::new(Vec::new()));
    let log = h.control.clone();

    // The system has red when the app starts.
    h.control.accent.set(Some(RED));

    h.app.window(
        WindowDesc::new("accent").size(60, 40),
        Spy {
            inner: ViewContent::new(
                Rectangle
                    .fill(Prop::from_fn(|| {
                        ShapeStyle::Color(system_accent_color().unwrap_or(UNKNOWN))
                    }))
                    .into_view()
                    .frame(10.0, 10.0),
            ),
            scenes: scenes.clone(),
            on_build: Box::new(move |number| {
                let window = log.created.borrow()[0].0;

                match number {
                    // The accent was changed in the settings, and the user comes back; the system
                    // is slow to answer, and two events in a turn are one question.
                    1 => {
                        control.accent.set(Some(GREEN));
                        control.accent_later.set(true);
                        control.send(Event::FocusChanged {
                            window,
                            focused: true,
                        });
                        control.send(Event::FocusChanged {
                            window,
                            focused: true,
                        });
                    }
                    // Losing the focus asks for nothing; the window is shown again to have one more frame.
                    2 => {
                        control.send(Event::FocusChanged {
                            window,
                            focused: false,
                        });
                        control.send(Event::Exposed(window));
                    }
                    // The system theme changes, and the accent with it.
                    3 => {
                        control.accent_later.set(false);
                        control.accent.set(Some(BLUE));
                        control.set_dark_mode(window, true);
                    }
                    4 => handle.quit(),
                    _ => {}
                }
            }),
        },
    );

    // If an answer never comes, no frame follows and the run would wait for ever: it ends, and the
    // checks below say what was missing.
    let quit = h.control.sender();

    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(20));
        quit(Event::Quit);
    });

    h.run().expect("the run ends well");

    let scenes = scenes.borrow();
    let fills: Vec<Option<Color>> = scenes.iter().map(fill_of).collect();

    // The system answers at once when the app starts, so the first frame has it; the next frames are the
    // change after the focus came (a slow answer), the same colour again, and the change after the theme.
    assert_eq!(fills[0], Some(RED));
    assert_eq!(fills[1], Some(GREEN));
    assert_eq!(fills[2], Some(GREEN));
    assert_eq!(fills[3], Some(BLUE));

    // Asked once when the app started, once for the focus (two events in a turn make one question) and not
    // when the focus was lost, and once for the theme.
    assert_eq!(h.control.accent_asked.get(), 3);
}
