//! Props, ported from the C++ tests of the same cases. The cases that need views come with them.

use elg_reactive::{Scope, Signal, State, effect, flush_effects};
use elg_ui::{IntoProp, Prop};
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn a_prop_holds_a_static_value_or_a_reactive_one() {
    let fixed: Prop<f32> = 0.5_f32.into_prop();

    assert!(!fixed.is_reactive());
    assert_eq!(fixed.static_value(), Some(&0.5));

    let level = State::new(0.25_f32);
    let from_state: Prop<f32> = level.clone().into_prop();

    assert!(from_state.is_reactive());
    assert_eq!(from_state.try_get(), Some(0.25));

    let text: Prop<String> = {
        let level = level.clone();

        (move || ((level.get() * 100.0) as i32).to_string()).into_prop()
    };

    assert_eq!(text.try_get().as_deref(), Some("25"));

    level.set(0.5);

    assert_eq!(text.try_get().as_deref(), Some("50"));
}

#[test]
fn a_signal_works_as_a_prop_which_subscribes_through_it() {
    let scope = Scope::new();
    let hovered = State::new(false);
    let signal: Signal<bool> = hovered.clone().into();
    let prop: Prop<bool> = signal.into_prop();

    assert!(prop.is_reactive());

    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();

    // Reading through the signal subscribes.
    scope.run(|| {
        effect(move || {
            log.borrow_mut()
                .push(prop.try_get().expect("no environment needed"))
        });
    });

    hovered.set(true);
    flush_effects();

    assert_eq!(*seen.borrow(), vec![false, true]);
}

#[test]
fn text_and_numbers_convert_into_props() {
    let name: Prop<String> = "name".into_prop();
    let width: Prop<f32> = 3.0_f64.into_prop();

    assert_eq!(name.static_value().map(String::as_str), Some("name"));
    assert_eq!(width.static_value(), Some(&3.0));
}
