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
    let b = a.clone();
    b.set(5);
    assert_eq!(a.get(), 5);
    a.update(|v| *v += 1);
    assert_eq!(b.peek(), 6);
}

#[test]
fn an_effect_runs_at_once_and_again_after_a_flush_when_its_state_changed() {
    let _owner = owner();
    let (count, runs) = (State::new(0), log());
    let (c, r) = (count.clone(), runs.clone());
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
    let (c, r) = (count.clone(), runs.clone());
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
    let (a2, b2, r) = (a.clone(), b.clone(), runs.clone());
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
    let (t, h, r) = (tracked.clone(), hidden.clone(), runs.clone());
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
    let (i, r) = (inner.clone(), inner_runs.clone());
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
        let (c, r) = (count.clone(), runs.clone());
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
    let (x1, y1) = (x.clone(), y.clone());
    effect(move || y1.set(x1.get() + 1));
    let (x2, y2) = (x.clone(), y.clone());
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
    let (trigger, other, seen) = (State::new(0), State::new(0), log());
    let (o, r) = (other.clone(), seen.clone());
    effect(move || push(&r, format!("other {}", o.get())));
    let (t, o, r) = (trigger.clone(), other.clone(), seen.clone());
    effect(move || {
        let value = t.get();
        batch(|| o.set(value));
        push(&r, "after batch");
    });
    trigger.set(7);
    flush_effects();
    assert_eq!(
        *seen.borrow(),
        ["other 0", "after batch", "after batch", "other 7"]
    );
}

#[test]
fn a_flush_asked_for_inside_a_flush_leaves_the_effects_to_the_one_running() {
    let _owner = owner();
    let (state, other, seen) = (State::new(0), State::new(0), log());
    let (o, r) = (other.clone(), seen.clone());
    effect(move || push(&r, format!("other {}", o.get())));
    let (s, o, r) = (state.clone(), other.clone(), seen.clone());
    effect(move || {
        let value = s.get();
        o.set(value);
        flush_effects();
        push(&r, "inner flush returned");
    });
    state.set(1);
    flush_effects();
    assert_eq!(seen.borrow().last().map(String::as_str), Some("other 1"));
    assert!(
        seen.borrow()
            .iter()
            .any(|line| line == "inner flush returned")
    );
}

#[test]
fn no_flush_runs_while_effects_are_deferred() {
    let _owner = owner();
    let (state, runs) = (State::new(0), log());
    let (s, r) = (state.clone(), runs.clone());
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
    let s = state.clone();
    effect(move || {
        if s.get() == 1 {
            panic!("effect failed");
        }
    });
    let (s, r) = (state.clone(), runs.clone());
    effect(move || push(&r, format!("{}", s.get())));
    state.set(1);
    assert!(catch_unwind(AssertUnwindSafe(flush_effects)).is_err());
    assert!(has_scheduled_effects());
    flush_effects();
    assert_eq!(*runs.borrow(), ["0", "1"]);
}

#[test]
fn an_effect_disposed_while_it_runs_does_not_subscribe_to_what_it_reads_afterwards() {
    let (state, runs) = (State::new(0), log());
    let scope = Rc::new(RefCell::new(Some(Scope::new())));
    let (s, r, sc) = (state.clone(), runs.clone(), scope.clone());
    let guard = scope.borrow().as_ref().unwrap().enter();
    effect(move || {
        push(&r, "run");
        if s.peek() == 1 {
            sc.borrow_mut().take();
            s.get();
        }
    });
    drop(guard);
    state.set(1);
    flush_effects();
    state.set(2);
    flush_effects();
    assert_eq!(
        runs.borrow().len(),
        1,
        "never subscribed, so only the first run happened"
    );
}

#[test]
fn an_effects_later_runs_create_effects_in_the_scope_that_owns_it() {
    let (state, inner_runs) = (State::new(0), log());
    let scope = Scope::new();
    {
        let (s, r) = (state.clone(), inner_runs.clone());
        let _guard = scope.enter();
        effect(move || {
            let value = s.get();
            let r = r.clone();
            effect(move || push(&r, format!("inner {value}")));
        });
    }
    state.set(1);
    flush_effects();
    assert_eq!(*inner_runs.borrow(), ["inner 0", "inner 1"]);
    drop(scope);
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
        let (s, r) = (state.clone(), seen.clone());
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
    let s = state.clone();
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
    let (s, r) = (state.clone(), seen.clone());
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
