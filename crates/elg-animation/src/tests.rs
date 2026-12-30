use crate::*;
use elg_geometry::Rect;
use elg_reactive::{Scope, State, current_update, effect, end_update, flush_effects};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn effects_scheduled_inside_with_animation_run_with_it() {
    let scope = Scope::new();
    let _guard = scope.enter();
    let (state, seen) = (State::new(0), Rc::new(RefCell::new(Vec::new())));
    let (s, r) = (state, seen.clone());
    effect(move || {
        s.get();
        r.borrow_mut()
            .push(current_animation().map(|a| a.progress(1.0) > 0.0));
    });
    with_animation(Animation::linear(2.0), || state.set(1));
    state.set(2);
    flush_effects();
    assert_eq!(*seen.borrow(), [None, Some(true)]);
    assert!(take_flush_animation().is_some());
    assert!(take_flush_animation().is_none());
}

#[test]
fn after_a_nested_with_animation_returns_the_outer_animation_applies_again() {
    let scope = Scope::new();
    let _guard = scope.enter();
    let (a, b, c) = (State::new(0), State::new(0), State::new(0));
    let seen = Rc::new(RefCell::new(Vec::<(char, f64)>::new()));
    for (name, state) in [('a', &a), ('b', &b), ('c', &c)] {
        let (s, r) = (*state, seen.clone());
        effect(move || {
            s.get();
            if let Some(animation) = current_animation() {
                r.borrow_mut().push((name, animation.progress(1.0)));
            }
        });
    }
    let (outer, inner) = (Animation::linear(2.0), Animation::linear(4.0));
    with_animation(outer.clone(), || {
        a.set(1);
        with_animation(inner.clone(), || b.set(1));
        c.set(1);
    });
    flush_effects();
    let seen = seen.borrow();
    let progress = |name| {
        seen.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, p)| *p)
            .unwrap()
    };
    assert_eq!(
        (progress('a'), progress('b'), progress('c')),
        (0.5, 0.25, 0.5)
    );
}

#[test]
fn a_panic_in_with_animation_still_restores_the_outer_animation() {
    let animation = Animation::linear(1.0);
    assert!(
        catch_unwind(AssertUnwindSafe(|| with_animation(
            animation.clone(),
            || panic!("boom")
        )))
        .is_err()
    );
    let scope = Scope::new();
    let _guard = scope.enter();
    let (state, tagged) = (State::new(0), Rc::new(RefCell::new(false)));
    let (s, t) = (state, tagged.clone());
    effect(move || {
        s.get();
        *t.borrow_mut() = current_animation().is_some();
    });
    state.set(1);
    flush_effects();
    assert!(!*tagged.borrow());
}

#[test]
fn animated_values_move_over_the_frame_clock_and_snap_without_an_animation() {
    set_frame_time(10.0);
    let mut value = Animated::new(0.0_f32);
    value.set(10.0, Some(&Animation::linear(2.0)));
    assert!(value.animating() && near(value.current(), 0.0));
    set_frame_time(11.0);
    assert!(near(value.current(), 5.0));
    value.set(0.0, Some(&Animation::linear(1.0)));
    set_frame_time(11.5);
    assert!(
        near(value.current(), 2.5),
        "a new animation starts from where the value was"
    );
    set_frame_time(13.0);
    assert!(!value.animating() && value.current() == 0.0);
    value.set(7.0, None);
    assert_eq!(value.current(), 7.0);
    value.shift(1.0);
    assert_eq!(*value.target(), 8.0);
}

#[test]
fn rectangles_interpolate_field_by_field() {
    let mid = Rect::new(0.0, 0.0, 10.0, 10.0).interpolate(&Rect::new(10.0, 20.0, 30.0, 50.0), 0.5);
    assert_eq!(mid, Rect::new(5.0, 10.0, 20.0, 30.0));
}

#[test]
fn an_implicit_animation_stays_fired_until_the_update_ends() {
    let implicit = ImplicitAnimation::new(Animation::linear(1.0));
    assert!(!implicit.fired());
    implicit.fire();
    assert!(implicit.fired());
    let update = current_update();
    end_update();
    assert_eq!(current_update(), update + 1);
    assert!(!implicit.fired());
}

#[test]
fn the_layout_animation_is_scoped() {
    assert!(layout_animation().is_none());
    {
        let _outer = LayoutAnimationScope::new(Some(Rc::new(Animation::linear(1.0))));
        assert!(layout_animation().is_some());
        {
            let _inner = LayoutAnimationScope::new(None);
            assert!(layout_animation().is_none());
        }
        assert!(layout_animation().is_some());
    }
    assert!(layout_animation().is_none());
}

#[test]
fn a_value_goes_on_to_another_target_without_a_jump_and_arrives_when_it_would_have() {
    set_frame_time(0.0);

    let mut value = Animated::new(0.0_f32);

    value.set(100.0, Some(&Animation::linear(1.0)));
    set_frame_time(0.5);
    value.retarget(200.0);
    assert!(near(value.current(), 50.0));
    set_frame_time(0.75);
    assert!(near(value.current(), 125.0));
    set_frame_time(1.0);
    assert!(near(value.current(), 200.0));
    assert!(!value.animating());

    // At rest it is there at once.
    value.retarget(10.0);
    assert!(near(value.current(), 10.0));
    set_frame_time(0.0);
}

#[test]
fn a_spring_that_is_as_good_as_there_goes_on_to_another_target_without_a_jump() {
    set_frame_time(0.0);

    let animation = Animation::spring(0.5, 0.5);
    let mut time = 0.0;

    // Where it passes the target for the first time.
    while animation.progress(time) < 1.0 {
        time += 0.001;
    }

    for at in [time - 0.002, time, time + 0.002, time + 0.05] {
        let mut value = Animated::new(0.0_f32);

        set_frame_time(0.0);
        value.set(100.0, Some(&animation));
        set_frame_time(at);

        let before = value.current();

        value.retarget(120.0);
        assert!((value.current() - before).abs() < 0.01, "at {at}");
        set_frame_time(at + 100.0);
        assert!(near(value.current(), 120.0));
    }

    set_frame_time(0.0);
}

#[test]
fn a_spring_that_goes_on_to_another_target_gets_no_farther_from_it_than_it_was() {
    for animation in [
        Animation::spring(0.5, 0.5),
        Animation::spring(0.5, 0.2),
        Animation::smooth(0.5),
        Animation::linear(0.5),
    ] {
        for (step, to) in (0..60).flat_map(|step| [(step, 120.0), (step, 90.0)]) {
            let at = f64::from(step) / 50.0;
            let mut value = Animated::new(0.0_f32);

            set_frame_time(0.0);
            value.set(100.0, Some(&animation));
            set_frame_time(at);

            let away = (value.current() - to).abs();
            let was_moving = value.animating();

            value.retarget(to);

            for frame in 1..240 {
                set_frame_time(at + f64::from(frame) / 120.0);

                let now = (value.current() - to).abs();

                // The peak of a spring can be between two of the places that are looked at.
                assert!(
                    !was_moving || now <= away * 1.1 + 0.05,
                    "{animation:?} to {to} at {at}: {now} away {frame} frames after it was {away}"
                );
            }
        }
    }

    set_frame_time(0.0);
}
