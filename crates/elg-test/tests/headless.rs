//! End-to-end headless tests for `elg-test`: every test here runs with no display server and no
//! GPU adapter.

use eleganceui::prelude::*;
use elg_platform::desktop::{
    ChooseFolderOptions, DialogKind, Notification, NotificationOutcome, OpenFilesOptions,
    ProgressState, SaveFileOptions, choose_files, choose_folders, choose_save_file, notify,
    open_path, open_url, reveal_in_file_manager, set_badge, set_progress,
};
use elg_platform::primary_modifier;
use elg_platform::storage;
use elg_platform::storage::database::{
    DatabaseError, Query, Record, Schema, Transaction, checks, database,
};
use elg_platform::storage::web::{Cookie, SameSite};
use elg_platform::storage::{Secret, SecretError, Storage};
use elg_test::{
    FakeClipboard, FakeDesktop, FakeStorage, Pixels, TestClock, TestWindow, TestWindowOptions,
};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

#[component]
fn Counter(initial: i32) -> impl IntoView {
    let mut count = State::new(initial);

    elg! {
        VStack(spacing: 8) {
            Text("Count: {count}")
            Button("Increment", move || count += 1)
            Button("Reset", move || count.set(initial))
        }
    }
}

#[test]
fn mounts_a_component_at_size_and_scale_and_presses_buttons_by_accessibility_label() {
    let mut window = TestWindow::sized_with_scale(elg! { Counter(initial: 5) }, 320.0, 240.0, 2.0);
    let frame = window.step();

    assert_eq!(frame.scene.size, Size::new(320.0, 240.0));
    assert_eq!(frame.scene.scale, 2.0);
    assert_eq!(window.text_labels(), ["Count: 5"]);
    assert!(window.find(AccessRole::Button, "Increment").is_some());

    assert!(window.press_by_label("Increment"));
    assert_eq!(window.text_labels(), ["Count: 6"]);

    assert!(window.click_by_label("Increment"));
    assert_eq!(window.text_labels(), ["Count: 7"]);

    assert!(window.press(AccessRole::Button, "Reset"));
    assert_eq!(window.text_labels(), ["Count: 5"]);

    // Missing labels return false without panicking.
    assert!(!window.press_by_label("Does Not Exist"));
    assert!(!window.click_by_label("Does Not Exist"));
    assert!(!window.focus_by_label("Does Not Exist"));

    let resized = window.resize(400.0, 300.0);

    assert_eq!(resized.scene.size, Size::new(400.0, 300.0));

    let rescaled = window.set_scale(1.5);

    assert_eq!(rescaled.scene.scale, 1.5);
}

#[test]
fn disabled_controls_cannot_be_pressed_and_focus_is_readable_through_accessibility() {
    let disabled = State::new(true);
    let clicks = Rc::new(Cell::new(0));
    let count = clicks.clone();
    let name = State::new(String::new());
    let view = VStack::new()
        .child(
            Button::new("Submit", move || count.set(count.get() + 1))
                .into_view()
                .disabled(disabled),
        )
        .child(TextField::new("Username", name.binding()));

    let mut window = TestWindow::sized(view, 300.0, 200.0);

    assert_eq!(window.focused_node(), None);
    assert!(!window.press_by_label("Submit"));
    assert_eq!(clicks.get(), 0);

    disabled.set(false);
    window.step();

    assert!(window.press_by_label("Submit"));
    assert_eq!(clicks.get(), 1);

    assert!(window.find_by_placeholder("Username").is_some());
    assert!(window.focus_by_label("Username"));

    let focused = window.focused_node().expect("text field is focused");

    assert_eq!(focused.info.role, AccessRole::TextField);
    assert_eq!(focused.info.placeholder, "Username");

    window.type_text("alice");
    assert_eq!(name.get(), "alice");

    assert!(window.set_value_by_label("Username", "bob"));
    assert_eq!(name.get(), "bob");
}

