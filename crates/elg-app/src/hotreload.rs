//! Hot patching of a running app, as `dx serve --hot-patch` does it for any Rust program: the server
//! builds the changed functions, sends a jump table, and `subsecond` has the program call the new code
//! through it. What was made by the old code stays as it was, so the roots of the windows are made again
//! (see [`ViewContent::from_fn`](crate::ViewContent::from_fn)); what the app keeps outside the views
//! stays.
//!
//! The messages of the server are not versioned: this and `dx` are of one minor version.

use dioxus_devtools::DevserverMsg;
use elg_paint::{Color, ShapeStyle};
use elg_reactive::State;
use elg_ui::{DecorationExt, If, IntoView, Prop, Text, View, ViewExt};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once};

/// How the last patch went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PatchStatus {
    /// A build is running.
    Building,
    /// The build or the patch failed: the first line of what it said.
    Failed(String),
    /// A patch was applied, in this many milliseconds.
    Reloaded(u64),
    /// Nothing is going on.
    Idle,
}

/// The badge of a status: Building in blue, the error in red, "Reloaded (N ms)" in green, and nothing
/// for Idle. A window puts it over its content.
pub(crate) fn status_badge(status: State<PatchStatus>) -> View {
    let text = Prop::from_fn(move || match status.get() {
        PatchStatus::Building => "Building…".to_owned(),
        PatchStatus::Failed(line) => line,
        PatchStatus::Reloaded(ms) => format!("Reloaded ({ms} ms)"),
        PatchStatus::Idle => String::new(),
    });
    let color = Prop::from_fn(move || {
        ShapeStyle::Color(match status.get() {
            PatchStatus::Building => Color::new(0.1, 0.4, 0.9, 1.0),
            PatchStatus::Failed(_) => Color::new(0.85, 0.15, 0.15, 1.0),
            _ => Color::new(0.1, 0.6, 0.3, 1.0),
        })
    });
    let shown = Prop::from_fn(move || !matches!(status.get(), PatchStatus::Idle));

    If::new(
        shown,
        Text::new(text)
            .foreground_style(Color::WHITE)
            .padding(6.0)
            .background(color),
    )
    .into_view()
}

/// How many patches were applied: a window that has seen fewer makes its root again.
static PATCHES: AtomicU64 = AtomicU64::new(0);

/// The last thing the server said, with a number that grows when it says something.
static STATUS: Mutex<(u64, PatchStatus)> = Mutex::new((0, PatchStatus::Idle));

/// The number of patches applied.
pub(crate) fn patches() -> u64 {
    PATCHES.load(Ordering::Acquire)
}

/// The number of the last thing that the server said: a window made now has heard all before it.
pub(crate) fn status_version() -> u64 {
    STATUS.lock().unwrap_or_else(|e| e.into_inner()).0
}

/// What the server said last, if it said something since `seen`; `seen` is then its number.
pub(crate) fn status_since(seen: &mut u64) -> Option<PatchStatus> {
    let guard = STATUS.lock().unwrap_or_else(|e| e.into_inner());

    if guard.0 == *seen {
        return None;
    }

    *seen = guard.0;

    Some(guard.1.clone())
}

fn say(status: PatchStatus) {
    let mut guard = STATUS.lock().unwrap_or_else(|e| e.into_inner());

    *guard = (guard.0 + 1, status);
}

/// What a message of the server asks for, for the process `pid`. `apply` takes a jump table, and says
/// why it could not when it could not. Returns whether the code was patched.
pub(crate) fn handle(
    message: DevserverMsg,
    pid: u32,
    apply: &mut dyn FnMut(subsecond::JumpTable) -> Result<(), String>,
) -> bool {
    match message {
        DevserverMsg::HotPatchStart | DevserverMsg::FullReloadStart => {
            say(PatchStatus::Building);

            false
        }
        DevserverMsg::FullReloadFailed => {
            say(PatchStatus::Failed("the build failed".to_owned()));

            false
        }
        DevserverMsg::HotReload(patch) => {
            // For another program that the server runs, or for no code at all (assets and the like).
            let Some(table) = patch.jump_table.filter(|_| patch.for_pid == Some(pid)) else {
                return false;
            };

            match apply(table) {
                Ok(()) => {
                    PATCHES.fetch_add(1, Ordering::AcqRel);
                    say(PatchStatus::Reloaded(patch.ms_elapsed));

                    true
                }
                Err(problem) => {
                    say(PatchStatus::Failed(problem));

                    false
                }
            }
        }
        _ => false,
    }
}

