//! The desktop services against a backend that is made up: what it is asked, and that what it answers
//! reaches the app on the UI thread.

use elg_core::ui_tasks::run_ui_tasks;
use elg_core::{Error, ErrorKind};
use elg_platform::desktop::{
    ChooseFolderOptions, DesktopBackend, DialogKind, DialogRequest, Done, FileFilter, NoDesktop,
    Notification, NotificationOutcome, NotificationRequest, OpenFilesOptions, ProgressState,
    SaveFileOptions, begin_session, choose_files, choose_folders, choose_save_file, end_session,
    notify, open_path, open_url, reveal_in_file_manager, set_badge, set_progress,
};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// The queue of tasks for the UI thread, and the session, are the process's: the tests take turns.
static TURN: Mutex<()> = Mutex::new(());

/// What the backend does with what it is asked: it answers from another thread, or never.
#[derive(Default)]
struct Fake {
    dialogs: Mutex<Vec<DialogRequest>>,
    notifications: Mutex<Vec<NotificationRequest>>,
    badges: Mutex<Vec<Option<String>>>,
    progress: Mutex<Vec<(Option<f64>, ProgressState)>>,
    opened_urls: Mutex<Vec<String>>,
    opened_paths: Mutex<Vec<PathBuf>>,
    revealed_paths: Mutex<Vec<PathBuf>>,
    /// What a dialog answers with; none: it drops the reply without answering.
    answer: Mutex<Option<Vec<PathBuf>>>,
    /// What a clickable notification is told.
    outcome: Mutex<Option<NotificationOutcome>>,
    ended: Mutex<u32>,
    /// Whether a dialog keeps its reply, to answer later.
    hold: Mutex<bool>,
    held: Mutex<Vec<Done<Vec<PathBuf>>>>,
}

impl DesktopBackend for Fake {
    fn choose(&self, request: DialogRequest, done: Done<Vec<PathBuf>>) {
        self.dialogs.lock().unwrap().push(request);

        if *self.hold.lock().unwrap() {
            self.held.lock().unwrap().push(done);

            return;
        }

        match self.answer.lock().unwrap().clone() {
            Some(paths) => {
                // From another thread, as a dialog answers.
                std::thread::spawn(move || done(paths)).join().unwrap();
            }
            None => drop(done),
        }
    }

    fn notify(&self, request: NotificationRequest, done: Option<Done<NotificationOutcome>>) {
        self.notifications.lock().unwrap().push(request);

        if let (Some(done), Some(outcome)) = (done, *self.outcome.lock().unwrap()) {
            std::thread::spawn(move || done(outcome)).join().unwrap();
        }
    }

    fn set_badge(&self, text: Option<String>) {
        self.badges.lock().unwrap().push(text);
    }

    fn set_progress(&self, fraction: Option<f64>, state: ProgressState) {
        self.progress.lock().unwrap().push((fraction, state));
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

/// A session over a fake, ended when the test is over.
struct Session {
    fake: Arc<Fake>,
    _turn: std::sync::MutexGuard<'static, ()>,
}

impl Session {
    fn begin() -> Self {
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let fake = Arc::new(Fake::default());

        run_ui_tasks();
        begin_session(fake.clone());

        Self { fake, _turn: turn }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        end_session();
        run_ui_tasks();
    }
}

fn usage_error_of(work: impl FnOnce() + std::panic::UnwindSafe) -> String {
    let payload = std::panic::catch_unwind(work).expect_err("a usage error");
    let error = payload.downcast::<elg_core::Error>().expect("an Error");

    assert_eq!(error.kind(), ErrorKind::Usage);

    error.message().to_owned()
}

#[test]
fn nothing_is_asked_of_the_system_while_no_app_runs() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());

    for message in [
        usage_error_of(|| choose_files(OpenFilesOptions::default(), |_| {})),
        usage_error_of(|| notify(Notification::new("a", "b"))),
        usage_error_of(|| set_badge(Some("1"))),
        usage_error_of(|| set_progress(Some(0.5), ProgressState::Normal)),
    ] {
        assert!(message.contains("App runs"), "{message}");
    }
}