#[test]
fn advancing_the_test_clock_runs_timers_hover_delays_and_lifecycle_hooks() {
    let events = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let appear_log = events.clone();
    let disappear_log = events.clone();
    let timer_log = events.clone();
    let hover_log = events.clone();
    let visible = State::new(true);

    let view = If::new(
        visible,
        Rectangle()
            .fill(Color::hex(0x0A84FF))
            .frame(80.0, 80.0)
            .on_appear(move || {
                appear_log.borrow_mut().push("appear");

                let timer_log = timer_log.clone();

                std::mem::forget(after(1.5, move || {
                    timer_log.borrow_mut().push("timer");
                }));
            })
            .on_disappear(move || {
                disappear_log.borrow_mut().push("disappear");
            })
            .on_hover_change(move |inside| {
                if inside {
                    hover_log.borrow_mut().push("hover");
                }
            })
            .hover_delay(HoverDelay {
                enter: 0.5,
                exit: 0.0,
            }),
    );

    let mut window = TestWindow::with_options(
        view,
        TestWindowOptions::new().size(200.0, 200.0).time(100.0),
    );

    assert_eq!(*events.borrow(), ["appear"]);

    window.move_to(100.0, 100.0);
    window.advance(0.25);
    assert_eq!(*events.borrow(), ["appear"]);

    window.advance(0.35);
    assert_eq!(*events.borrow(), ["appear", "hover"]);

    window.advance(1.0);
    assert_eq!(*events.borrow(), ["appear", "hover", "timer"]);

    visible.set(false);
    window.step();
    assert_eq!(*events.borrow(), ["appear", "hover", "timer", "disappear"]);
}

#[test]
fn pointer_drag_double_click_right_click_scroll_and_keys_reach_views() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let dbl = log.clone();
    let rclick = log.clone();
    let dragged = log.clone();
    let scrolled = log.clone();
    let keyed = log.clone();

    let view = VStack::new()
        .child(
            Rectangle()
                .fill(Color::hex(0x34C759))
                .frame(120.0, 60.0)
                .on_double_click(move |_| dbl.borrow_mut().push("double".to_owned()))
                .on_pointer(move |event| {
                    if event.kind == PointerKind::Down && event.button == PointerButton::Right {
                        rclick.borrow_mut().push("right".to_owned());
                        true
                    } else {
                        false
                    }
                })
                .recognize(DragGesture::new().on_ended(move |event| {
                    dragged
                        .borrow_mut()
                        .push(format!("drag:{:.0}", event.translation.x));
                }))
                .on_scroll(move |event| {
                    scrolled
                        .borrow_mut()
                        .push(format!("scroll:{:.0}", event.dy));
                    true
                })
                .focusable(true)
                .on_key(move |event| {
                    if event.kind == KeyKind::Down && event.key == Key::Enter {
                        keyed.borrow_mut().push("enter".to_owned());
                        true
                    } else {
                        false
                    }
                }),
        )
        .into_view();

    let mut window = TestWindow::sized(view, 200.0, 200.0);

    window.double_click(100.0, 100.0);
    window.right_click(100.0, 100.0);
    window.drag((80.0, 100.0), (120.0, 100.0), 4);
    window.scroll(100.0, 100.0, 0.0, 24.0);
    window.press_key(Key::Tab);
    window.press_key(Key::Enter);

    assert_eq!(
        *log.borrow(),
        ["double", "right", "drag:40", "scroll:24", "enter"]
    );
}