/// Connects to the server of `dx`, once. Where the program is not run by `dx` there is no server, and
/// nothing happens.
pub(crate) fn connect() {
    static ONCE: Once = Once::new();

    ONCE.call_once(|| {
        dioxus_devtools::connect(|message| {
            let patched = handle(message, std::process::id(), &mut |table| {
                // SAFETY: the table is the one that the server built for this program, which is what
                // `apply_patch` asks for; a table of another build is refused by the server, which
                // checks the pid.
                unsafe { subsecond::apply_patch(table) }.map_err(|error| error.to_string())
            });

            // Wakes the loop of the app, which looks at what changed.
            let _ = patched;
            elg_core::ui_tasks::post_ui_task(|| {});
        });
    });
}

/// What the tests take turns with: the patches and the status are of the process.
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

/// A jump table that jumps nowhere, for the tests that do not patch.
#[cfg(test)]
pub(crate) fn empty_table() -> subsecond::JumpTable {
    subsecond::JumpTable {
        lib: std::path::PathBuf::new(),
        map: Default::default(),
        aslr_reference: 0,
        new_base_address: 0,
        ifunc_count: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus_devtools::HotReloadMsg;

    fn patch(pid: Option<u32>, table: bool) -> DevserverMsg {
        DevserverMsg::HotReload(HotReloadMsg {
            jump_table: table.then(empty_table),
            for_pid: pid,
            ms_elapsed: 42,
            ..HotReloadMsg::default()
        })
    }

    #[test]
    fn a_patch_for_this_process_is_applied_and_counted_and_says_how_long_it_took() {
        let _turn = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let before = patches();
        let mut applied = 0;
        let patched = handle(patch(Some(7), true), 7, &mut |_| {
            applied += 1;

            Ok(())
        });
        let mut seen = 0;

        assert!(patched);
        assert_eq!(applied, 1);
        assert_eq!(patches(), before + 1);
        assert_eq!(status_since(&mut seen), Some(PatchStatus::Reloaded(42)));
        assert_eq!(status_since(&mut seen), None, "said once");
    }

    #[test]
    fn a_patch_for_another_process_or_with_no_code_is_not_applied() {
        let _turn = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let before = patches();
        let mut applied = 0;
        let mut count = |_| {
            applied += 1;

            Ok(())
        };

        assert!(!handle(patch(Some(8), true), 7, &mut count));
        assert!(!handle(patch(Some(7), false), 7, &mut count));
        assert!(!handle(patch(None, true), 7, &mut count));
        assert_eq!(applied, 0);
        assert_eq!(patches(), before);
    }

    #[test]
    fn a_patch_that_cannot_be_applied_is_not_counted_and_says_why() {
        let _turn = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let before = patches();
        let patched = handle(patch(Some(7), true), 7, &mut |_| {
            Err("a layout changed".into())
        });
        let mut seen = 0;

        assert!(!patched);
        assert_eq!(patches(), before);
        assert_eq!(
            status_since(&mut seen),
            Some(PatchStatus::Failed("a layout changed".into()))
        );
    }

    #[test]
    fn the_start_of_a_build_and_its_failure_are_what_the_badge_says() {
        let _turn = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let mut seen = 0;

        handle(DevserverMsg::HotPatchStart, 7, &mut |_| Ok(()));

        assert_eq!(status_since(&mut seen), Some(PatchStatus::Building));

        handle(DevserverMsg::FullReloadFailed, 7, &mut |_| Ok(()));

        assert_eq!(
            status_since(&mut seen),
            Some(PatchStatus::Failed("the build failed".into()))
        );
    }
}
