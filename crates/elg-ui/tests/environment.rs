//! Values of the environment, ported from the C++ tests of the same cases. The cases that need the
//! theme come with the theme.

use elg_core::{Error, ErrorKind};
use elg_reactive::{Scope, State, effect, flush_effects};
use elg_ui::{Environment, EnvironmentKey, EnvironmentScope, EnvironmentValues, Prop};
use std::cell::RefCell;
use std::panic::catch_unwind;
use std::rc::Rc;

struct CompactKey;

impl EnvironmentKey for CompactKey {
    type Value = bool;
    const NAME: &'static str = "test.compact";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}

/// `CompactKey` as another module would define it: another type with the same name.
struct CompactKeyElsewhere;

impl EnvironmentKey for CompactKeyElsewhere {
    type Value = bool;
    const NAME: &'static str = "test.compact";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}

struct WideKey;

impl EnvironmentKey for WideKey {
    type Value = bool;
    const NAME: &'static str = "test.wide";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}

/// A key of the name of `CompactKey` with a value of another type.
struct CompactCountKey;

impl EnvironmentKey for CompactCountKey {
    type Value = i32;
    const NAME: &'static str = "test.compact";

    fn default_value(_: &EnvironmentValues) -> i32 {
        -1
    }
}

/// A key whose default depends on another key.
struct SpacingKey;

impl EnvironmentKey for SpacingKey {
    type Value = f32;
    const NAME: &'static str = "test.spacing";

    fn default_value(environment: &EnvironmentValues) -> f32 {
        if environment.get::<CompactKey>() {
            4.0
        } else {
            12.0
        }
    }
}

#[test]
fn keys_fall_back_to_their_defaults_and_can_be_overridden() {
    let mut environment = EnvironmentValues::new();

    assert!(!environment.get::<CompactKey>());

    environment.set::<CompactKey>(true);

    assert!(environment.get::<CompactKey>());
}

#[test]
fn a_default_can_read_the_environment() {
    let mut environment = EnvironmentValues::new();

    assert_eq!(environment.get::<SpacingKey>(), 12.0);

    environment.set::<CompactKey>(true);

    assert_eq!(environment.get::<SpacingKey>(), 4.0);
}

#[test]
fn keys_are_told_apart_by_their_names_not_their_types() {
    let mut environment = EnvironmentValues::new();

    environment.set::<CompactKey>(true);

    assert!(environment.get::<CompactKeyElsewhere>());
    assert!(!environment.get::<WideKey>());

    environment.set::<CompactKeyElsewhere>(false);

    assert!(!environment.get::<CompactKey>());
}

#[test]
fn keys_of_one_name_with_values_of_different_types_do_not_see_each_other() {
    let mut environment = EnvironmentValues::new();

    environment.set::<CompactKey>(true);

    assert_eq!(environment.get::<CompactCountKey>(), -1);

    environment.set::<CompactCountKey>(7);

    assert_eq!(environment.get::<CompactCountKey>(), 7);
    assert!(environment.get::<CompactKey>());
}

#[test]
fn setting_a_key_does_not_affect_copies_made_earlier() {
    let mut outer = EnvironmentValues::new();
    let before = outer.clone();

    outer.set::<CompactKey>(true);

    assert!(!before.get::<CompactKey>());
    assert!(outer.get::<CompactKey>());
}

#[test]
fn a_prop_that_needs_the_environment_resolves_against_the_one_it_is_used_in() {
    let wide =
        Prop::from_environment(|environment: &EnvironmentValues| environment.get::<WideKey>());

    assert!(wide.needs_environment());
    assert!(wide.try_get().is_none());

    let mut environment = EnvironmentValues::new();

    assert!(!wide.get(&environment));

    environment.set::<WideKey>(true);

    assert!(wide.get(&environment));
}

#[test]
fn an_environment_value_set_from_state_is_reactive() {
    let scope = Scope::new();
    let enabled = State::new(false);
    let mut environment = EnvironmentValues::new();

    environment.set::<CompactKey>(enabled.clone());

    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();

    scope.run(|| {
        effect(move || log.borrow_mut().push(environment.get::<CompactKey>()));
    });

    enabled.set(true);
    flush_effects();

    assert_eq!(*seen.borrow(), vec![false, true]);
}

#[test]
fn a_value_set_as_a_prop_of_the_environment_resolves_where_it_was_set() {
    let mut environment = EnvironmentValues::new();

    environment.set::<WideKey>(true);
    environment.set::<CompactKey>(Prop::from_environment(|environment: &EnvironmentValues| {
        environment.get::<WideKey>()
    }));

    // An inner override of what it read does not change what it resolved to.
    environment.set::<WideKey>(false);

    assert!(environment.get::<CompactKey>());
}

#[test]
fn an_environment_reader_is_only_available_while_views_are_built() {
    let outside = catch_unwind(Environment::<CompactKey>::new);
    let Err(error) = outside else {
        panic!("a reader was made outside views being built");
    };

    assert_eq!(
        error.downcast_ref::<Error>().map(Error::kind),
        Some(ErrorKind::Usage)
    );

    let mut environment = EnvironmentValues::new();

    environment.set::<CompactKey>(true);

    let reader = {
        let _scope = EnvironmentScope::enter(&environment);

        Environment::<CompactKey>::new()
    };

    // The reader keeps the environment it captured.
    assert!(reader.get());

    // And the scope's end puts back what was there.
    assert!(catch_unwind(Environment::<CompactKey>::new).is_err());
}