#[test]
fn a_dialog_is_asked_with_clean_filters_and_the_answer_comes_on_the_ui_thread_to_a_callback_that_is_not_send()
 {
    let session = Session::begin();
    let chosen = Rc::new(RefCell::new(None));
    let kept = chosen.clone();

    *session.fake.answer.lock().unwrap() = Some(vec![PathBuf::from("/tmp/a.png")]);

    choose_files(
        OpenFilesOptions {
            filters: vec![FileFilter::new("", &["*.png", ".jpg"])],
            directory: Some("/tmp".into()),
            multiple: true,
        },
        move |files| *kept.borrow_mut() = Some(files),
    );

    // The answer was given from another thread; it is not here until the UI thread runs its tasks.
    assert!(chosen.borrow().is_none());

    run_ui_tasks();

    assert_eq!(*chosen.borrow(), Some(vec![PathBuf::from("/tmp/a.png")]));

    let asked = session.fake.dialogs.lock().unwrap()[0].clone();

    assert_eq!(asked.kind, DialogKind::OpenFiles { multiple: true });
    assert_eq!(asked.filters[0].name, "Files");
    assert_eq!(asked.filters[0].extensions, ["png", "jpg"]);
    assert_eq!(asked.directory, Some(PathBuf::from("/tmp")));
}

#[test]
fn a_save_dialog_asks_for_a_name_and_answers_with_a_path_or_none() {
    let session = Session::begin();
    let saved = Rc::new(RefCell::new(Vec::new()));
    let (first, second) = (saved.clone(), saved.clone());

    *session.fake.answer.lock().unwrap() = Some(vec!["/tmp/out.txt".into()]);
    choose_save_file(
        SaveFileOptions {
            name: "../escape/report.txt".to_owned(),
            ..SaveFileOptions::default()
        },
        move |path| first.borrow_mut().push(path),
    );

    *session.fake.answer.lock().unwrap() = Some(Vec::new());
    choose_save_file(SaveFileOptions::default(), move |path| {
        second.borrow_mut().push(path)
    });
    run_ui_tasks();

    assert_eq!(*saved.borrow(), [Some(PathBuf::from("/tmp/out.txt")), None]);
    assert_eq!(
        session.fake.dialogs.lock().unwrap()[0].kind,
        DialogKind::SaveFile {
            name: "report.txt".to_owned()
        }
    );
}

#[test]
fn a_dialog_that_the_system_loses_answers_that_nothing_was_chosen() {
    let session = Session::begin();
    let answered = Rc::new(Cell::new(None));
    let kept = answered.clone();

    // The fake drops the reply without answering.
    choose_folders(ChooseFolderOptions::default(), move |folders| {
        kept.set(Some(folders.len()))
    });
    run_ui_tasks();

    assert_eq!(answered.get(), Some(0));
    assert_eq!(
        session.fake.dialogs.lock().unwrap()[0].kind,
        DialogKind::Folders { multiple: false }
    );
}

#[test]
fn a_notification_runs_its_click_once_and_only_when_it_was_clicked() {
    let session = Session::begin();
    let clicks = Rc::new(Cell::new(0));
    let (counted, other) = (clicks.clone(), clicks.clone());

    *session.fake.outcome.lock().unwrap() = Some(NotificationOutcome::Dismissed);
    notify(Notification::new("Done", "Saved").on_click(move || counted.set(counted.get() + 1)));
    run_ui_tasks();

    assert_eq!(clicks.get(), 0);

    *session.fake.outcome.lock().unwrap() = Some(NotificationOutcome::Clicked);
    notify(Notification::new("Again", "Saved").on_click(move || other.set(other.get() + 1)));
    run_ui_tasks();
    run_ui_tasks();

    assert_eq!(clicks.get(), 1);

    // One that has nothing to do when clicked is not followed.
    notify(Notification::new("Quiet", ""));

    let asked = session.fake.notifications.lock().unwrap().clone();

    assert_eq!(
        asked.iter().map(|n| n.clickable).collect::<Vec<_>>(),
        [true, true, false]
    );
    assert_eq!(asked[0].title, "Done");
}

