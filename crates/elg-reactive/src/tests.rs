use crate::*;
use elg_core::Error;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

fn log() -> Log {
    Rc::default()
}

fn push(log: &Log, text: impl Into<String>) {
    log.borrow_mut().push(text.into());
}

/// A scope that stays current for the length of a test, as effects need.
struct Owner {
    _guard: ScopeGuard,
    _scope: Scope,
}

fn owner() -> Owner {
    let scope = Scope::new();
    Owner {
        _guard: scope.enter(),
        _scope: scope,
    }
}

#[test]
fn state_is_shared_between_clones() {
    let a = State::new(1);
    let b = a;
    b.set(5);
    assert_eq!(a.get(), 5);
    a.update(|v| *v += 1);
    assert_eq!(b.peek(), 6);
}

#[test]
fn an_effect_runs_at_once_and_again_after_a_flush_when_its_state_changed() {
    let _owner = owner();
    let (count, runs) = (State::new(0), log());
    let (c, r) = (count, runs.clone());
    effect(move || push(&r, format!("count {}", c.get())));
    assert_eq!(*runs.borrow(), ["count 0"]);
    count.set(1);
    assert_eq!(runs.borrow().len(), 1, "a write runs no effect itself");
    flush_effects();
    assert_eq!(*runs.borrow(), ["count 0", "count 1"]);
    count.set(1);
    flush_effects();
    assert_eq!(runs.borrow().len(), 2, "an equal write is not a change");
    count.update(|_| {});
    flush_effects();
    assert_eq!(runs.borrow().len(), 3, "update always counts");
}

#[test]
fn an_effect_is_scheduled_at_most_once_until_it_runs() {
    let _owner = owner();
    let (count, runs) = (State::new(0), log());
    let (c, r) = (count, runs.clone());
    effect(move || push(&r, format!("{}", c.get())));
    count.set(1);
    count.set(2);
    count.set(3);
    flush_effects();
    assert_eq!(*runs.borrow(), ["0", "3"]);
}

#[test]
fn a_batch_groups_writes_into_one_effect_run() {
    let _owner = owner();
    let (a, b, runs) = (State::new(0), State::new(0), log());
    let (a2, b2, r) = (a, b, runs.clone());
    effect(move || push(&r, format!("{}+{}", a2.get(), b2.get())));
    batch(|| {
        a.set(1);
        b.set(2);
        assert_eq!(runs.borrow().len(), 1);
    });
    assert_eq!(*runs.borrow(), ["0+0", "1+2"]);
}

#[test]
fn untrack_reads_without_subscribing_and_effects_inside_it_still_track() {
    let _owner = owner();
    let (tracked, hidden, runs) = (State::new(0), State::new(0), log());
    let (t, h, r) = (tracked, hidden, runs.clone());
    effect(move || {
        let seen = untrack(|| h.get());
        push(&r, format!("{} {seen}", t.get()));
    });
    hidden.set(1);
    flush_effects();
    assert_eq!(runs.borrow().len(), 1);
    tracked.set(1);
    flush_effects();
    assert_eq!(*runs.borrow(), ["0 0", "1 1"]);

    let (inner, inner_runs) = (State::new(0), log());
    let (i, r) = (inner, inner_runs.clone());
    untrack(|| effect(move || push(&r, format!("{}", i.get()))));
    inner.set(1);
    flush_effects();
    assert_eq!(inner_runs.borrow().len(), 2);
}

#[test]
fn disposing_a_scope_ends_its_effects() {
    let guard_scope = Scope::new();
    let (count, runs) = (State::new(0), log());
    {
        let (c, r) = (count, runs.clone());
        let _guard = guard_scope.enter();
        effect(move || push(&r, format!("{}", c.get())));
    }
    count.set(1);
    drop(guard_scope);
    flush_effects();
    assert_eq!(
        *runs.borrow(),
        ["0"],
        "the scheduled effect was disposed with its scope"
    );
    count.set(2);
    flush_effects();
    assert_eq!(runs.borrow().len(), 1);
}

#[test]
fn scopes_run_cleanups_in_reverse_after_disposing_effects() {
    let order = log();
    let scope = Scope::new();
    for name in ["first", "second", "third"] {
        let order = order.clone();
        scope.on_end(move || push(&order, name));
    }
    drop(scope);
    assert_eq!(*order.borrow(), ["third", "second", "first"]);
}

