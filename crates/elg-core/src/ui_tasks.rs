//! Tasks posted to the UI thread.
//!
//! [`post_to_ui_thread`] works from any thread. The UI thread drains the queue with
//! [`run_ui_tasks`] at a point between events. Tasks that Elegance posts for itself belong to one
//! app run and are dropped when that run ends; the app's own tasks wait for the next run.

use crate::AppCode;
use crate::app_errors::{AppException, reporting_app_errors, run_app_code};
use crate::sync::lock;
use std::any::Any;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Mutex};

type Work = Box<dyn FnOnce() + Send>;

struct Task {
    work: Work,
    /// Posted by the app, so it outlives the run it was posted in.
    app: bool,
    run: u64,
}

struct QueueState {
    tasks: VecDeque<Task>,
    run: u64,
}

static QUEUE: Mutex<QueueState> = Mutex::new(QueueState {
    tasks: VecDeque::new(),
    run: 0,
});
static WAKER: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

/// Installs the function that wakes the UI thread when a task is posted, or removes it.
pub fn set_ui_task_waker(waker: Option<Arc<dyn Fn() + Send + Sync>>) {
    *lock(&WAKER) = waker;
}

fn post(work: Work, app: bool) {
    {
        let mut queue = lock(&QUEUE);
        let run = queue.run;
        queue.tasks.push_back(Task { work, app, run });
    }
    let waker = lock(&WAKER).clone();
    if let Some(waker) = waker {
        waker();
    }
}

/// Runs `task` on the UI thread, after the tasks posted before it. Callable from any thread.
/// Posted while no app runs, it waits for the next run.
pub fn post_to_ui_thread(task: impl FnOnce() + Send + 'static) {
    post(Box::new(task), true);
}

/// Posts a task on behalf of Elegance itself. It is dropped if its run ends first.
pub fn post_ui_task(task: impl FnOnce() + Send + 'static) {
    post(Box::new(task), false);
}

/// Starts a run: Elegance's tasks from earlier runs are dropped unrun.
pub fn begin_ui_tasks() {
    let dropped: Vec<Task> = {
        let mut queue = lock(&QUEUE);
        queue.run = queue.run.wrapping_add(1);
        let run = queue.run;
        let (keep, stale): (VecDeque<Task>, VecDeque<Task>) = std::mem::take(&mut queue.tasks)
            .into_iter()
            .partition(|task| task.app || task.run == run);
        queue.tasks = keep;
        stale.into()
    };
    // Dropped outside the lock: a captured value may post a task as it goes.
    drop(dropped);
}

/// Ends a run: Elegance's tasks that have not run are dropped, the app's stay queued.
pub fn end_ui_tasks() {
    let dropped: Vec<Task> = {
        let mut queue = lock(&QUEUE);
        let (keep, drop): (VecDeque<Task>, VecDeque<Task>) = std::mem::take(&mut queue.tasks)
            .into_iter()
            .partition(|t| t.app);
        queue.tasks = keep;
        drop.into()
    };
    drop(dropped);
}

/// Runs every task that was queued when it was called, in order. Returns whether any ran.
///
/// A task that panics is reported as [`AppCode::Task`] and the rest still run. Outside an app
/// run the rest go back to the front of the queue and the panic propagates.
pub fn run_ui_tasks() -> bool {
    crate::elg_zone!("ui tasks");

    let (mut tasks, current_run) = {
        let mut queue = lock(&QUEUE);
        (std::mem::take(&mut queue.tasks), queue.run)
    };
    let mut ran = false;
    while let Some(task) = tasks.pop_front() {
        if !task.app && task.run != current_run {
            drop(task);
            continue;
        }
        ran = true;
        if !reporting_app_errors() {
            if let Err(payload) = catch_unwind(AssertUnwindSafe(task.work)) {
                let mut queue = lock(&QUEUE);
                for task in tasks.into_iter().rev() {
                    queue.tasks.push_front(task);
                }
                drop(queue);
                resume_unwind(payload);
            }
        } else {
            run_app_code(AppCode::Task, task.work);
        }
    }
    ran
}

/// Hands a panic caught on a foreign thread to the UI thread, where it is reported as
/// [`AppCode::Callback`].
pub fn deliver_foreign_exception(payload: Box<dyn Any + Send>) {
    post_ui_task(move || {
        crate::app_errors::report_app_exception(AppException::new(payload), AppCode::Callback);
    });
}