#[test]
fn the_badge_and_the_progress_bar_are_passed_on_with_the_fraction_held_to_range() {
    let session = Session::begin();

    set_badge(Some("12"));
    set_badge(None);
    set_progress(Some(1.5), ProgressState::Paused);
    set_progress(Some(f64::NAN), ProgressState::Error);
    set_progress(None, ProgressState::Indeterminate);

    assert_eq!(
        *session.fake.badges.lock().unwrap(),
        [Some("12".to_owned()), None]
    );
    assert_eq!(
        *session.fake.progress.lock().unwrap(),
        [
            (Some(1.0), ProgressState::Paused),
            (Some(0.0), ProgressState::Error),
            (None, ProgressState::Indeterminate)
        ]
    );
}

#[test]
fn the_services_are_the_ui_threads_and_an_other_thread_is_a_usage_error() {
    let session = Session::begin();

    elg_core::set_ui_thread(Some(std::thread::current().id()));

    let message = std::thread::spawn(|| usage_error_of(|| set_badge(Some("1"))))
        .join()
        .unwrap();

    elg_core::set_ui_thread(None);

    assert!(message.contains("UI thread"), "{message}");
    assert!(session.fake.badges.lock().unwrap().is_empty());
}

#[test]
fn the_end_of_the_run_drops_what_waited_for_an_answer_and_tells_the_system() {
    let session = Session::begin();
    let called = Rc::new(Cell::new(false));
    let kept = called.clone();

    // A system that keeps the reply, and answers when the run is over.
    *session.fake.hold.lock().unwrap() = true;
    choose_files(OpenFilesOptions::default(), move |_| kept.set(true));

    let fake = session.fake.clone();

    drop(session);

    assert_eq!(*fake.ended.lock().unwrap(), 1);

    for reply in fake.held.lock().unwrap().drain(..) {
        reply(vec!["/tmp/late".into()]);
    }

    run_ui_tasks();

    assert!(
        !called.get(),
        "an answer that comes after the run is not for the app"
    );
}

#[test]
fn external_launchers_validate_input_require_an_active_session_and_delegate_to_the_backend() {
    {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());

        assert_eq!(
            open_url("https://example.com").unwrap_err().kind(),
            ErrorKind::Usage
        );
        assert_eq!(
            open_path("/tmp/doc.txt").unwrap_err().kind(),
            ErrorKind::Usage
        );
        assert_eq!(
            reveal_in_file_manager("/tmp/doc.txt").unwrap_err().kind(),
            ErrorKind::Usage
        );
    }

    let session = Session::begin();

    assert_eq!(open_url("").unwrap_err().kind(), ErrorKind::Usage);
    assert_eq!(
        open_url("javascript:alert(1)").unwrap_err().kind(),
        ErrorKind::Usage
    );
    assert_eq!(
        open_url("file:///etc/passwd").unwrap_err().kind(),
        ErrorKind::Usage
    );
    assert_eq!(open_path("").unwrap_err().kind(), ErrorKind::Usage);
    assert_eq!(
        reveal_in_file_manager("").unwrap_err().kind(),
        ErrorKind::Usage
    );

    open_url("https://eleganceui.dev/docs").unwrap();
    open_url("mailto:team@example.com").unwrap();
    open_path("/tmp/report.pdf").unwrap();
    reveal_in_file_manager("/tmp/report.pdf").unwrap();

    assert_eq!(
        *session.fake.opened_urls.lock().unwrap(),
        ["https://eleganceui.dev/docs", "mailto:team@example.com"]
    );
    assert_eq!(
        *session.fake.opened_paths.lock().unwrap(),
        [PathBuf::from("/tmp/report.pdf")]
    );
    assert_eq!(
        *session.fake.revealed_paths.lock().unwrap(),
        [PathBuf::from("/tmp/report.pdf")]
    );

    elg_core::set_ui_thread(Some(std::thread::current().id()));
    let off_thread = std::thread::spawn(|| open_url("https://example.com"))
        .join()
        .unwrap();
    elg_core::set_ui_thread(None);

    assert_eq!(off_thread.unwrap_err().kind(), ErrorKind::Usage);

    drop(session);

    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    begin_session(Arc::new(NoDesktop));

    assert_eq!(
        open_url("https://example.com").unwrap_err().kind(),
        ErrorKind::Platform
    );
    assert_eq!(
        open_path("/tmp/doc.txt").unwrap_err().kind(),
        ErrorKind::Platform
    );
    assert_eq!(
        reveal_in_file_manager("/tmp/doc.txt").unwrap_err().kind(),
        ErrorKind::Platform
    );

    end_session();
}