#[test]
fn effects_need_an_owner() {
    let result = catch_unwind(|| effect(|| {}));
    let payload = result.unwrap_err();
    assert!(
        payload
            .downcast_ref::<Error>()
            .is_some_and(|e| e.message().contains("effect()"))
    );
}

#[test]
fn effects_that_keep_retriggering_each_other_are_reported() {
    let _owner = owner();
    let (x, y) = (State::new(0), State::new(0));
    let (x1, y1) = (x, y);
    effect(move || y1.set(x1.get() + 1));
    let (x2, y2) = (x, y);
    effect(move || x2.set(y2.get() + 1));
    let result = catch_unwind(flush_effects);
    let payload = result.unwrap_err();
    assert!(
        payload
            .downcast_ref::<Error>()
            .is_some_and(|e| e.message().contains("re-triggering"))
    );
    assert!(!has_scheduled_effects());
}

#[test]
fn a_batch_inside_an_effect_leaves_what_it_schedules_until_the_effect_is_done() {
    let _owner = owner();
    let (trigger, written, seen) = (State::new(0), State::new(0), log());
    let (t, w, r) = (trigger, written, seen.clone());
    effect(move || {
        if t.get() > 0 {
            let value = t.get();
            batch(|| w.set(value));
            push(&r, "writer done");
        }
    });
    let (w, r) = (written, seen.clone());
    effect(move || push(&r, format!("reader {}", w.get())));
    seen.borrow_mut().clear();
    trigger.set(1);
    flush_effects();
    assert_eq!(*seen.borrow(), ["writer done", "reader 1"]);
}

#[test]
fn a_flush_asked_for_inside_a_flush_leaves_the_effects_to_the_one_running() {
    let _owner = owner();
    let (first, second, seen) = (State::new(0), State::new(0), log());
    let (f, s2, r) = (first, second, seen.clone());
    effect(move || {
        if f.get() > 0 {
            s2.set(f.get());
            flush_effects();
            push(&r, "first done");
        }
    });
    let (s2, r) = (second, seen.clone());
    effect(move || push(&r, format!("second {}", s2.get())));
    seen.borrow_mut().clear();
    first.set(1);
    flush_effects();
    assert_eq!(*seen.borrow(), ["first done", "second 1"]);
}

#[test]
fn no_flush_runs_while_effects_are_deferred() {
    let _owner = owner();
    let (state, runs) = (State::new(0), log());
    let (s, r) = (state, runs.clone());
    effect(move || push(&r, format!("{}", s.get())));
    {
        let _defer = DeferEffects::new();
        state.set(1);
        flush_effects();
        assert_eq!(runs.borrow().len(), 1);
    }
    assert!(has_scheduled_effects());
    flush_effects();
    assert_eq!(runs.borrow().len(), 2);
}

#[test]
fn an_effect_that_throws_leaves_the_effects_after_it_scheduled() {
    let _owner = owner();
    let (state, runs) = (State::new(0), log());
    let s = state;
    effect(move || {
        if s.get() == 1 {
            panic!("effect failed");
        }
    });
    let (s, r) = (state, runs.clone());
    effect(move || push(&r, format!("{}", s.get())));
    state.set(1);
    assert!(catch_unwind(AssertUnwindSafe(flush_effects)).is_err());
    assert!(has_scheduled_effects());
    flush_effects();
    assert_eq!(*runs.borrow(), ["0", "1"]);
}

#[test]
fn an_effect_disposed_while_it_runs_does_not_subscribe_to_what_it_reads_afterwards() {
    let (stop, later) = (State::new(false), State::new(0));
    let scope = Rc::new(RefCell::new(Some(Scope::new())));
    let (s, l, sc) = (stop, later, scope.clone());
    let guard = scope.borrow().as_ref().unwrap().enter();
    effect(move || {
        if s.get() {
            sc.borrow_mut().take();
            l.get();
        }
    });
    drop(guard);
    stop.set(true);
    flush_effects();
    assert!(scope.borrow().is_none());
    later.set(1);
    assert!(
        !has_scheduled_effects(),
        "the disposed effect did not subscribe to what it read"
    );
}

