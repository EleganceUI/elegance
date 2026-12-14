//! The host of a module: what it shows, and what a build or a load that comes after another does.
//! The modules are made in the process, as `load` says, so that no library is needed.

use elg_geometry::{Point, ProposedSize};
use elg_hot_reload::{
    Change, HotReload, HotReloadOptions, HotReloadShow, HotReloadStatus, LoadFn, ModuleViews,
    PreviewViews,
};
use elg_reactive::{State, flush_effects, run_lifecycle_actions};
use elg_ui::{EnvironmentValues, IntoView, LifecycleExt, Mount, Rectangle, TreeRef, View, ViewExt};
use std::cell::RefCell;
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

/// A view that says when it came and when it went.
fn noting(log: &Log, name: &'static str) -> View {
    let (came, went) = (log.clone(), log.clone());

    Rectangle
        .into_view()
        .frame(10.0, 10.0)
        .on_appear(move || came.borrow_mut().push(format!("+{name}")))
        .on_disappear(move || went.borrow_mut().push(format!("-{name}")))
}

/// What a load gives: a root, and previews with these names, each of which notes itself.
fn views(log: &Log, root: Option<&'static str>, previews: &[&'static str]) -> ModuleViews {
    ModuleViews {
        root: root.map(|name| {
            let log = log.clone();

            Rc::new(move || noting(&log, name)) as Rc<dyn Fn() -> View>
        }),
        previews: previews
            .iter()
            .map(|name| {
                let log = log.clone();
                let name = *name;

                PreviewViews {
                    name: name.to_owned(),
                    make: Rc::new(move || noting(&log, name)),
                }
            })
            .collect(),
    }
}

/// Loads in turn what `results` holds, and fails with an error for what is `Err`.
fn loads(results: Vec<Result<ModuleViews, String>>) -> LoadFn {
    let mut results = results.into_iter();

    Box::new(move |_, _| results.next().expect("a load that was not expected"))
}

/// The view, mounted, with what its effects and its lifecycle are up to done.
struct Shown {
    _tree: TreeRef,
    _mount: Mount,
}

fn show(host: &HotReload) -> Shown {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &host.view(), EnvironmentValues::new());

    tree.place_settled(
        mount.root(),
        Point::default(),
        ProposedSize {
            width: Some(300.0),
            height: Some(300.0),
        },
    );
    settle();

    Shown {
        _tree: tree,
        _mount: mount,
    }
}

fn settle() {
    flush_effects();
    run_lifecycle_actions();
}

fn options(show: HotReloadShow) -> HotReloadOptions {
    // In a folder that is there, which is where a build runs.
    HotReloadOptions {
        show,
        ..HotReloadOptions::new(std::env::temp_dir().join("elg-host-views.so"))
    }
}

fn load(host: &HotReload) {
    host.found(Change::Module);
    host.tick();
    settle();
}

