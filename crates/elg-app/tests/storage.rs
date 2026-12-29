//! What an app saves is saved under its id, and its session ends with its run.

mod common;

use common::*;
use elg_app::{App, WindowDesc};
use elg_core::ErrorKind;
use elg_platform::storage::{Storage, kv, session};
use std::rc::Rc;

/// Adds a window that quits the app with its first frame, once `act` ran in it.
fn quit_after(h: &Harness, act: impl Fn() + 'static) {
    let handle = h.app.handle();
    let seen = Rc::new(Seen::default());

    h.app.window(
        WindowDesc::new("test").size(60, 40),
        Counting::new(seen, move |_, _| {
            act();
            handle.quit();

            false
        }),
    );
}

#[test]
fn an_app_saves_under_its_id_before_and_in_its_run_and_its_session_ends_with_it() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();

    h.app.id("com.example.notes");
    kv().set("before", 1).unwrap();
    session().set("draft", "Hello").unwrap();

    // Another app is set up in between: the run is the first one's all the same.
    let other = App::new();

    other.storage_backend(h.storage.clone());
    other.id("com.example.mail");
    assert_eq!(kv().get::<i64>("before"), Ok(None));

    quit_after(&h, || {
        assert_eq!(kv().get("before"), Ok(Some(1)));
        assert_eq!(session().get("draft"), Ok(Some("Hello".to_owned())));

        kv().set("in", 2).unwrap();
    });

    let result = h.run();

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(kv().keys().unwrap(), ["before", "in"]);
    assert_eq!(session().get::<String>("draft"), Ok(None));
}

#[test]
fn an_app_saves_to_the_storage_that_it_was_given_in_its_run_too() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let usual = Storage::new("com.example.notes").unwrap();
    let in_folder = usual.clone().folder("/try-out");

    h.app.storage(in_folder.clone());
    kv().set("before", 1).unwrap();
    quit_after(&h, || kv().set("in", 2).unwrap());

    let result = h.run();

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(in_folder.kv().keys().unwrap(), ["before", "in"]);
    assert!(usual.kv().keys().unwrap().is_empty());
}

#[test]
fn an_app_without_an_id_runs_and_cannot_save_and_one_with_no_good_id_does_not_run() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();

    quit_after(&h, || {
        let error = kv().set("a", 1).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::Usage);
        assert!(error.message().contains("App::id"), "{error}");
    });

    let result = h.run();

    assert!(result.is_ok(), "{result:?}");

    let mut h = Harness::new();

    h.app.id("My Notes");
    quit_after(&h, || unreachable!("the app does not run"));

    let error = h.run().unwrap_err();

    assert_eq!(error.kind(), ErrorKind::Usage);
    assert!(error.message().contains("My Notes"), "{error}");
}