#[test]
fn fake_clipboard_supports_copy_paste_rich_formats_and_error_injection() {
    let text = State::new("hello".to_owned());
    let clipboard = Rc::new(FakeClipboard::new());
    let view = TextField::new("Edit", text.binding());
    let mut window = TestWindow::with_options(
        view,
        TestWindowOptions::new()
            .size(240.0, 80.0)
            .clipboard(clipboard.clone()),
    );

    assert!(window.focus_by_label("Edit"));
    window.press_key_with(Key::Letter('A'), primary_modifier());
    window.press_key_with(Key::Letter('C'), primary_modifier());

    assert_eq!(clipboard.written(), ["hello"]);
    assert_eq!(clipboard.text().as_deref(), Some("hello"));

    clipboard.set_text("replaced");
    window.press_key_with(Key::Letter('V'), primary_modifier());

    assert_eq!(text.get(), "replaced");

    // Rich formats and failure injection via elg_platform::Clipboard.
    let img = ClipboardImage::new(1, 1, vec![10, 20, 30, 255]).unwrap();

    elg_platform::Clipboard::set_html(clipboard.as_ref(), "<b>hi</b>", Some("hi")).unwrap();
    assert_eq!(clipboard.html().as_deref(), Some("<b>hi</b>"));
    assert_eq!(clipboard.text().as_deref(), Some("hi"));

    elg_platform::Clipboard::set_image(clipboard.as_ref(), &img).unwrap();
    assert_eq!(clipboard.image(), Some(img));

    elg_platform::Clipboard::set_files(clipboard.as_ref(), &[PathBuf::from("/tmp/a.txt")]).unwrap();
    assert_eq!(clipboard.files(), Some(vec![PathBuf::from("/tmp/a.txt")]));

    clipboard.set_fails(true);
    assert!(elg_platform::Clipboard::text(clipboard.as_ref()).is_err());
    clipboard.set_fails(false);

    clipboard.clear();
    assert_eq!(clipboard.files(), None);
}

#[test]
fn fake_desktop_handles_dialogs_notifications_badges_and_links_without_os_services() {
    let desktop = FakeDesktop::new();

    desktop.queue_dialog_response(["/tmp/opened.txt"]);
    desktop.queue_dialog_response(["/tmp/saved.txt"]);
    desktop.queue_dialog_response(["/tmp/folder"]);
    desktop.set_notification_outcome(NotificationOutcome::Clicked);

    let opened = Rc::new(RefCell::new(Vec::<PathBuf>::new()));
    let saved = Rc::new(RefCell::new(None::<PathBuf>));
    let folder = Rc::new(RefCell::new(Vec::<PathBuf>::new()));
    let notified = Rc::new(Cell::new(false));

    let opened_out = opened.clone();
    let saved_out = saved.clone();
    let folder_out = folder.clone();
    let notified_out = notified.clone();

    let view = VStack::new()
        .child(Button::new("Ask", move || {
            let opened_out = opened_out.clone();
            let saved_out = saved_out.clone();
            let folder_out = folder_out.clone();
            let notified_out = notified_out.clone();

            choose_files(OpenFilesOptions::default(), move |paths| {
                *opened_out.borrow_mut() = paths;
            });
            choose_save_file(
                SaveFileOptions {
                    name: "draft.txt".to_owned(),
                    ..SaveFileOptions::default()
                },
                move |path| {
                    *saved_out.borrow_mut() = path;
                },
            );
            choose_folders(ChooseFolderOptions::default(), move |paths| {
                *folder_out.borrow_mut() = paths;
            });
            notify(Notification::new("Done", "Saved").on_click(move || {
                notified_out.set(true);
            }));
            set_badge(Some("4"));
            set_progress(Some(0.5), ProgressState::Normal);
            open_path("/tmp/opened.txt").unwrap();
            reveal_in_file_manager("/tmp/opened.txt").unwrap();
        }))
        .child(Link::url(
            "Docs",
            "https://eleganceui.github.io/elegance-docs/",
        ));

    let mut window = TestWindow::with_options(
        view,
        TestWindowOptions::new()
            .size(300.0, 200.0)
            .desktop(desktop.clone()),
    );

    assert!(window.press_by_label("Ask"));
    assert!(window.press_by_label("Docs"));

    assert_eq!(*opened.borrow(), [PathBuf::from("/tmp/opened.txt")]);
    assert_eq!(*saved.borrow(), Some(PathBuf::from("/tmp/saved.txt")));
    assert_eq!(*folder.borrow(), [PathBuf::from("/tmp/folder")]);
    assert!(notified.get());
    assert_eq!(desktop.dialog_requests().len(), 3);
    assert!(matches!(
        desktop.dialog_requests()[1].kind,
        DialogKind::SaveFile { .. }
    ));
    assert_eq!(desktop.badges(), [Some("4".to_owned())]);
    assert_eq!(desktop.progress(), [(Some(0.5), ProgressState::Normal)]);
    assert_eq!(
        desktop.opened_urls(),
        ["https://eleganceui.github.io/elegance-docs/"]
    );
    assert_eq!(desktop.opened_paths(), [PathBuf::from("/tmp/opened.txt")]);
    assert_eq!(desktop.revealed_paths(), [PathBuf::from("/tmp/opened.txt")]);

    desktop.set_launcher_error(Some("blocked".to_owned()));
    assert!(open_url("https://example.com").is_err());

    drop(window);
    assert_eq!(desktop.end_session_count(), 1);
}

