//! The arena behind the handles of states, computed values, bindings and signals.
//!
//! A handle is an index and a generation, so it is `Copy`: it can be in as many closures as
//! need it. What it names lives as long as the scope that was current when it was made, which is
//! the view that made it: when that scope ends the value is dropped and the handle is stale. Reading
//! a stale handle is a usage error; writing to one does nothing, since nothing can see the value
//! any more (an element that is gone still hears the end of its hover, for one). A handle made
//! with no scope current lives as long as the thread.

use elg_core::throw_usage;
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

/// Names a value in the arena.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Handle {
    index: u32,
    generation: u32,
}

struct Slot {
    generation: u32,
    value: Option<Rc<dyn Any>>,
}

#[derive(Default)]
struct Arena {
    slots: Vec<Slot>,
    free: Vec<u32>,
}

thread_local! {
    static ARENA: RefCell<Arena> = RefCell::new(Arena::default());
}

const STALE: &str =
    "reactive state was used after the view that made it was removed, or on another thread";

/// Puts `value` in the arena, owned by the current scope if there is one.
pub(crate) fn alloc(value: Rc<dyn Any>) -> Handle {
    let handle = ARENA.with(|arena| {
        let mut arena = arena.borrow_mut();

        if let Some(index) = arena.free.pop() {
            let slot = &mut arena.slots[index as usize];

            slot.value = Some(value);

            Handle {
                index,
                generation: slot.generation,
            }
        } else {
            arena.slots.push(Slot {
                generation: 0,
                value: Some(value),
            });

            Handle {
                index: (arena.slots.len() - 1) as u32,
                generation: 0,
            }
        }
    });

    crate::scope::own_handle(handle);

    handle
}

/// The value the handle names, or `None` when the scope that owned it has ended.
pub(crate) fn try_get<T: 'static>(handle: Handle) -> Option<Rc<T>> {
    let found = ARENA.with(|arena| {
        arena
            .borrow()
            .slots
            .get(handle.index as usize)
            .filter(|slot| slot.generation == handle.generation)
            .and_then(|slot| slot.value.clone())
    });

    found?.downcast::<T>().ok()
}

/// Whether `handle` still names a live slot in the arena.
pub(crate) fn is_alive(handle: Handle) -> bool {
    ARENA
        .try_with(|arena| {
            arena
                .borrow()
                .slots
                .get(handle.index as usize)
                .is_some_and(|slot| slot.generation == handle.generation && slot.value.is_some())
        })
        .unwrap_or(false)
}

/// The value the handle names. A usage error when the scope that owned it has ended.
#[track_caller]
pub(crate) fn get<T: 'static>(handle: Handle) -> Rc<T> {
    match try_get(handle) {
        Some(value) => value,
        None => throw_usage(STALE),
    }
}

/// Ends the value the handle names, if it is still there. What it held is dropped after the arena
/// is let go of, since dropping it may free other values.
pub(crate) fn free(handle: Handle) {
    let value = ARENA
        .try_with(|arena| {
            let mut arena = arena.borrow_mut();
            let slot = arena.slots.get_mut(handle.index as usize)?;

            if slot.generation != handle.generation {
                return None;
            }

            slot.generation = slot.generation.wrapping_add(1);

            let value = slot.value.take();

            arena.free.push(handle.index);

            value
        })
        .ok()
        .flatten();

    drop(value);
}

/// How many values are in the arena, for tests that watch that nothing is kept that should not be.
#[doc(hidden)]
pub fn live_handles() -> usize {
    ARENA
        .try_with(|arena| {
            arena
                .borrow()
                .slots
                .iter()
                .filter(|slot| slot.value.is_some())
                .count()
        })
        .unwrap_or(0)
}