#[test]
fn an_effects_later_runs_create_effects_in_the_scope_that_owns_it() {
    let (on, count) = (State::new(false), State::new(0));
    let inner_runs = Rc::new(RefCell::new(0));
    let scope = Scope::new();
    {
        let (o, c, runs) = (on, count, inner_runs.clone());
        let _guard = scope.enter();
        effect(move || {
            if o.get() {
                let (c, runs) = (c, runs.clone());
                effect(move || {
                    c.get();
                    *runs.borrow_mut() += 1;
                });
            }
        });
    }
    on.set(true);
    flush_effects();
    assert_eq!(*inner_runs.borrow(), 1);
    count.set(1);
    flush_effects();
    assert_eq!(*inner_runs.borrow(), 2);
    drop(scope);
    count.set(2);
    flush_effects();
    assert_eq!(
        *inner_runs.borrow(),
        2,
        "dropping the scope ended both effects"
    );
    assert!(!has_scope());
}

#[test]
fn priority_effects_run_first_in_the_order_they_were_scheduled() {
    let _owner = owner();
    let (state, seen) = (State::new(0), log());
    for (name, priority) in [
        ("normal a", false),
        ("priority a", true),
        ("normal b", false),
        ("priority b", true),
    ] {
        let (s, r) = (state, seen.clone());
        start_effect(
            move || {
                s.get();
                push(&r, name);
            },
            priority,
        );
    }
    seen.borrow_mut().clear();
    state.set(1);
    flush_effects();
    assert_eq!(
        *seen.borrow(),
        ["priority a", "priority b", "normal a", "normal b"]
    );
}

#[test]
fn the_waker_hears_about_the_first_scheduled_effect_only() {
    let _owner = owner();
    let (state, wakes) = (State::new(0), Rc::new(RefCell::new(0)));
    let s = state;
    effect(move || {
        s.get();
    });
    let w = wakes.clone();
    set_effects_waker(Some(Rc::new(move || *w.borrow_mut() += 1)));
    state.set(1);
    state.set(2);
    assert_eq!(*wakes.borrow(), 1);
    flush_effects();
    state.set(3);
    assert_eq!(*wakes.borrow(), 2);
    set_effects_waker(None);
}

#[test]
fn effects_run_with_the_transaction_that_was_active_when_they_were_scheduled() {
    let _owner = owner();
    let (state, seen) = (
        State::new(0),
        Rc::new(RefCell::new(Vec::<Option<i32>>::new())),
    );
    let (s, r) = (state, seen.clone());
    effect(move || {
        s.get();
        r.borrow_mut()
            .push(current_transaction().and_then(|t| t.downcast_ref::<i32>().copied()));
    });
    let previous = begin_transaction(Some(Rc::new(7_i32)));
    state.set(1);
    end_transaction(previous);
    state.set(2);
    flush_effects();
    // The write after the transaction ended did not clear the tag the earlier write left.
    assert_eq!(*seen.borrow(), [None, Some(7)]);
    assert_eq!(
        take_flush_transaction().and_then(|t| t.downcast_ref::<i32>().copied()),
        Some(7)
    );
    assert!(take_flush_transaction().is_none());
    let update = current_update();
    end_update();
    assert_eq!(current_update(), update + 1);
}

#[test]
fn nested_transactions_restore_the_outer_one() {
    let outer = begin_transaction(Some(Rc::new(1_i32)));
    let inner = begin_transaction(Some(Rc::new(2_i32)));
    end_transaction(inner);
    let restored = begin_transaction(None);
    assert_eq!(
        restored.and_then(|t| t.downcast_ref::<i32>().copied()),
        Some(1)
    );
    end_transaction(outer);
}

#[test]
fn computed_values_are_lazy_and_memoized() {
    let (state, runs) = (State::new(2), Rc::new(RefCell::new(0)));
    let (s, r) = (state, runs.clone());
    let double = Computed::new(move || {
        *r.borrow_mut() += 1;
        s.get() * 2
    });
    assert_eq!(*runs.borrow(), 0);
    assert_eq!((double.get(), double.get()), (4, 4));
    assert_eq!(*runs.borrow(), 1);
    state.set(5);
    assert_eq!(*runs.borrow(), 1);
    assert_eq!(double.get(), 10);
    assert_eq!(*runs.borrow(), 2);
}

#[test]
fn updates_are_glitch_free_across_a_diamond() {
    let _owner = owner();
    let (source, seen) = (State::new(1), log());
    let s = source;
    let doubled = Computed::new(move || s.get() * 2);
    let s = source;
    let tripled = Computed::new(move || s.get() * 3);
    let (d, t, r) = (doubled, tripled, seen.clone());
    effect(move || push(&r, format!("{} {}", d.get(), t.get())));
    source.set(2);
    flush_effects();
    assert_eq!(*seen.borrow(), ["2 3", "4 6"]);
}

