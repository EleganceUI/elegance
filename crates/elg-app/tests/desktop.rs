//! The desktop services are an app's while it runs: what a run gives them, and what it takes away.

mod common;

use common::*;
use elg_core::ErrorKind;
use elg_platform::desktop::{
    DesktopBackend, DialogRequest, Done, OpenFilesOptions, ProgressState, choose_files, set_badge,
    set_progress,
};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Answers every dialog with a file, from another thread, and counts what it is told.
#[derive(Default)]
struct Fake {
    ended: Mutex<u32>,
    badges: Mutex<Vec<Option<String>>>,
}

impl DesktopBackend for Fake {
    fn choose(&self, _: DialogRequest, done: Done<Vec<PathBuf>>) {
        std::thread::spawn(move || done(vec!["/tmp/chosen.txt".into()]));
    }

    fn set_badge(&self, text: Option<String>) {
        self.badges.lock().unwrap().push(text);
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
