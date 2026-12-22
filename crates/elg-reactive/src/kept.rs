//! The states of a body that runs more than once: each run gets back the states the last one made.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::panic::Location;
use std::rc::Rc;

/// Where a state was made in a run: the place in the source, its type, and how many states of that type that
/// place had made before it in the run (more than one in a loop).
type Key = (&'static Location<'static>, TypeId, usize);

struct Kept {
    /// The handle of the state (a `State<T>`).
    state: Box<dyn Any>,
    /// Ends the state.
    end: Box<dyn Fn()>,
}

#[derive(Default)]
struct Run {
    /// How many states of each place and type this run has made.
    made: HashMap<(&'static Location<'static>, TypeId), usize>,
    /// The states this run has asked for.
    asked: HashSet<Key>,
}

struct Inner {
    states: RefCell<HashMap<Key, Kept>>,
    /// The run that is going on.
    run: RefCell<Option<Run>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let states = std::mem::take(&mut *self.states.borrow_mut());
        for (_, kept) in states {
            (kept.end)();
        }
    }
}

/// The states of a body that runs again, such as that of a view: what [`State::new`](crate::State::new) makes
/// while [`run`](Self::run) runs the body is kept here, and the next run gets each state back where it makes one
/// at the same place in the source, of the same type and as many states of that type into the run.
///
/// A state is known by where it is made, not by how many states were made before it, so a state made only on
/// some runs (in an `if`) does not take the place of another. Of the states made at one place, as in a loop,
/// each run gets them back in the order it makes them. A state that a run does not make is ended when the run
/// is over, as SwiftUI and Compose forget the state of what is no longer shown.
///
/// What else a body makes (computed values, effects, timers) belongs to the scope that is current, as anywhere.
#[derive(Clone)]
pub struct KeptStates {
    inner: Rc<Inner>,
}

thread_local! {
    /// The states of the body that is running, if one is.
    static CURRENT: RefCell<Option<KeptStates>> = const { RefCell::new(None) };
}

impl KeptStates {
    /// No states yet. They end with this, and with its clones.
    pub fn new() -> Self {
        Self {
            inner: Rc::new(Inner {
                states: RefCell::new(HashMap::new()),
                run: RefCell::new(None),
            }),
        }
    }

    /// Runs `body`, whose states are kept here: those it makes where the last run made them are given back.
    /// Those the last run made and this one does not are ended once it is over, if it ends well.
    pub fn run<R>(&self, body: impl FnOnce() -> R) -> R {
        let outer_run = self.inner.run.replace(Some(Run::default()));
        let nested = outer_run.is_some();
        let outer = CURRENT.with(|current| current.replace(Some(self.clone())));
        let restore = Restore {
            states: self,
            outer: Some(outer),
            outer_run: Some(outer_run),
        };

        let result = body();

        let asked = restore.finish();

        if nested {
            if let Some(outer_run) = self.inner.run.borrow_mut().as_mut() {
                outer_run.asked.extend(asked);
            }
        } else {
            self.forget_all_but(&asked);
        }

        result
    }

    /// Ends the states whose keys are not in `asked`.
    fn forget_all_but(&self, asked: &HashSet<Key>) {
        let gone: Vec<Kept> = {
            let mut states = self.inner.states.borrow_mut();
            let keys: Vec<Key> = states
                .keys()
                .filter(|key| !asked.contains(key))
                .copied()
                .collect();

            keys.iter().filter_map(|key| states.remove(key)).collect()
        };

        for kept in gone {
            (kept.end)();
        }
    }

    /// The state made at `place` in the run that is going on, given back or made with `make`.
    fn state<T: 'static>(
        &self,
        place: &'static Location<'static>,
        make: impl FnOnce() -> crate::State<T>,
    ) -> crate::State<T> {
        let key = {
            let mut run = self.inner.run.borrow_mut();
            let run = run.get_or_insert_with(Run::default);
            let made = run.made.entry((place, TypeId::of::<T>())).or_insert(0);
            let key = (place, TypeId::of::<T>(), *made);

            *made += 1;
            run.asked.insert(key);

            key
        };

        let found = self
            .inner
            .states
            .borrow()
            .get(&key)
            .and_then(|kept| kept.state.downcast_ref::<crate::State<T>>().copied())
            .filter(crate::State::is_alive);

        if let Some(state) = found {
            return state;
        }

        // Allocated without a scope so `KeptStates` owns disposal directly (avoiding unbounded
        // dead-handle accumulation in an internal `Scope::handles` vector).
        let state = crate::scope::without_scope(make);
        let kept = Kept {
            state: Box::new(state),
            end: Box::new(move || state.dispose()),
        };

        self.inner.states.borrow_mut().insert(key, kept);

        state
    }
}

impl Default for KeptStates {
    fn default() -> Self {
        Self::new()
    }
}

/// Puts back what was current before a run, also when the body panics.
struct Restore<'a> {
    states: &'a KeptStates,
    outer: Option<Option<KeptStates>>,
    outer_run: Option<Option<Run>>,
}

impl Restore<'_> {
    /// The states that the run asked for, once it is over.
    fn finish(mut self) -> HashSet<Key> {
        self.put_back().map(|run| run.asked).unwrap_or_default()
    }

    fn put_back(&mut self) -> Option<Run> {
        if let Some(outer) = self.outer.take() {
            CURRENT.with(|current| {
                let _old = current.replace(outer);
            });
        }

        let outer_run = self.outer_run.take()?;

        self.states.inner.run.replace(outer_run)
    }
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        // A body that panicked forgets nothing: what it did not get to is still there for the next run.
        self.put_back();
    }
}

/// The state that `make` makes, or, while a body whose states are kept runs, the one it made at `place` before.
pub(crate) fn kept_or<T: 'static>(
    place: &'static Location<'static>,
    make: impl FnOnce() -> crate::State<T>,
) -> crate::State<T> {
    let current = CURRENT.with(|current| current.borrow().clone());

    match current {
        Some(states) => states.state(place, make),
        None => make(),
    }
}

/// Runs `f` with no states kept: what it makes is new each time.
pub(crate) fn without_kept<R>(f: impl FnOnce() -> R) -> R {
    let outer = CURRENT.with(|current| current.replace(None));
    let _restore = PutBack(Some(outer));

    f()
}

struct PutBack(Option<Option<KeptStates>>);

impl Drop for PutBack {
    fn drop(&mut self) {
        if let Some(outer) = self.0.take() {
            CURRENT.with(|current| {
                let _old = current.replace(outer);
            });
        }
    }
}