#[test]
fn a_computed_that_does_not_change_stops_propagation() {
    let _owner = owner();
    let (source, runs) = (State::new(1), log());
    let s = source;
    let parity = Computed::new(move || s.get() % 2);
    let (p, r) = (parity, runs.clone());
    effect(move || push(&r, format!("parity {}", p.get())));
    source.set(3);
    flush_effects();
    assert_eq!(runs.borrow().len(), 1);
    source.set(4);
    flush_effects();
    assert_eq!(*runs.borrow(), ["parity 1", "parity 0"]);
}

#[test]
fn bindings_read_and_write_their_state_and_constants_ignore_writes() {
    let state = State::new(1);
    let binding = state.binding();
    binding.set(4);
    binding.update(|v| *v += 1);
    assert_eq!((state.get(), binding.get()), (5, 5));
    let constant = Binding::constant(9);
    constant.set(1);
    assert_eq!(constant.get(), 9);
}

#[test]
fn a_signal_reads_a_state_a_binding_a_computed_or_a_closure() {
    let state = State::new(3);
    let from_state: Signal<i32> = state.into();
    let from_binding: Signal<i32> = state.binding().into();
    let s = state;
    let from_computed: Signal<i32> = Computed::new(move || s.get() + 1).into();
    let from_closure = Signal::new(|| 100);
    state.set(7);
    let values = [
        &from_state,
        &from_binding,
        &from_computed,
        &from_closure,
        &Signal::constant(0),
    ]
    .map(Signal::get);
    assert_eq!(values, [7, 7, 8, 100, 0]);
}

#[test]
fn a_computed_that_throws_rethrows_until_what_it_read_changes() {
    let (state, runs) = (State::new(0), Rc::new(RefCell::new(0)));
    let (s, r) = (state, runs.clone());
    let fragile = Computed::new(move || {
        *r.borrow_mut() += 1;
        match s.get() {
            0 => panic!("zero"),
            v => v,
        }
    });
    let message = |result: Result<i32, Box<dyn std::any::Any + Send>>| match result {
        Ok(v) => v.to_string(),
        Err(p) => p
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .unwrap_or_default(),
    };
    assert_eq!(
        message(catch_unwind(AssertUnwindSafe(|| fragile.get()))),
        "zero"
    );
    assert_eq!(
        message(catch_unwind(AssertUnwindSafe(|| fragile.get()))),
        "zero"
    );
    assert_eq!(*runs.borrow(), 1, "the failure is kept, not recomputed");
    state.set(4);
    assert_eq!(
        message(catch_unwind(AssertUnwindSafe(|| fragile.get()))),
        "4"
    );
}

#[test]
fn reading_a_computed_that_throws_still_depends_on_it() {
    let _owner = owner();
    let input = State::new(-1);
    let i = input;
    let doubled = Computed::new(move || {
        assert!(i.get() >= 0, "negative");
        i.get() * 2
    });
    let seen = Rc::new(RefCell::new(Vec::<i32>::new()));
    let (d, r) = (doubled, seen.clone());
    effect(move || match catch_unwind(AssertUnwindSafe(|| d.get())) {
        Ok(value) => r.borrow_mut().push(value),
        Err(_) => r.borrow_mut().push(-1),
    });
    input.set(3);
    flush_effects();
    assert_eq!(*seen.borrow(), [-1, 6]);
}

#[test]
fn an_effect_whose_computed_value_throws_when_checked_runs_again_once_it_recovers() {
    let _owner = owner();
    let input = State::new(1);
    let i = input;
    let doubled = Computed::new(move || {
        assert!(i.get() >= 0, "negative");
        i.get() * 2
    });
    let seen = Rc::new(RefCell::new(Vec::<i32>::new()));
    let (d, r) = (doubled, seen.clone());
    effect(move || r.borrow_mut().push(d.get()));
    input.set(-1);
    assert!(catch_unwind(AssertUnwindSafe(flush_effects)).is_err());
    input.set(4);
    flush_effects();
    assert_eq!(*seen.borrow(), [2, 8]);
}