/// Runs `work`, a callback that a foreign thread made, so that nothing escapes it: a panic goes
/// to the UI thread through [`deliver_foreign_exception`].
pub fn run_foreign_callback(work: impl FnOnce()) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(work)) {
        deliver_foreign_exception(payload);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_errors::*;
    use crate::{ErrorAction, throw_usage};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The queue is process-wide, so tests that touch it take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        let guard = lock(&SERIAL);
        end_ui_tasks();
        while !lock(&QUEUE).tasks.is_empty() {
            lock(&QUEUE).tasks.clear();
        }
        guard
    }

    fn log() -> Arc<Mutex<Vec<&'static str>>> {
        Arc::default()
    }

    #[test]
    fn tasks_run_in_posting_order_and_a_throwing_task_leaves_the_rest() {
        let _guard = serial();
        let seen = log();
        for name in ["a", "b", "c"] {
            let seen = seen.clone();
            post_to_ui_thread(move || {
                lock(&seen).push(name);
                if name == "a" {
                    throw_usage("boom");
                }
            });
        }
        // Outside a run the panic reaches the caller, and the rest wait at the front.
        let result = catch_unwind(AssertUnwindSafe(run_ui_tasks));
        assert_eq!(
            result
                .unwrap_err()
                .downcast_ref::<crate::Error>()
                .unwrap()
                .message(),
            "boom"
        );
        assert_eq!(*lock(&seen), ["a"]);
        assert!(run_ui_tasks());
        assert_eq!(*lock(&seen), ["a", "b", "c"]);
    }

    #[test]
    fn while_an_app_runs_a_throwing_task_is_reported_and_the_next_tasks_run() {
        let _guard = serial();
        begin_app_errors();
        let ran = Arc::new(AtomicUsize::new(0));
        post_to_ui_thread(|| throw_usage("first"));
        let counter = ran.clone();
        post_to_ui_thread(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        run_ui_tasks();
        assert_eq!(ran.load(Ordering::Relaxed), 1);
        let mut heard = Vec::new();
        let ended = handle_app_errors(&mut |exception, code| {
            heard.push((exception.message(), code));
            ErrorAction::Resume
        });
        assert!(ended.is_none());
        assert_eq!(heard, [("first".to_owned(), AppCode::Task)]);
        end_app_errors();
    }

    #[test]
    fn elegance_tasks_of_one_run_do_not_run_in_the_next() {
        let _guard = serial();
        let seen = log();
        begin_ui_tasks();
        let (a, b) = (seen.clone(), seen.clone());
        post_ui_task(move || lock(&a).push("elegance"));
        post_to_ui_thread(move || lock(&b).push("app"));
        end_ui_tasks();
        begin_ui_tasks();
        run_ui_tasks();
        assert_eq!(*lock(&seen), ["app"]);
        end_ui_tasks();
    }

    #[test]
    fn dropping_a_stale_task_that_posts_a_task_does_not_deadlock() {
        struct PostsOnDrop;
        impl Drop for PostsOnDrop {
            fn drop(&mut self) {
                post_to_ui_thread(|| {});
            }
        }
        let _guard = serial();
        begin_ui_tasks();
        let held = PostsOnDrop;
        post_ui_task(move || drop(held));
        begin_ui_tasks();
        end_ui_tasks();
        run_ui_tasks();
    }

    #[test]
    fn tasks_can_be_posted_from_other_threads_and_wake_the_ui_thread() {
        let _guard = serial();
        let woken = Arc::new(AtomicUsize::new(0));
        let counter = woken.clone();
        set_ui_task_waker(Some(Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })));
        let seen = log();
        let posted = seen.clone();
        std::thread::spawn(move || post_to_ui_thread(move || lock(&posted).push("other thread")))
            .join()
            .unwrap();
        set_ui_task_waker(None);
        assert_eq!(woken.load(Ordering::Relaxed), 1);
        run_ui_tasks();
        assert_eq!(*lock(&seen), ["other thread"]);
    }

    #[test]
    fn a_foreign_callback_that_panics_reaches_the_ui_thread_as_an_app_exception() {
        let _guard = serial();
        begin_app_errors();
        std::thread::spawn(|| run_foreign_callback(|| panic!("from afar")))
            .join()
            .unwrap();
        run_ui_tasks();
        let mut heard = Vec::new();
        handle_app_errors(&mut |exception, code| {
            heard.push((exception.message(), code));
            ErrorAction::Resume
        });
        assert_eq!(heard, [("from afar".to_owned(), AppCode::Callback)]);
        end_app_errors();
    }
}