/// A counter that is saved as it changes, and shows what kept it from being saved.
#[component]
fn SavedCounter() -> impl IntoView {
    let saved = storage::kv().get::<i32>("count").ok().flatten();
    let mut count = State::new(saved.unwrap_or(0));
    let failure = State::new(String::new());
    let add = move || {
        count += 1;

        if let Err(error) = storage::kv().set("count", count.get()) {
            failure.set(error.to_string());
        }
    };

    elg! {
        VStack(spacing: 8) {
            Text("Count: {count}")
            Text("{failure}")
            Button("Increment", add)
        }
    }
}

fn saved_counter(storage: &Arc<FakeStorage>) -> TestWindow {
    TestWindow::with_options(
        elg! { SavedCounter() },
        TestWindowOptions::new().storage(storage.clone()),
    )
}

#[test]
fn a_view_finds_what_a_window_before_it_saved_and_other_tests_do_not() {
    let storage = FakeStorage::new();
    let mut window = saved_counter(&storage);

    assert!(window.press_by_label("Increment"));
    assert!(window.press_by_label("Increment"));
    drop(window);

    assert!(
        saved_counter(&storage)
            .text_labels()
            .contains(&"Count: 2".to_owned())
    );

    let fresh = TestWindow::new(elg! { SavedCounter() });

    assert!(fresh.text_labels().contains(&"Count: 0".to_owned()));
}

#[test]
fn a_view_is_told_that_the_storage_is_full_and_goes_on() {
    let storage = FakeStorage::new();
    let mut window = saved_counter(&storage);

    storage.set_error(Some("the storage is full"));
    assert!(window.press_by_label("Increment"));

    let labels = window.text_labels();

    assert!(labels.contains(&"Count: 1".to_owned()), "{labels:?}");
    assert!(labels.contains(&"the storage is full".to_owned()));

    storage.set_error(None);
    assert_eq!(storage::kv().get::<i32>("count"), Ok(None));
}

/// Shows the secret of a person who is signed in, and what the storage answers to one who signs in.
fn account(shown: State<String>) -> impl IntoView {
    Text::new(move || shown.get()).task(move |task| {
        task.spawn_future(async move {
            let secure = storage::secure();

            shown.set(match secure.get("token").await {
                Ok(Some(token)) => format!("signed in with {}", token.expose()),
                Ok(None) => match secure.set("token", "abc").await {
                    Ok(()) => "signed in".to_owned(),
                    Err(error) => error.to_string(),
                },
                Err(error) => error.to_string(),
            });
        });
    })
}

