//! A context made for a surface that is not there is a context like any other.

use elg_render::gpu::{GpuContext, GpuOptions};

#[test]
fn a_context_made_with_no_surface_is_made_and_hands_back_none() {
    let made = GpuContext::new_for_surface(GpuOptions::from_env(), |_instance| None);

    // A machine with no adapter has none to make a context on.
    let Ok((context, surface)) = made else { return };

    assert!(surface.is_none());
    assert_eq!(context.generation(), 0);
    assert_eq!(context.errors().count(), 0);
}

#[test]
fn recovering_a_device_that_was_not_lost_does_nothing() {
    let Ok(mut context) = GpuContext::new(GpuOptions::from_env()) else {
        return;
    };

    assert!(!context.recover_for(None).unwrap());
    assert_eq!(context.generation(), 0);
}
