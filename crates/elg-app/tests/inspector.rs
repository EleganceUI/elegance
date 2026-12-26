//! The inspector, F12: it opens a window of its own for a window of the app, and is not one of the
//! app's windows. Run on a platform that is only data, the frames drive the test.

mod common;

use common::*;
use elg_app::{
    App, FrameRequest, InputEvent, Key, Modifiers, OffscreenBackend, ViewContent, WindowContent,
    WindowDesc,
};
use elg_core::ErrorKind;
use elg_platform::{Event, WindowId};
use elg_render::gpu::GpuOptions;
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
    /// Whether each pointer button that reached the app went down, if the test looks.
    presses: Option<Rc<RefCell<Vec<bool>>>>,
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
            presses: None,
        }
    }

    /// Shows another view than the one that says its name.
    #[cfg(feature = "inspector")]
    fn showing(mut self, view: elg_ui::View) -> Self {
        self.inner = ViewContent::new(view);

        self
    }

    #[cfg(feature = "inspector")]
    fn watching_presses(mut self, presses: &Rc<RefCell<Vec<bool>>>) -> Self {
        self.presses = Some(presses.clone());

        self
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

        if let (InputEvent::PointerButton { pressed, .. }, Some(presses)) = (event, &self.presses) {
            presses.borrow_mut().push(*pressed);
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
#[cfg(feature = "inspector")]
const LIMIT: usize = 400;

fn desc(title: &str) -> WindowDesc {
    WindowDesc::new(title).size(60, 40)
}

#[cfg(feature = "inspector")]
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

#[cfg(feature = "inspector")]
#[test]
fn the_inspector_opens_again_where_it_was_moved_and_at_the_size_it_was_made() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let keys = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let handle = h.app.handle();
    let control = h.control.clone();
    let mut step = 0;

    h.app.window(
        desc("Notes"),
        Spy::new(&keys, &frames, move |n| {
            let made = control.created.borrow().len();
            let closed = control.destroyed.borrow().contains(&WindowId(2));

            if n == 1 {
                control.send(f12(1, true));
            } else if step == 0 && made == 2 {
                step = 1;
                control.move_window(WindowId(2), (300, 200));
                control.resize(WindowId(2), (500, 600));
                control.send(f12(1, true));
            } else if step == 1 && closed {
                step = 2;
                control.send(f12(1, true));
            }

            if made == 3 || n > LIMIT {
                handle.quit();
            }
        }),
    );

    assert!(h.run().is_ok());

    let descs = h.control.descs.borrow().clone();

    assert_eq!(descs.len(), 3, "the inspector opened twice");
    // The first time it is where the window system puts it.
    assert_eq!(descs[1].position, None);
    assert_eq!(descs[2].position, Some((300, 200)));
    assert_eq!(descs[2].size, (500.0, 600.0));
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

#[cfg(feature = "inspector")]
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

#[cfg(feature = "inspector")]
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

#[cfg(feature = "inspector")]
#[test]
fn the_inspector_window_shows_the_rows_of_the_window_and_the_cost_of_its_frames() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let keys = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let handle = h.app.handle();
    let control = h.control.clone();
    let found = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen = found.clone();
    let mut asked = false;
    let started = std::time::Instant::now();

    h.app.window(
        desc("Notes"),
        Spy::new(&keys, &frames, move |n| {
            if n == 1 {
                control.send(f12(1, true));
            }

            // A screen reader looks at the inspector, as soon as it is there.
            if control.created.borrow().len() == 2 && !asked {
                asked = true;
                control.send(Event::AccessibilityRequested(WindowId(2)));
            }

            let labels: Vec<String> = control
                .access
                .borrow()
                .iter()
                .rev()
                .find(|(window, _)| *window == WindowId(2))
                .map(|(_, tree)| {
                    tree.nodes
                        .iter()
                        .map(|node| node.info.label.clone())
                        .collect()
                })
                .unwrap_or_default();

            // The frames of the window have been counted when the line of numbers says it has views.
            let counted = labels
                .iter()
                .any(|label| label.contains(" views · ") && !label.contains(" · 0 views"));

            // As long as a machine under load takes: what a screen reader is given is paced by time.
            if counted || started.elapsed() > std::time::Duration::from_secs(60) {
                *seen.borrow_mut() = labels;
                handle.quit();
            }
        }),
    );

    assert!(h.run().is_ok());

    let labels = found.borrow().clone();

    assert!(labels.iter().any(|label| label == "Notes"), "{labels:?}");
    assert!(labels.iter().any(|label| label == "Refresh"), "{labels:?}");
    assert!(labels.iter().any(|label| label == "Text"), "{labels:?}");
    assert!(labels.iter().any(|label| label == "Spy"), "{labels:?}");
    assert!(
        labels
            .iter()
            .any(|label| label.contains(" views · ") && !label.contains(" · 0 views")),
        "{labels:?}"
    );
}

#[cfg(feature = "inspector")]
fn moved_in(window: u32, position: (f32, f32)) -> Event {
    Event::Input {
        window: WindowId(window),
        event: InputEvent::PointerMoved {
            position,
            modifiers: Modifiers::default(),
            source: elg_app::PointerSource::Mouse,
        },
    }
}

#[cfg(feature = "inspector")]
fn button(window: u32, position: (f32, f32), pressed: bool) -> Event {
    Event::Input {
        window: WindowId(window),
        event: InputEvent::PointerButton {
            pressed,
            position,
            button: elg_app::PointerButton::Left,
            clicks: 1,
            modifiers: Modifiers::default(),
            source: elg_app::PointerSource::Mouse,
        },
    }
}

#[cfg(feature = "inspector")]
#[test]
fn picking_an_element_with_the_pointer_selects_it_in_the_inspector_and_the_press_is_not_the_apps() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let keys = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let presses = Rc::new(RefCell::new(Vec::new()));
    let handle = h.app.handle();
    let control = h.control.clone();
    let found = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen = found.clone();
    let started = std::time::Instant::now();
    let mut step = 0;

    h.app.window(
        desc("Notes"),
        Spy::new(&keys, &frames, move |n| {
            if n == 1 {
                control.send(f12(1, true));
            }

            let tree = control
                .access
                .borrow()
                .iter()
                .rev()
                .find(|(window, _)| *window == WindowId(2))
                .map(|(_, tree)| tree.clone());

            match (step, &tree) {
                (0, _) if control.created.borrow().len() == 2 => {
                    step = 1;
                    control.send(Event::AccessibilityRequested(WindowId(2)));
                }
                (1, Some(tree)) => {
                    // The button that starts picking is clicked as a screen reader would click it, and
                    // the pointer then goes over the window and presses in it, and lets go.
                    let pick = tree
                        .nodes
                        .iter()
                        .find(|node| {
                            node.info.label == "Pick"
                                && node.info.role == elg_ui::AccessRole::Button
                        })
                        .map(|node| node.id);

                    if let Some(target) = pick {
                        step = 2;
                        control.send(Event::AccessRequested {
                            window: WindowId(2),
                            target,
                            action: elg_ui::AccessibilityAction::new(
                                elg_ui::AccessibilityActionKind::Click,
                            ),
                        });
                    }
                }
                // Once it says that it is picking, the pointer goes over the window and presses in it,
                // and lets go.
                (2, Some(tree)) if tree.nodes.iter().any(|node| node.info.label == "Picking…") => {
                    step = 3;
                    control.send(moved_in(1, (30.0, 20.0)));
                    control.send(button(1, (30.0, 20.0), true));
                    control.send(button(1, (30.0, 20.0), false));
                }
                _ => {}
            }

            let labels: Vec<String> = tree
                .iter()
                .flat_map(|tree| tree.nodes.iter().map(|node| node.info.label.clone()))
                .collect();
            // What was picked is told of in the panel, which says "frame" and no longer asks to pick.
            let picked = step == 3
                && labels.iter().any(|label| label == "frame")
                && !labels
                    .iter()
                    .any(|label| label == "Select a view in the tree.");

            if picked || started.elapsed() > std::time::Duration::from_secs(60) {
                *seen.borrow_mut() = labels;
                handle.quit();
            }
        })
        .showing(elg_ui::Button::new("Go", || {}).into_view())
        .watching_presses(&presses),
    );

    assert!(h.run().is_ok());

    let labels = found.borrow().clone();

    assert!(labels.iter().any(|label| label == "frame"), "{labels:?}");
    assert!(
        !labels
            .iter()
            .any(|label| label == "Select a view in the tree."),
        "{labels:?}"
    );

    // The press that picked, and its release, were not for the window.
    assert!(presses.borrow().is_empty(), "{:?}", presses.borrow());
}