#[test]
fn a_computed_that_starts_throwing_marks_what_depends_on_it() {
    let source = State::new(0);
    let s = source;
    let fragile = Computed::new(move || {
        assert!(s.get() != 1, "one");
        s.get()
    });
    let f = fragile;
    let times_ten = Computed::new(move || f.get() * 10);
    assert_eq!(times_ten.get(), 0);
    source.set(1);
    // Refreshing the throwing computed by itself must not leave the dependent stale.
    assert!(catch_unwind(AssertUnwindSafe(|| fragile.peek())).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| times_ten.get())).is_err());
}

#[test]
fn effects_dropped_by_the_run_limit_can_be_scheduled_again() {
    let _owner = owner();
    let (a, b, runs) = (State::new(0), State::new(0), Rc::new(RefCell::new(0)));
    let (a1, b1, r) = (a, b, runs.clone());
    effect(move || {
        *r.borrow_mut() += 1;
        b1.set(a1.get() + 1);
    });
    let (a2, b2) = (a, b);
    effect(move || a2.set(b2.get() + 1));
    assert!(catch_unwind(flush_effects).is_err());
    let before = *runs.borrow();
    // Stop the loop by cutting what feeds it, then write again: the effects still react.
    a.set_unconditional(0);
    assert!(has_scheduled_effects());
    let _ = catch_unwind(flush_effects);
    assert!(*runs.borrow() > before);
}

#[test]
fn a_computed_can_be_read_again_from_inside_its_own_with() {
    let source = State::new(1);
    let s = source;
    let double = Computed::new(move || s.get() * 2);
    let seen = double.with(|first| {
        source.set(5);
        (*first, double.get())
    });
    assert_eq!(seen, (2, 10));
}

#[test]
fn a_tracker_tells_once_that_what_it_read_changed_and_reads_again_when_asked() {
    let _owner = owner();
    let (a, b) = (State::new(1), State::new(10));
    let told = log();
    let sink = told.clone();
    let tracker = tracker(move || push(&sink, "changed"));

    // Creating it is not a change, and reading outside it is not tracked.
    flush_effects();
    assert!(told.borrow().is_empty());

    let read = tracker.track(|| a.get() + 1);

    assert_eq!(read, 2);

    b.set(11);
    flush_effects();
    assert!(told.borrow().is_empty(), "b was not read");

    a.set(2);
    flush_effects();
    assert_eq!(*told.borrow(), ["changed"]);

    // It depends on nothing until it tracks again.
    a.set(3);
    flush_effects();
    assert_eq!(told.borrow().len(), 1);

    // What it tracks now is what it depends on, not what it read before.
    tracker.track(|| b.get());
    a.set(4);
    flush_effects();
    assert_eq!(told.borrow().len(), 1);
    b.set(12);
    flush_effects();
    assert_eq!(told.borrow().len(), 2);
}

#[test]
fn a_tracker_that_tracks_more_goes_by_all_that_it_read_until_any_of_it_changes() {
    let _owner = owner();
    let (a, b) = (State::new(1), State::new(10));
    let told = Rc::new(std::cell::Cell::new(0));
    let sink = told.clone();
    let tracker = tracker(move || sink.set(sink.get() + 1));

    assert_eq!(tracker.track_also(|| a.get()), 1);
    assert_eq!(tracker.track_also(|| b.get()), 10);

    a.set(2);
    flush_effects();
    assert_eq!(told.get(), 1);

    // It depends on nothing now, also not on the other.
    b.set(11);
    flush_effects();
    assert_eq!(told.get(), 1);

    // A change that it has not told yet is told, whatever it reads until then.
    tracker.track_also(|| a.get());
    batch(|| {
        a.set(3);
        tracker.track_also(|| b.get());
    });
    assert_eq!(told.get(), 2);
}

#[test]
fn a_panic_in_what_a_tracker_tracks_goes_on_and_the_tracker_works_after() {
    let _owner = owner();
    let state = State::new(0);
    let told = Rc::new(std::cell::Cell::new(0));
    let sink = told.clone();
    let tracker = tracker(move || sink.set(sink.get() + 1));
    let read = state;
    let caught = catch_unwind(AssertUnwindSafe(|| {
        tracker.track(|| {
            read.get();
            panic!("drawing");
        })
    }));

    assert!(caught.is_err());

    // What was read before the panic still counts.
    state.set(1);
    flush_effects();
    assert_eq!(told.get(), 1);
    assert_eq!(tracker.track(|| state.get()), 1);
}

