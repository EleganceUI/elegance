//! The desktop services are an app's while it runs: what a run gives them, and what it takes away.

mod common;

use common::*;
use elg_app::{ClipboardImage, MonitorInfo, ViewContent};
use elg_core::{Error, ErrorAction, ErrorKind};
use elg_geometry::Rect;
use elg_platform::desktop::{
    DesktopBackend, DialogRequest, Done, OpenFilesOptions, ProgressState, choose_files, open_path,
    open_url, reveal_in_file_manager, set_badge, set_progress,
};
use elg_platform::{Event, WindowId};
use elg_ui::{ClipboardKey, EnvironmentValues, IntoView, LayoutExt, Link, Rectangle, Text};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Answers every dialog with a file, from another thread, and counts what it is told.
#[derive(Default)]
struct Fake {
    ended: Mutex<u32>,
    badges: Mutex<Vec<Option<String>>>,
    opened_urls: Mutex<Vec<String>>,
    opened_paths: Mutex<Vec<PathBuf>>,
    revealed_paths: Mutex<Vec<PathBuf>>,
}

impl DesktopBackend for Fake {
    fn choose(&self, _: DialogRequest, done: Done<Vec<PathBuf>>) {
        std::thread::spawn(move || done(vec!["/tmp/chosen.txt".into()]));
    }

    fn set_badge(&self, text: Option<String>) {
        self.badges.lock().unwrap().push(text);
    }

    fn open_url(&self, url: &str) -> Result<(), Error> {
        self.opened_urls.lock().unwrap().push(url.to_owned());

        Ok(())
    }

    fn open_path(&self, path: &Path) -> Result<(), Error> {
        self.opened_paths.lock().unwrap().push(path.to_path_buf());

        Ok(())
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), Error> {
        self.revealed_paths.lock().unwrap().push(path.to_path_buf());

        Ok(())
    }

    fn end_session(&self) {
        *self.ended.lock().unwrap() += 1;
    }
}

fn usage_error(work: impl FnOnce() + std::panic::UnwindSafe) -> bool {
    let payload = std::panic::catch_unwind(work).expect_err("a usage error");

    payload
        .downcast::<elg_core::Error>()
        .is_ok_and(|error| error.kind() == ErrorKind::Usage)
}

#[test]
fn the_services_are_for_the_run_of_an_app_and_answers_reach_it_on_the_ui_thread() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();

    // Before any run there is no app.
    assert!(usage_error(|| set_badge(Some("1"))));

    let mut h = Harness::new();
    let fake = Arc::new(Fake::default());
    let seen = Rc::new(Seen::default());
    let chosen = Rc::new(RefCell::new(None));
    let asked = Rc::new(Cell::new(false));
    let handle = h.app.handle();
    let (kept, was_asked, answered) = (chosen.clone(), asked.clone(), chosen.clone());

    h.app.desktop_backend(fake.clone());
    h.app.window(
        elg_app::WindowDesc::new("test").size(60, 40),
        Counting::new(seen, move |_, _| {
            if !was_asked.replace(true) {
                let kept = kept.clone();

                set_badge(Some("3"));
                set_progress(Some(2.0), ProgressState::Normal);
                choose_files(OpenFilesOptions::default(), move |files| {
                    *kept.borrow_mut() = Some(files)
                });
            }

            if answered.borrow().is_some() {
                handle.quit();
            }

            // Frames go on until the answer has come.
            true
        }),
    );

    let result = h.run();

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        *chosen.borrow(),
        Some(vec![PathBuf::from("/tmp/chosen.txt")])
    );
    assert_eq!(*fake.badges.lock().unwrap(), [Some("3".to_owned())]);

    // The run is over: the system is told, and the services are not an app's any more.
    assert_eq!(*fake.ended.lock().unwrap(), 1);
    assert!(usage_error(|| set_badge(None)));
}