#[test]
fn a_view_finds_the_secret_that_an_earlier_window_saved_and_shows_why_it_cannot() {
    let storage = FakeStorage::new();
    let labels = || {
        let shown = State::new(String::new());
        let options = TestWindowOptions::new().storage(storage.clone());
        let mut window = TestWindow::with_options(account(shown), options);

        window.settle(10);
        window.text_labels()
    };

    assert_eq!(labels(), ["signed in"]);
    assert_eq!(labels(), ["signed in with abc"]);

    storage.set_secret_error(Some(SecretError::Locked));

    assert_eq!(labels(), ["the keychain is locked"]);
}

#[test]
fn a_secret_is_apart_from_the_values_and_its_text_is_in_no_debug_output() {
    let storage = FakeStorage::new();
    let _installed = storage.install();
    let secret = Secret::from("hunter2");

    assert_eq!(format!("{:?}", Some(secret.clone())), "Some(Secret(..))");
    assert_eq!(block_on(storage::secure().set("password", secret)), Ok(()));
    assert_eq!(storage::kv().keys(), Ok(Vec::new()));

    let too_large = storage::secure().set("password", "x".repeat(storage::MAX_SECRET_BYTES + 1));

    assert_eq!(block_on(too_large), Err(SecretError::TooLarge));

    // The one that was there is left alone.
    let kept = block_on(storage::secure().get("password"))
        .unwrap()
        .unwrap();

    assert_eq!(kept.expose(), "hunter2");
    assert_eq!(block_on(storage::secure().remove("password")), Ok(()));
    assert_eq!(block_on(storage::secure().get("password")), Ok(None));
    assert!(matches!(
        block_on(storage::secure().get("")),
        Err(SecretError::Failed(error)) if error.kind() == ErrorKind::Usage
    ));
}

#[test]
fn the_databases_of_the_fake_storage_pass_the_checks_of_every_backend() {
    let storage = FakeStorage::new();
    let _installed = storage.install();

    block_on(checks::run());
}

fn notes() -> Schema {
    Schema::new(|first| first.add_table("notes", "id"))
}

#[test]
fn a_folder_of_the_fake_storage_is_found_again_apart_from_the_rest_and_fails_with_it() {
    let fake = FakeStorage::new();
    let _installed = fake.install();
    let usual = Storage::new("com.example.test").unwrap();
    let in_folder = || usual.clone().folder("/try-out");

    in_folder().kv().set("theme", "dark").unwrap();

    assert_eq!(in_folder().kv().get("theme"), Ok(Some("dark".to_owned())));
    assert_eq!(usual.kv().get::<String>("theme"), Ok(None));
    assert!(!PathBuf::from("/try-out").exists());

    // The last folder counts, wherever the storage was before.
    let by_way_of_another = usual.clone().folder("/other").folder("/try-out");

    assert_eq!(
        by_way_of_another.kv().get("theme"),
        Ok(Some("dark".to_owned()))
    );

    fake.set_error(Some("the disk is full"));

    assert!(in_folder().kv().get::<String>("theme").is_err());
}

#[test]
fn each_storage_in_a_folder_has_a_session_of_its_own_as_on_a_desktop() {
    let fake = FakeStorage::new();
    let _installed = fake.install();
    let in_folder = || Storage::new("com.example.test").unwrap().folder("/try-out");
    let (one, other) = (in_folder(), in_folder());

    one.session().set("draft", "Hello").unwrap();

    assert_eq!(
        one.clone().session().get("draft"),
        Ok(Some("Hello".to_owned()))
    );
    assert_eq!(other.session().get::<String>("draft"), Ok(None));
    assert!(one == one.clone() && one != other);
}