#[test]
fn a_tracker_is_alive_until_its_scope_ends() {
    let scope = Scope::new();
    let tracker = scope.run(|| tracker(|| {}));

    assert!(tracker.is_alive());

    drop(scope);
    assert!(!tracker.is_alive());
}

#[test]
fn a_state_is_copy_so_closures_can_each_take_it() {
    let count = State::new(0);
    let add = move |by: i32| count.update(|value| *value += by);
    let read = move || count.get();

    add(2);
    add(3);

    assert_eq!(read(), 5);
    assert_eq!(count.peek(), 5);
}

#[test]
fn a_state_ends_with_the_scope_that_made_it_and_reading_it_then_is_a_usage_error() {
    let scope = Scope::new();
    let made = scope.run(|| State::new(7));

    assert_eq!(made.peek(), 7);

    drop(scope);

    let error = catch_unwind(AssertUnwindSafe(|| made.peek())).unwrap_err();

    assert!(error.downcast_ref::<Error>().is_some());
}

#[test]
fn writing_to_a_state_that_has_ended_does_nothing() {
    let scope = Scope::new();
    let made = scope.run(|| State::new(7));
    let binding = scope.run(|| made.binding());

    drop(scope);

    made.set(8);
    made.update(|value| *value += 1);
    made.set_unconditional(9);
    binding.set(10);
}

#[test]
fn a_handle_that_was_reused_for_another_state_is_still_stale_for_the_old_one() {
    let scope = Scope::new();
    let old = scope.run(|| State::new(1));

    drop(scope);

    let new = State::new(2);

    assert_eq!(new.peek(), 2);
    assert!(catch_unwind(AssertUnwindSafe(|| old.peek())).is_err());
}

#[test]
fn a_computed_value_ends_with_its_scope_and_so_do_the_bindings_that_read_it() {
    let source = State::new(2);
    let scope = Scope::new();
    let (double, binding) = scope.run(|| {
        let double = Computed::new(move || source.get() * 2);

        (double, Binding::new(move || double.get(), |_| {}))
    });

    assert_eq!(binding.get(), 4);

    drop(scope);

    assert!(catch_unwind(AssertUnwindSafe(|| double.get())).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| binding.get())).is_err());
    assert_eq!(source.get(), 2, "what it read is not its to end");
}

#[test]
fn a_cleanup_of_a_scope_can_still_read_what_the_scope_made() {
    let scope = Scope::new();
    let seen = Rc::new(RefCell::new(0));
    let sink = seen.clone();

    scope.run(|| {
        let made = State::new(41);

        on_scope_end(move || *sink.borrow_mut() = made.peek() + 1);
    });
    drop(scope);

    assert_eq!(*seen.borrow(), 42);
}

#[test]
fn a_state_made_without_a_scope_outlives_the_one_around_it_until_it_is_disposed_of() {
    let scope = Scope::new();
    let (shared, owned) = scope.run(|| (without_scope(|| State::new(1)), State::new(2)));

    drop(scope);

    assert_eq!(shared.peek(), 1);
    assert!(catch_unwind(AssertUnwindSafe(|| owned.peek())).is_err());

    shared.dispose();

    assert!(catch_unwind(AssertUnwindSafe(|| shared.peek())).is_err());
}

#[test]
fn making_and_ending_scopes_over_and_over_keeps_nothing() {
    let before = live_handles();

    for round in 0..100 {
        let scope = Scope::new();

        scope.run(|| {
            let state = State::new(round);
            let double = Computed::new(move || state.get() * 2);
            let _binding = state.binding();
            let _signal = Signal::from(double);
        });
    }

    assert_eq!(live_handles(), before);
}

#[test]
fn a_read_guard_depends_on_the_state_and_a_write_guard_tells_what_read_it_when_it_is_dropped() {
    let _owner = owner();
    let (todos, runs) = (State::new(vec![1]), log());
    let (t, r) = (todos, runs.clone());

    effect(move || push(&r, format!("{:?}", *t.read())));

    assert_eq!(*runs.borrow(), ["[1]"]);

    // Told once the guard is dropped, and not before.
    {
        let mut guard = todos.write();

        guard.push(2);
        guard.push(3);
        flush_effects();

        assert_eq!(
            runs.borrow().len(),
            1,
            "nothing runs while the guard is held"
        );
    }

    flush_effects();

    assert_eq!(*runs.borrow(), ["[1]", "[1, 2, 3]"]);

    // It counts as a change whether or not the value differs, as `update` does.
    let _ = todos.write();
    flush_effects();

    assert_eq!(runs.borrow().len(), 3);
}