#[cfg(feature = "inspector")]
#[test]
fn deeply_nested_views_keep_inspector_rows_and_breadcrumbs_single_line() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let keys = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let handle = h.app.handle();
    let control = h.control.clone();
    let snapshot = Rc::new(RefCell::new(None));
    let saved = snapshot.clone();
    let started = std::time::Instant::now();
    let mut step = 0;

    let mut deep = elg_ui::Button::new("Go", || {}).into_view();
    for level in 0..24 {
        deep = if level % 2 == 0 {
            elg_ui::VStack::new().spacing(0).child(deep).into_view()
        } else {
            elg_ui::HStack::new().spacing(0).child(deep).into_view()
        };
    }

    h.app.window(
        desc("Deep"),
        Spy::new(&keys, &frames, move |n| {
            if n == 1 {
                control.send(f12(1, true));
            }

            let tree = control
                .access
                .borrow()
                .iter()
                .rev()
                .find(|(window, _)| *window == WindowId(2))
                .map(|(_, tree)| tree.clone());

            match (step, &tree) {
                (0, _) if control.created.borrow().len() == 2 => {
                    step = 1;
                    control.send(Event::AccessibilityRequested(WindowId(2)));
                }
                (1, Some(tree)) => {
                    let pick = tree
                        .nodes
                        .iter()
                        .find(|node| {
                            node.info.label == "Pick"
                                && node.info.role == elg_ui::AccessRole::Button
                        })
                        .map(|node| node.id);

                    if let Some(target) = pick {
                        step = 2;
                        control.send(Event::AccessRequested {
                            window: WindowId(2),
                            target,
                            action: elg_ui::AccessibilityAction::new(
                                elg_ui::AccessibilityActionKind::Click,
                            ),
                        });
                    }
                }
                (2, Some(tree)) if tree.nodes.iter().any(|node| node.info.label == "Picking…") => {
                    step = 3;
                    control.send(moved_in(1, (30.0, 20.0)));
                    control.send(button(1, (30.0, 20.0), true));
                    control.send(button(1, (30.0, 20.0), false));
                }
                _ => {}
            }

            let picked = step == 3
                && tree.as_ref().is_some_and(|tree| {
                    tree.nodes.iter().any(|node| node.info.label == "frame")
                        && !tree
                            .nodes
                            .iter()
                            .any(|node| node.info.label == "Select a view in the tree.")
                });

            if picked || started.elapsed() > std::time::Duration::from_secs(60) {
                *saved.borrow_mut() = tree;
                handle.quit();
            }
        })
        .showing(deep),
    );

    assert!(h.run().is_ok());

    let tree = snapshot
        .borrow()
        .clone()
        .expect("inspector accessibility snapshot captured");

    // Verify no label in the tree rows or breadcrumb bar wrapped vertically.
    let wrapped: Vec<_> = tree
        .nodes
        .iter()
        .filter(|node| node.info.role == elg_ui::AccessRole::Label && node.bounds.height >= 24.0)
        .map(|node| (node.info.label.clone(), node.bounds))
        .collect();

    assert!(
        wrapped.is_empty(),
        "inspector labels wrapped vertically for deep tree: {wrapped:?}"
    );
    let separators = tree
        .nodes
        .iter()
        .filter(|node| node.info.label == "›")
        .count();

    assert!(
        separators >= 20,
        "expected deep breadcrumb trail with >= 20 separators after picking a deep element, got {separators}"
    );
}

#[cfg(not(feature = "inspector"))]
#[test]
fn a_build_without_the_inspector_gives_f12_to_the_app_as_any_key_and_no_window_is_made() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let keys = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(Cell::new(0));
    let handle = h.app.handle();
    let control = h.control.clone();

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