#[test]
fn a_thread_that_is_handed_a_storage_of_the_test_saves_to_the_fake_one() {
    let fake = FakeStorage::new();
    let _installed = fake.install();
    let storage = Storage::new("com.example.test").unwrap();

    let worker = std::thread::spawn(move || {
        storage.kv().set("theme", "dark").unwrap();
        block_on(storage.secure().set("token", "secret")).unwrap();

        let notes = block_on(storage.database("notes", notes())).unwrap();

        block_on(notes.put("notes", Record::new().with("id", 7))).unwrap();
        notes
    });
    let notes = worker.join().unwrap();

    assert_eq!(storage::kv().get("theme"), Ok(Some("dark".to_owned())));
    assert_eq!(
        block_on(storage::secure().get("token")),
        Ok(Some(Secret::from("secret")))
    );
    assert_eq!(block_on(notes.count("notes", Query::all())), Ok(1));

    fake.set_database_error(Some(DatabaseError::Full));

    assert_eq!(
        block_on(notes.count("notes", Query::all())),
        Err(DatabaseError::Full)
    );
}

/// Adds a note as it appears, and shows how many there are.
fn notes_view(shown: State<String>) -> impl IntoView {
    Text::new(move || shown.get()).task(move |task| {
        task.spawn_future(async move {
            let count = async {
                let notes = database("notes", notes()).await?;
                let count = notes.count("notes", Query::all()).await?;

                notes
                    .put("notes", Record::new().with("id", count as i64))
                    .await?;
                notes.count("notes", Query::all()).await
            };

            shown.set(match count.await {
                Ok(count) => format!("{count} notes"),
                Err(error) => error.to_string(),
            });
        });
    })
}

#[test]
fn a_view_finds_the_records_of_an_earlier_window_and_shows_why_it_cannot() {
    let storage = FakeStorage::new();
    let labels = || {
        let shown = State::new(String::new());
        let options = TestWindowOptions::new().storage(storage.clone());
        let mut window = TestWindow::with_options(notes_view(shown), options);

        window.settle(10);
        window.text_labels()
    };

    assert_eq!(labels(), ["1 notes"]);
    assert_eq!(labels(), ["2 notes"]);

    storage.set_database_error(Some(DatabaseError::Full));

    assert_eq!(labels(), ["there is no room left for the database"]);
}

#[test]
fn an_open_database_fails_with_the_error_that_a_test_sets_and_works_again() {
    let storage = FakeStorage::new();
    let _installed = storage.install();
    let notes = block_on(database("notes", notes())).unwrap();
    let add = || Transaction::new().put("notes", Record::new().with("id", 1));

    storage.set_database_error(Some(DatabaseError::Outdated));
    assert_eq!(block_on(notes.commit(add())), Err(DatabaseError::Outdated));
    assert_eq!(
        block_on(notes.commit(Transaction::new())),
        Err(DatabaseError::Outdated)
    );
    assert_eq!(
        block_on(notes.query("notes", Query::all().limit(0))),
        Err(DatabaseError::Outdated)
    );

    storage.set_database_error(None);
    assert_eq!(block_on(notes.commit(add())), Ok(()));
    assert_eq!(block_on(notes.commit(Transaction::new())), Ok(()));
}

#[test]
fn a_change_that_opens_the_database_and_writes_to_it_does_not_undo_that() {
    let storage = FakeStorage::new();
    let _installed = storage.install();
    let first = block_on(database("notes", notes())).unwrap();
    let note = |id: i64| Record::new().with("id", id);
    let writes_meanwhile = |schema: Schema, id: i64| {
        Transaction::new().update("notes", 1, move |_| {
            let same = block_on(database("notes", schema))?;

            block_on(same.put("notes", note(id)))?;

            Ok(Some(note(1)))
        })
    };

    let written = first.commit(writes_meanwhile(notes(), 2));

    assert_eq!(block_on(written), Err(DatabaseError::Blocked));
    assert_eq!(
        block_on(first.query("notes", Query::all())),
        Ok(vec![note(2)])
    );

    let later = || notes().then(|second| second.add_table("folders", "name"));
    let upgraded = first.commit(writes_meanwhile(later(), 3));

    assert_eq!(block_on(upgraded), Err(DatabaseError::Outdated));

    let last = block_on(database("notes", later())).unwrap();

    assert_eq!(
        block_on(last.query("notes", Query::all())),
        Ok(vec![note(2), note(3)])
    );
}