#[test]
fn a_write_while_the_value_is_read_is_a_usage_error_and_the_guard_ends_the_borrow_when_dropped() {
    let state = State::new(1);
    let reading = state.read();
    let written = catch_unwind(AssertUnwindSafe(|| {
        let _ = state.write();
    }));

    let error = written
        .unwrap_err()
        .downcast::<elg_core::Error>()
        .expect("borrow conflict should throw elg_core::Error");

    assert_eq!(error.kind(), elg_core::ErrorKind::Usage);
    assert_eq!(*reading, 1);

    drop(reading);
    *state.write() += 1;

    assert_eq!(state.get(), 2);
}

#[test]
fn a_state_flips_maps_and_compares_by_handle() {
    let _owner = owner();
    let flag = State::new(false);
    let words = State::new(String::new());
    let empty = words.map(String::is_empty);

    assert!(empty.get());

    words.write().push('a');

    assert!(!empty.get());

    flag.toggle();

    assert!(flag.get());

    let same = flag;

    assert_eq!(flag, same);
    assert_ne!(flag, State::new(true));
    assert_eq!(format!("{flag:?}"), "true");

    flag.dispose();

    assert!(!same.is_alive());
    assert_eq!(format!("{same:?}"), "State(stale)");
}

#[test]
fn a_computed_value_is_held_by_reference_and_stays_valid_when_it_is_computed_again() {
    let _owner = owner();
    let source = State::new(2);
    let doubled = Computed::new(move || source.get() * 2);
    let held = doubled.read();

    source.set(5);

    assert_eq!(*held, 4, "what was held is what it was");
    assert_eq!(*doubled.read(), 10);
}

#[test]
fn a_binding_is_made_of_a_state_changes_in_place_and_adds_and_subtracts() {
    let state = State::new(vec![1]);
    let binding = Binding::from(state);

    binding.update(|list| list.push(2));

    assert_eq!(state.get(), [1, 2]);

    let count = State::new(10);
    let mut through = Binding::from(count);

    through += 5;
    through -= 3;

    assert_eq!(count.get(), 12);

    let fixed = Binding::read_only(|| 7);

    fixed.set(1);

    assert_eq!(fixed.get(), 7);
}

mod kept {
    use super::*;

    /// A body that makes a state for each flag, in order: `true` makes one at the first place, the next at the
    /// second.
    fn body(first: bool) -> (Option<State<i32>>, State<i32>) {
        let maybe = first.then(|| State::new(1));
        let always = State::new(2);

        (maybe, always)
    }

    #[test]
    fn a_body_run_again_gets_back_the_states_it_made_with_their_values() {
        let _owner = owner();
        let kept = KeptStates::new();
        let (_, count) = kept.run(|| body(false));

        count.set(7);

        let (_, again) = kept.run(|| body(false));

        assert_eq!(again, count);
        assert_eq!(again.get(), 7);
    }

    #[test]
    fn a_state_made_only_on_some_runs_does_not_take_the_place_of_another() {
        let _owner = owner();
        let kept = KeptStates::new();
        let (_, always) = kept.run(|| body(false));

        always.set(7);

        let (maybe, again) = kept.run(|| body(true));

        assert_eq!(again.get(), 7, "the state after the `if` is still its own");
        assert_eq!(maybe.map(|maybe| maybe.get()), Some(1));

        let (_, last) = kept.run(|| body(false));

        assert_eq!(last.get(), 7);
        assert!(
            !maybe.unwrap().is_alive(),
            "a state that a run did not make ends"
        );
    }

    #[test]
    fn states_made_at_one_place_come_back_in_the_order_they_are_made() {
        let _owner = owner();
        let kept = KeptStates::new();
        let make = |count: i32| (0..count).map(State::new).collect::<Vec<_>>();
        let first = kept.run(|| make(3));

        first[1].set(10);

        let again = kept.run(|| make(2));

        assert_eq!(again, first[..2]);
        assert_eq!(again[1].get(), 10);
        assert!(!first[2].is_alive());
    }

    #[test]
    fn states_of_another_type_at_the_same_place_are_others() {
        let _owner = owner();
        let kept = KeptStates::new();

        fn make<T: 'static>(value: T) -> State<T> {
            State::new(value)
        }

