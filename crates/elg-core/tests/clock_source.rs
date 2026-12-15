//! A host that says where the seconds come from is believed, once. This is a program of its own: the
//! source is for the whole process.

use elg_core::{seconds_now, set_clock_source, set_time_override};

fn forty_two() -> f64 {
    42.0
}

fn seven() -> f64 {
    7.0
}

#[test]
fn the_source_of_the_host_is_the_clock_until_a_test_overrides_it() {
    assert!(set_clock_source(forty_two));
    assert_eq!(seconds_now(), 42.0);

    // Once for the process: a second source is refused and the first one stays.
    assert!(!set_clock_source(seven));
    assert_eq!(seconds_now(), 42.0);

    set_time_override(Some(3.0));

    assert_eq!(seconds_now(), 3.0);

    set_time_override(None);

    assert_eq!(seconds_now(), 42.0);
}