#[test]
fn a_run_with_a_system_that_has_no_desktop_services_has_the_defaults_and_a_dialog_answers_nothing_chosen()
 {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let seen = Rc::new(Seen::default());
    let answered = Rc::new(RefCell::new(None));
    let asked = Rc::new(Cell::new(false));
    let handle = h.app.handle();
    let (kept, was_asked, watching) = (answered.clone(), asked.clone(), answered.clone());

    h.app
        .desktop_backend(Arc::new(elg_platform::desktop::NoDesktop));

    h.app.window(
        elg_app::WindowDesc::new("test").size(60, 40),
        Counting::new(seen, move |_, _| {
            if !was_asked.replace(true) {
                let kept = kept.clone();

                choose_files(OpenFilesOptions::default(), move |files| {
                    *kept.borrow_mut() = Some(files)
                });
            }

            if watching.borrow().is_some() {
                handle.quit();
            }

            true
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(*answered.borrow(), Some(Vec::new()));
}

#[test]
fn asking_for_attention_reaches_the_first_window_once_and_is_critical_if_any_ask_was() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();

    // Before any run there is no app to ask for.
    assert!(usage_error(|| elg_app::request_attention(false)));

    let mut h = Harness::new();
    let seen = Rc::new(Seen::default());
    let handle = h.app.handle();
    let asked = Rc::new(Cell::new(false));

    h.app.window(
        elg_app::WindowDesc::new("test").size(60, 40),
        Counting::new(seen, move |_, _| {
            if !asked.replace(true) {
                elg_app::request_attention(false);
                elg_app::request_attention(true);
                elg_app::request_attention(false);
            } else {
                handle.quit();
            }

            true
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(
        *h.control
            .log(elg_platform::WindowId(1))
            .chrome_requests
            .borrow(),
        ["attention (critical)"]
    );
}

#[test]
fn rich_clipboard_round_trips_through_window_handle_and_view_environment() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let image = ClipboardImage::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
    let files = vec![
        PathBuf::from("/tmp/first.txt"),
        PathBuf::from("/tmp/second.png"),
    ];

    let checks_done = Rc::new(Cell::new(false));
    let checks_done_build = checks_done.clone();
    let image_for_test = image.clone();
    let files_for_test = files.clone();
    let handle_for_window = handle.clone();

    let seen = Rc::new(Seen::default());
    h.app.window(
        elg_app::WindowDesc::new("rich-clipboard").size(80, 60),
        Counting::new(seen, move |_, request| {
            let win = &request.window;

            win.set_clipboard_html("<b>Elegance</b>", Some("Elegance"));
            assert_eq!(win.clipboard_html().as_deref(), Some("<b>Elegance</b>"));
            assert_eq!(win.clipboard_text().as_deref(), Some("Elegance"));

            win.set_clipboard_image(&image_for_test);
            assert_eq!(win.clipboard_image(), Some(image_for_test.clone()));
            assert_eq!(win.clipboard_text(), None);

            win.set_clipboard_files(&files_for_test);
            assert_eq!(win.clipboard_files(), Some(files_for_test.clone()));

            // Error injection degrades gracefully to None without panicking.
            control.clipboard.set_fails(true);
            assert_eq!(win.clipboard_html(), None);
            assert_eq!(win.clipboard_image(), None);
            assert_eq!(win.clipboard_files(), None);
            win.set_clipboard_html("<p>fail</p>", None);
            control.clipboard.set_fails(false);

            win.clear_clipboard();
            assert_eq!(win.clipboard_files(), None);
            assert_eq!(win.clipboard_text(), None);

            checks_done_build.set(true);
            handle_for_window.quit();
            true
        }),
    );

    assert!(h.run().is_ok());
    assert!(checks_done.get());

    // Also verify ClipboardKey inside ViewContent delegates rich formats to WindowHandle.
    let mut h2 = Harness::new();
    let env_handle = h2.app.handle();
    let env_checked = Rc::new(Cell::new(false));
    let env_checked_inner = env_checked.clone();
    let image_for_view = image.clone();
    let files_for_view = files.clone();

    struct ProbeView {
        action: Rc<dyn Fn(&EnvironmentValues)>,
    }

    impl elg_ui::ViewNode for ProbeView {
        fn lower(&self, context: &elg_ui::LowerContext) -> elg_ui::ElementId {
            (self.action)(context.environment());

            Text::new("probe").into_view().lower(context)
        }
    }

    let clipboard_slot = Rc::new(RefCell::new(None));
    let slot_capture = clipboard_slot.clone();
    let view = elg_ui::View::new(ProbeView {
        action: Rc::new(move |env: &EnvironmentValues| {
            *slot_capture.borrow_mut() = Some(env.get::<ClipboardKey>());
        }),
    });

    struct CheckingViewContent {
        inner: ViewContent,
        on_after_build: Box<dyn FnMut()>,
    }

    impl elg_app::WindowContent for CheckingViewContent {
        fn build(&mut self, request: &elg_app::FrameRequest) -> elg_app::Built {
            let mut built = self.inner.build(request);
            (self.on_after_build)();
            built.animating = true;
            built
        }
    }

    h2.app.window(
        elg_app::WindowDesc::new("view-clipboard").size(80, 60),
        CheckingViewContent {
            inner: ViewContent::new(view),
            on_after_build: Box::new(move || {
                if let Some(clip) = clipboard_slot.borrow().clone() {
                    clip.set_html("<i>view</i>", Some("view"));
                    assert_eq!(clip.html().as_deref(), Some("<i>view</i>"));
                    assert_eq!(clip.text().as_deref(), Some("view"));

                    clip.set_image(&image_for_view);
                    assert_eq!(clip.image(), Some(image_for_view.clone()));

                    clip.set_files(&files_for_view);
                    assert_eq!(clip.files(), Some(files_for_view.clone()));

                    clip.clear();
                    assert_eq!(clip.files(), None);
                    env_checked_inner.set(true);
                }

                env_handle.quit();
            }),
        },
    );

    assert!(h2.run().is_ok());
    assert!(env_checked.get());
}

#[test]
fn external_launchers_and_url_links_route_through_the_desktop_backend() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let fake = Arc::new(Fake::default());
    let handle = h.app.handle();
    let control = h.control.clone();

    h.app.desktop_backend(fake.clone());

    let link = Link::url(
        Rectangle.frame_size(
            elg_geometry::Size::new(200.0, 60.0),
            elg_geometry::Alignment::CENTER,
        ),
        "https://eleganceui.dev",
    );

    struct ClickDrivingView {
        inner: ViewContent,
        step: u32,
        control: Rc<Control>,
        handle: elg_app::AppHandle,
    }

    impl elg_app::WindowContent for ClickDrivingView {
        fn build(&mut self, request: &elg_app::FrameRequest) -> elg_app::Built {
            let built = self.inner.build(request);

            if self.step == 0 {
                self.step = 1;
                open_url("https://example.com/start").unwrap();
                open_path("/tmp/notes.md").unwrap();
                reveal_in_file_manager("/tmp/notes.md").unwrap();
                assert_eq!(
                    open_url("javascript:alert(1)").unwrap_err().kind(),
                    ErrorKind::Usage
                );

                // Click the centered Link::url to verify it routes through DesktopBackend::open_url.
                let press = elg_platform::InputEvent::PointerButton {
                    pressed: true,
                    position: (100.0, 30.0),
                    button: elg_platform::PointerButton::Left,
                    clicks: 1,
                    modifiers: elg_platform::Modifiers::default(),
                    source: elg_platform::PointerSource::Mouse,
                };
                let release = elg_platform::InputEvent::PointerButton {
                    pressed: false,
                    position: (100.0, 30.0),
                    button: elg_platform::PointerButton::Left,
                    clicks: 1,
                    modifiers: elg_platform::Modifiers::default(),
                    source: elg_platform::PointerSource::Mouse,
                };

                self.control.send(Event::Input {
                    window: WindowId(1),
                    event: press,
                });
                self.control.send(Event::Input {
                    window: WindowId(1),
                    event: release,
                });
            }

            built
        }

        fn input(&mut self, window: &elg_app::WindowHandle, event: &elg_app::InputEvent) -> bool {
            let dirty = self.inner.input(window, event);

            if matches!(
                event,
                elg_platform::InputEvent::PointerButton { pressed: false, .. }
            ) {
                self.handle.quit();
            }

            dirty
        }
    }

    h.app.window(
        elg_app::WindowDesc::new("launchers").size(200, 60),
        ClickDrivingView {
            inner: ViewContent::new(link.into_view()),
            step: 0,
            control,
            handle,
        },
    );

    assert!(h.run().is_ok());
    assert_eq!(
        *fake.opened_urls.lock().unwrap(),
        ["https://example.com/start", "https://eleganceui.dev"]
    );
    assert_eq!(
        *fake.opened_paths.lock().unwrap(),
        [PathBuf::from("/tmp/notes.md")]
    );
    assert_eq!(
        *fake.revealed_paths.lock().unwrap(),
        [PathBuf::from("/tmp/notes.md")]
    );
}

#[test]
fn open_urls_and_open_files_events_invoke_registered_handlers_and_catch_panics() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let seen_urls = Rc::new(RefCell::new(Vec::<Vec<String>>::new()));
    let seen_files = Rc::new(RefCell::new(Vec::<Vec<PathBuf>>::new()));
    let caught_errors = Rc::new(Cell::new(0u32));

    let urls_first = seen_urls.clone();
    let files_first = seen_files.clone();
    let errors_ref = caught_errors.clone();
    let quit_handle = handle.clone();

    h.app
        .on_error(move |_| {
            errors_ref.set(errors_ref.get() + 1);

            ErrorAction::Resume
        })
        .on_open_urls(move |urls| {
            urls_first.borrow_mut().push(urls.to_vec());
        })
        .on_open_urls(|_| {
            panic!("handler panic should be caught by on_error");
        })
        .on_open_files(move |files| {
            files_first.borrow_mut().push(files.to_vec());
            quit_handle.quit();
        });

    let seen = Rc::new(Seen::default());
    let sent = Rc::new(Cell::new(false));
    let control = h.control.clone();

    h.app.window(
        elg_app::WindowDesc::new("open-events").size(60, 40),
        Counting::new(seen, move |_, _| {
            if !sent.replace(true) {
                // Empty events are ignored.
                control.send(Event::OpenUrls(Vec::new()));
                control.send(Event::OpenFiles(Vec::new()));
                control.send(Event::OpenUrls(vec![
                    "myapp://project/42".to_owned(),
                    "myapp://settings".to_owned(),
                ]));
                control.send(Event::OpenFiles(vec![
                    PathBuf::from("/tmp/a.elg"),
                    PathBuf::from("/tmp/b.elg"),
                ]));
            }

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(
        *seen_urls.borrow(),
        vec![vec![
            "myapp://project/42".to_owned(),
            "myapp://settings".to_owned()
        ]]
    );
    assert_eq!(
        *seen_files.borrow(),
        vec![vec![
            PathBuf::from("/tmp/a.elg"),
            PathBuf::from("/tmp/b.elg")
        ]]
    );
    assert_eq!(caught_errors.get(), 1);
}

#[test]
fn monitors_and_current_monitor_are_exposed_and_refresh_when_the_window_moves() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();

    let primary = MonitorInfo {
        name: Some("Built-in Display".to_owned()),
        bounds: Rect::new(0.0, 0.0, 1440.0, 900.0),
        work_area: Rect::new(0.0, 25.0, 1440.0, 875.0),
        scale_factor: 2.0,
        refresh_rate_millihertz: Some(60_000),
        is_primary: true,
    };
    let external = MonitorInfo {
        name: Some("Studio Display".to_owned()),
        bounds: Rect::new(1440.0, 0.0, 2560.0, 1440.0),
        work_area: Rect::new(1440.0, 0.0, 2560.0, 1400.0),
        scale_factor: 2.0,
        refresh_rate_millihertz: Some(120_000),
        is_primary: false,
    };

    *h.control.monitors.borrow_mut() = vec![primary.clone(), external.clone()];
    *h.control.initial_monitor.borrow_mut() = Some(primary.clone());

    let app_handle = h.app.handle();
    let app_handle_in_build = app_handle.clone();
    let control = h.control.clone();
    let observed_initial = Rc::new(RefCell::new(None));
    let observed_after_move = Rc::new(RefCell::new(None));
    let observed_monitors = Rc::new(RefCell::new(Vec::new()));
    let initial_slot = observed_initial.clone();
    let after_move_slot = observed_after_move.clone();
    let monitors_slot = observed_monitors.clone();
    let saved_window = Rc::new(RefCell::new(None));
    let saved_window_build = saved_window.clone();
    let step = Rc::new(Cell::new(0u32));
    let external_for_move = external.clone();

    let seen = Rc::new(Seen::default());
    h.app.window(
        elg_app::WindowDesc::new("monitors").size(80, 60),
        Counting::new(seen, move |_, request| {
            let phase = step.get();

            if phase == 0 {
                step.set(1);
                *saved_window_build.borrow_mut() = Some(request.window.clone());
                *monitors_slot.borrow_mut() = app_handle_in_build.monitors();
                *initial_slot.borrow_mut() = request.window.current_monitor();

                // Simulate moving the window onto the external monitor.
                *control.log(WindowId(1)).current_monitor.borrow_mut() =
                    Some(external_for_move.clone());
                control.send(Event::Moved(WindowId(1)));
                request.window.request_frame();

                return true;
            }

            *after_move_slot.borrow_mut() = request.window.current_monitor();
            app_handle_in_build.quit();

            false
        }),
    );

    assert!(h.run().is_ok());
    assert_eq!(
        *observed_monitors.borrow(),
        vec![primary.clone(), external.clone()]
    );
    assert_eq!(*observed_initial.borrow(), Some(primary));
    assert_eq!(*observed_after_move.borrow(), Some(external));

    // After the run ends, handles report no monitors / None.
    assert!(app_handle.monitors().is_empty());
    assert_eq!(
        saved_window.borrow().as_ref().unwrap().current_monitor(),
        None
    );
}

#[test]
fn an_app_hears_where_its_window_is_and_can_open_one_there_again() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let app = h.app.handle();
    let control = h.control.clone();
    let scope = elg_reactive::Scope::new();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let record = heard.clone();
    let kept = Rc::new(RefCell::new(None));
    let keep = kept.clone();

    h.app.window(
        elg_app::WindowDesc::new("place")
            .size(80, 60)
            .position(300, 200),
        Counting::new(Rc::default(), move |number, request| {
            let moved = |place| {
                control.place_window(WindowId(1), place);
                control.send(Event::Moved(WindowId(1)));
            };

            match number {
                1 => {
                    let (window, record) = (request.window.clone(), record.clone());

                    *keep.borrow_mut() = Some(window.clone());
                    scope.run(|| {
                        elg_reactive::effect(move || {
                            record.borrow_mut().push(window.position());
                        });
                    });
                    moved(Some((-1200, 40)));
                }
                // As it is minimized, when the platform does not say.
                2 => moved(None),
                3 => moved(Some((-1200, 40))),
                4 => moved(Some((10, 20))),
                _ => app.quit(),
            }

            request.window.request_frame();

            false
        }),
    );

    assert!(h.run().is_ok());

    // Once for each place, and not where it is said again or not said; then the window is gone.
    assert_eq!(
        *heard.borrow(),
        [Some((300, 200)), Some((-1200, 40)), Some((10, 20)), None]
    );
    assert_eq!(kept.borrow().as_ref().unwrap().position(), None);
}