        let (number, text) = kept.run(|| (make(1), make("a")));

        number.set(5);

        let (again, other) = kept.run(|| (make(1), make("b")));

        assert_eq!(again.get(), 5);
        assert_eq!(other, text);
    }

    #[test]
    fn a_body_that_panics_forgets_none_of_its_states() {
        let _owner = owner();
        let kept = KeptStates::new();
        let (_, count) = kept.run(|| body(false));

        let failed = catch_unwind(AssertUnwindSafe(|| {
            kept.run(|| {
                State::new(0);
                panic!("the body failed");
            })
        }));

        assert!(failed.is_err());
        assert!(count.is_alive());
        assert_eq!(kept.run(|| body(false)).1, count);
    }

    #[test]
    fn states_end_with_the_store_and_not_with_the_scope_that_is_current() {
        let kept = KeptStates::new();
        let scope = Scope::new();
        let (_, count) = scope.run(|| kept.run(|| body(false)));

        drop(scope);

        assert!(count.is_alive());

        drop(kept);

        assert!(!count.is_alive());
    }

    #[test]
    fn a_state_made_outside_any_scope_is_new_on_each_run() {
        let _owner = owner();
        let kept = KeptStates::new();
        let make = || without_scope(|| State::new(0));
        let first = kept.run(make);
        let second = kept.run(make);

        assert_ne!(first, second);

        first.dispose();
        second.dispose();
    }
}

#[test]
fn effect_self_writes_and_computed_effect_writes_stay_live_and_retrigger() {
    let _owner = owner();
    let count = State::new(0);
    let runs = log();
    let r = runs.clone();

    effect(move || {
        let v = count.get();
        push(&r, v.to_string());
        if v < 3 {
            count.set(v + 1);
        }
    });
    flush_effects();

    assert_eq!(*runs.borrow(), ["0", "1", "2", "3"]);

    // State -> Computed -> Effect where the effect writes the state feeding the computed.
    let s2 = State::new(0);
    let c = Computed::new(move || s2.get() * 10);
    let seen = log();
    let s = seen.clone();

    effect(move || {
        let v = c.get();
        push(&s, v.to_string());
        if v == 10 {
            s2.set(2);
        }
    });
    s2.set(1);
    flush_effects();
    s2.set(3);
    flush_effects();

    assert_eq!(*seen.borrow(), ["0", "10", "20", "30"]);
}

#[test]
fn transaction_after_non_transactional_write_reaches_effect_even_through_computed() {
    let _owner = owner();
    let a = State::new(0);
    let b = State::new(0);
    let sum = Computed::new(move || a.get() + b.get());
    let seen_tx = Rc::new(RefCell::new(Vec::new()));
    let s = seen_tx.clone();

    effect(move || {
        let _ = sum.get();
        s.borrow_mut().push(current_transaction().is_some());
    });
    seen_tx.borrow_mut().clear();

    // Non-transactional write marks sum Dirty and effect Check, then a transactional write follows
    // before the flush.
    a.set(1);
    let prev = begin_transaction(Some(Rc::new(42u32)));
    b.set(1);
    end_transaction(prev);
    flush_effects();

    assert_eq!(*seen_tx.borrow(), [true]);
    assert!(take_flush_transaction().is_some());
}

#[test]
fn dropping_scope_while_entered_prevents_zombie_leaks_and_disposes_handles() {
    let before = live_handles();
    let scope = Some(Scope::new());
    let sref = scope.as_ref().unwrap().run(|| current_scope_ref().unwrap());
    let scope_cell = Rc::new(RefCell::new(scope));
    let sc = scope_cell.clone();

    let guard = scope_cell.borrow().as_ref().unwrap().enter();
    drop(sc.borrow_mut().take());
    // Scope is now ended even though `guard` still holds an Rc<ScopeInner>.
    assert!(!has_scope());
    assert!(sref.run(|| 1).is_none());
    drop(guard);

    let comp = without_scope(|| Computed::new(|| 1));
    let bind = without_scope(|| Binding::constant(2));
    let sig = without_scope(|| Signal::constant(3));
    assert!(comp.is_alive() && bind.is_alive() && sig.is_alive());
    comp.dispose();
    bind.dispose();
    sig.dispose();
    assert!(!comp.is_alive() && !bind.is_alive() && !sig.is_alive());

    assert_eq!(live_handles(), before);
}