fn taken(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn a_host_with_no_module_is_waiting_and_shows_that() {
    let log = Log::default();
    let host = HotReload::with(options(HotReloadShow::Root), loads(vec![]), false);
    let _shown = show(&host);

    assert_eq!(host.status(), HotReloadStatus::Waiting);
    assert!(log.borrow().is_empty());
}

#[test]
fn a_load_that_succeeds_unmounts_the_views_of_the_one_before_and_shows_its_own() {
    let log = Log::default();
    let host = HotReload::with(
        options(HotReloadShow::Root),
        loads(vec![
            Ok(views(&log, Some("first"), &[])),
            Ok(views(&log, Some("second"), &[])),
        ]),
        false,
    );
    let _shown = show(&host);

    load(&host);

    assert_eq!(taken(&log), ["+first"]);
    assert!(matches!(host.status(), HotReloadStatus::Reloaded(_)));

    load(&host);

    // The old views are gone, and the new ones are of the new module.
    assert_eq!(taken(&log), ["+second", "-first"]);
}

#[test]
fn a_load_that_is_refused_keeps_the_views_that_are_shown_and_says_why() {
    let log = Log::default();
    let refusal = "built with other headers\nrestart the app".to_owned();
    let host = HotReload::with(
        options(HotReloadShow::Root),
        loads(vec![
            Ok(views(&log, Some("first"), &[])),
            Err(refusal),
            Ok(views(&log, Some("second"), &[])),
        ]),
        false,
    );
    let _shown = show(&host);

    load(&host);
    taken(&log);
    load(&host);

    assert_eq!(
        host.status(),
        HotReloadStatus::Failed("built with other headers".into())
    );
    assert_eq!(
        host.output(),
        ["built with other headers", "restart the app"]
    );
    // Nothing was unmounted.
    assert!(taken(&log).is_empty());

    // A load that succeeds clears it.
    load(&host);

    assert!(matches!(host.status(), HotReloadStatus::Reloaded(_)));
    assert!(host.output().is_empty());
}

#[test]
fn the_previews_of_a_load_are_its_own_and_the_one_that_is_picked_stays_picked() {
    let log = Log::default();
    let host = HotReload::with(
        options(HotReloadShow::Previews),
        loads(vec![
            Ok(views(&log, None, &["a", "b"])),
            Ok(views(&log, None, &["c", "d"])),
        ]),
        false,
    );
    let _shown = show(&host);

    load(&host);

    // The first of the previews is the one that is picked.
    assert_eq!(taken(&log), ["+a"]);

    host.pick_preview(1);
    settle();

    assert_eq!(taken(&log), ["+b", "-a"]);

    // The next load has previews of its own, and the second is still the one that is picked.
    load(&host);

    assert_eq!(taken(&log), ["+d", "-b"]);
}

#[test]
fn reloaded_leaves_the_badge_after_a_moment() {
    elg_core::set_time_override(Some(100.0));

    let log = Log::default();
    let host = HotReload::with(
        options(HotReloadShow::Root),
        loads(vec![Ok(views(&log, Some("first"), &[]))]),
        false,
    );
    let _shown = show(&host);

    load(&host);

    assert!(matches!(host.status(), HotReloadStatus::Reloaded(_)));

    elg_reactive::run_due_timers(101.0);

    assert!(matches!(host.status(), HotReloadStatus::Reloaded(_)));

    elg_reactive::run_due_timers(103.0);

    assert_eq!(host.status(), HotReloadStatus::Idle);

    elg_core::set_time_override(None);
}

#[test]
fn what_a_module_keeps_is_made_again_by_a_load_and_what_the_host_keeps_is_not() {
    // The module has a counter that its view makes; the host's is outside.
    let hosted = State::new(0);
    let made = Rc::new(RefCell::new(Vec::new()));
    let module = |made: &Rc<RefCell<Vec<State<i32>>>>| {
        let made = made.clone();

        ModuleViews {
            root: Some(Rc::new(move || {
                let own = State::new(0);

                own.set(own.get() + 1);
                made.borrow_mut().push(own);

                Rectangle.into_view().frame(10.0, 10.0)
            })),
            previews: Vec::new(),
        }
    };
    let host = HotReload::with(
        options(HotReloadShow::Root),
        loads(vec![Ok(module(&made)), Ok(module(&made))]),
        false,
    );
    let _shown = show(&host);

    load(&host);
    hosted.set(5);
    made.borrow()[0].set(7);
    load(&host);

    assert_eq!(made.borrow().len(), 2);
    assert_eq!(
        made.borrow()[1].get(),
        1,
        "the new module's own state starts again"
    );
    assert_eq!(hosted.get(), 5);
}

#[test]
fn a_build_that_fails_keeps_the_views_and_says_what_it_said_until_a_load_succeeds() {
    if !elg_platform::process::POSIX {
        return;
    }

    let log = Log::default();
    let host = HotReload::with(
        HotReloadOptions {
            build_command: Some("echo compiling; echo error: oops >&2; exit 1".into()),
            ..options(HotReloadShow::Root)
        },
        loads(vec![
            Ok(views(&log, Some("first"), &[])),
            Ok(views(&log, Some("second"), &[])),
        ]),
        false,
    );
    let _shown = show(&host);

    load(&host);
    taken(&log);

    host.found(Change::Source);
    host.tick();

    assert_eq!(host.status(), HotReloadStatus::Building);

    let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);

    while host.status() == HotReloadStatus::Building && std::time::Instant::now() < limit {
        std::thread::sleep(std::time::Duration::from_millis(10));
        host.tick();
    }

    assert_eq!(host.status(), HotReloadStatus::Failed("compiling".into()));
    assert_eq!(host.output(), ["compiling", "error: oops"]);
    settle();
    assert!(taken(&log).is_empty(), "the views are still there");

    load(&host);

    assert!(host.output().is_empty());
    assert_eq!(taken(&log), ["+second", "-first"]);
}

#[test]
fn a_host_that_is_dropped_while_it_builds_ends_the_build_and_what_it_started() {
    if !elg_platform::process::POSIX {
        return;
    }

    let folder = std::env::temp_dir().join(format!("elg-host-drop-{}", std::process::id()));

    std::fs::create_dir_all(&folder).unwrap();

    let pid_file = folder.join("pid");
    let command = format!("sleep 60 & echo $! > {}; wait", pid_file.display());
    let host = HotReload::with(
        HotReloadOptions {
            build_command: Some(command),
            ..HotReloadOptions::new(folder.join("views.so"))
        },
        loads(vec![]),
        false,
    );

    host.found(Change::Source);
    host.tick();

    let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);

    while !pid_file.exists() && std::time::Instant::now() < limit {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let sleeper: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let alive = |pid: u32| {
        // `ps` says nothing of a process that is gone, and Z of one that is dead and not yet waited for.
        std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .map(|output| {
                let state = String::from_utf8_lossy(&output.stdout);
                let state = state.trim();

                !state.is_empty() && !state.starts_with('Z')
            })
            .unwrap_or(false)
    };

    assert!(alive(sleeper));

    let started = std::time::Instant::now();

    drop(host);

    // The drop does not wait for the sleep that holds the output of the build open.
    assert!(started.elapsed() < std::time::Duration::from_secs(10));

    let limit = std::time::Instant::now() + std::time::Duration::from_secs(5);

    while alive(sleeper) && std::time::Instant::now() < limit {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    assert!(!alive(sleeper), "the build outlived its host");

    let _ = std::fs::remove_dir_all(&folder);
}