/// The answer, which the fake storage has at once.
fn block_on<T>(answer: impl Future<Output = T>) -> T {
    let mut answer = std::pin::pin!(answer);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());

    match answer.as_mut().poll(&mut context) {
        std::task::Poll::Ready(answer) => answer,
        std::task::Poll::Pending => panic!("the fake storage has not answered"),
    }
}

#[test]
fn cookies_are_over_by_the_test_clock_and_are_told_with_their_attributes() {
    let clock = TestClock::at(100.0);
    let storage = FakeStorage::new();
    let _installed = storage.install();
    let cookies = storage::web::cookies();
    let minute = Duration::from_secs(60);
    let hour_from_now = SystemTime::now() + 60 * minute;

    cookies.set(Cookie::new("session", "1")).unwrap();
    cookies
        .set(Cookie::new("minute", "2").max_age(minute))
        .unwrap();
    cookies
        .set(Cookie::new("hour", "3").expires(hour_from_now))
        .unwrap();
    cookies
        .set(Cookie::new("elsewhere", "4").path("/app"))
        .unwrap();

    assert_eq!(cookies.get("minute"), Ok(Some("2".to_owned())));
    assert_eq!(cookies.get("elsewhere"), Ok(None));
    assert_eq!(storage.cookies().len(), 4);

    clock.advance(61.0);
    assert_eq!(cookies.get("minute"), Ok(None));
    assert_eq!(cookies.get("hour"), Ok(Some("3".to_owned())));

    clock.advance(3600.0);
    assert_eq!(cookies.get("hour"), Ok(None));

    // The path is a part of which cookie it is.
    cookies.remove("elsewhere").unwrap();
    assert_eq!(storage.cookies()[1].path, "/app");
    cookies
        .remove(Cookie::new("elsewhere", "").path("/app"))
        .unwrap();
    assert_eq!(
        cookies.all().unwrap(),
        [("session".to_owned(), "1".to_owned())]
    );
}

#[test]
fn a_test_clock_makes_no_cookie_older_until_it_is_moved() {
    let storage = FakeStorage::new();
    let _installed = storage.install();
    let cookies = storage::web::cookies();
    let minute = Duration::from_secs(60);

    cookies
        .set(Cookie::new("age", "1").max_age(minute))
        .unwrap();
    cookies
        .set(Cookie::new("date", "2").expires(SystemTime::now() + minute))
        .unwrap();

    // Each begins at another time than the clock before it.
    for start in [1000.0, 0.0] {
        let _clock = TestClock::at(start);

        assert_eq!(storage.cookies().len(), 2, "{start}");
    }

    let clock = TestClock::start();

    clock.advance(30.0);
    assert_eq!(storage.cookies().len(), 2);

    // As far as a clock goes, which is later than any date.
    clock.set(f64::MAX);
    assert!(storage.cookies().is_empty());
    cookies
        .set(Cookie::new("age", "1").max_age(Duration::MAX))
        .unwrap();
}

#[test]
fn a_cookie_is_found_by_all_that_a_browser_tells_them_apart_by() {
    let storage = FakeStorage::new();
    let _installed = storage.install();
    let cookies = storage::web::cookies();
    let of_site = |domain: &str| Cookie::new("a", "1").domain(domain);
    let apart = Cookie::new("b", "").partitioned(true);

    cookies.set(of_site("example.com")).unwrap();
    cookies.set(of_site(".Example.com")).unwrap();
    assert_eq!(storage.cookies().len(), 1);

    cookies.remove("a").unwrap();
    assert_eq!(storage.cookies().len(), 1);
    cookies.remove(of_site("EXAMPLE.com")).unwrap();
    assert!(storage.cookies().is_empty());

    cookies.set(apart.clone().secure(true)).unwrap();
    cookies.set(Cookie::new("b", "")).unwrap();
    assert_eq!(storage.cookies().len(), 2);

    // It needs no `secure` to be removed.
    cookies.remove(apart).unwrap();
    assert_eq!(storage.cookies().len(), 1);
    assert!(!storage.cookies()[0].partitioned);
}

#[test]
fn a_cookie_that_a_browser_would_drop_is_an_error_and_is_not_set() {
    let storage = FakeStorage::new();
    let _installed = storage.install();
    let cookies = storage::web::cookies();
    let cookie = Cookie::new("a", "1").same_site(SameSite::None);

    assert_eq!(
        cookies.set(cookie.clone()).unwrap_err().kind(),
        ErrorKind::Usage
    );
    assert!(storage.cookies().is_empty());

    cookies.set(cookie.secure(true)).unwrap();
    cookies
        .set(Cookie::new("__Host-b", "2").secure(true))
        .unwrap();
    cookies.remove("__Host-b").unwrap();

    assert_eq!(storage.cookies().len(), 1);
}

#[test]
fn an_installed_storage_is_in_use_until_it_is_dropped_in_any_order() {
    let (one, other) = (FakeStorage::new(), FakeStorage::new());
    let first = one.install();
    let second = other.install();

    storage::session().set("draft", "Hello").unwrap();
    drop(first);
    assert_eq!(
        storage::session().get("draft"),
        Ok(Some("Hello".to_owned()))
    );

    storage::kv().set("theme", "dark").unwrap();
    other.restart();
    assert_eq!(storage::session().get::<String>("draft"), Ok(None));
    assert_eq!(storage::kv().get("theme"), Ok(Some("dark".to_owned())));

    drop(second);
    assert_eq!(
        storage::kv().get::<String>("theme").unwrap_err().kind(),
        ErrorKind::Usage
    );
}

#[test]
fn popovers_open_in_the_default_floating_layer_and_clock_and_pixels_guard_bad_input() {
    let open = State::new(false);
    let view = Button::new("Menu", move || open.set(true))
        .into_view()
        .popover(open.binding(), || Text::new("Popover body"));

    let mut window = TestWindow::with_options(
        view,
        TestWindowOptions::new().size(f32::NAN, -10.0).scale(0.0),
    );

    // Invalid size/scale fell back to safe defaults without panicking.
    assert_eq!(window.size(), Size::new(800.0, 600.0));
    assert_eq!(window.scale(), 1.0);

    assert!(window.press_by_label("Menu"));
    assert!(window.floats_at().is_some());
    assert!(window.find_by_label("Popover body").is_some());

    // Nested TestClock restores outer override on drop, and ignores negative/NaN advances.
    {
        let outer = TestClock::at(50.0);

        outer.advance(-5.0);
        outer.advance(f64::NAN);
        assert_eq!(outer.now(), 50.0);

        {
            let inner = TestClock::at(200.0);

            assert_eq!(inner.now(), 200.0);
        }

        assert_eq!(outer.now(), 50.0);
    }

    // Pixels checks bounds and dimensions without panicking.
    assert!(Pixels::new(2, 2, vec![0; 3]).is_none());
    let pixels = Pixels::new(1, 1, vec![1, 2, 3, 255]).unwrap();

    assert_eq!(pixels.at(0, 0), Some([1, 2, 3, 255]));
    assert_eq!(pixels.at(1, 0), None);
}

#[test]
fn a_test_clock_says_which_day_it_is_until_it_is_dropped() {
    use elg_core::Date;

    let day = |text: &str| text.parse::<Date>().expect("a date");
    let real = Date::today();
    let outer = TestClock::start();

    assert!(Date::today() >= real);
    outer.set_today(day("2001-12-30"));

    {
        let inner = TestClock::start();

        assert_eq!(Date::today(), day("2001-12-30"));
        inner.set_today(day("2000-02-29"));
        assert_eq!(Date::today(), day("2000-02-29"));
    }

    assert_eq!(Date::today(), day("2001-12-30"));
    drop(outer);
    assert!(Date::today() >= real);
}
