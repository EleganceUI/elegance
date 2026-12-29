//! Props that are closures: a component asks for `impl Fn(..)`, and is given any closure.

mod common;

use common::{click, size_of};
use eleganceui::prelude::*;
use elg_geometry::Point;
use std::cell::RefCell;
use std::rc::Rc;

/// A button of 20 by 20 points.
fn square(action: impl FnMut() + 'static) -> View {
    Button::new(Rectangle().frame(20, 20), action)
        .style(PlainButtonStyle)
        .into_view()
}

#[component]
fn Member(
    name: String,
    on_remove: impl Fn(),
    on_rename: impl Fn(String, usize),
    #[prop(default)] on_open: impl Fn(),
    #[prop(default = |name: &str| name.len() > 2)] opens: impl Fn(&str) -> bool,
    on_star: Option<impl Fn(u32)>,
) -> impl IntoView {
    let opens = opens(&name);
    let again = on_rename.clone();
    let stars = on_star.map_or_else(View::empty, |star| square(move || star(5)));

    elg! {
        HStack(spacing: 0) {
            {square(on_remove)}
            {square(move || {
                on_rename(name.to_uppercase(), 1);
                again(name.to_lowercase(), 2);
            })}
            if opens {
                {square(on_open.clone())}
            }
            {stars}
        }
    }
}

/// A component that hands on what it is given.
#[component]
fn Wrapped(on_remove: impl Fn() + Clone, on_rename: impl Fn(String, usize)) -> impl IntoView {
    elg! { Member(name: "Ada", on_remove: on_remove, on_rename: on_rename) }
}

/// What the closures of a view were called with.
type Calls = Rc<RefCell<Vec<String>>>;

fn calls() -> (Calls, impl Fn(String) + Clone) {
    let calls = Calls::default();
    let own = calls.clone();

    (calls, move |call| own.borrow_mut().push(call))
}

#[test]
fn a_component_calls_the_closures_that_it_is_given() {
    let (calls, call) = calls();
    let (removed, renamed, opened, starred) = (call.clone(), call.clone(), call.clone(), call);
    let member = || {
        let (removed, renamed) = (removed.clone(), renamed.clone());
        let (opened, starred) = (opened.clone(), starred.clone());

        elg! {
            Member(
                name: "Ada",
                on_remove: move || removed("removed".to_owned()),
                on_rename: move |name, times| renamed(format!("{name} {times}")),
                on_open: move || opened("opened".to_owned()),
                on_star: move |stars| starred(format!("{} stars", stars.pow(2))),
            )
        }
    };

    for x in [10.0, 30.0, 50.0, 70.0] {
        click(member(), Point::new(x, 10.0));
    }

    assert_eq!(
        *calls.borrow(),
        ["removed", "ADA 1", "ada 2", "opened", "25 stars"]
    );
}

#[test]
fn a_closure_that_is_not_given_is_none_or_does_what_the_default_says() {
    let member = |name: &str| elg! { Member(name: name, on_remove: || {}, on_rename: |_, _| {}) };

    // Its default opens names of more than two letters, and there is nothing for the stars.
    assert_eq!(size_of(member("Ada")).0, 60.0);
    assert_eq!(size_of(member("Al")).0, 40.0);
    assert_eq!(size_of(member("Al").opens(|_| true)).0, 60.0);

    // What does nothing by default can be pressed all the same.
    click(member("Ada"), Point::new(50.0, 10.0));
}

#[test]
fn a_component_hands_the_closures_that_it_is_given_to_another() {
    let (calls, call) = calls();
    let (removed, renamed) = (call.clone(), call);
    let view = move || {
        let (removed, renamed) = (removed.clone(), renamed.clone());

        elg! {
            Wrapped(
                on_remove: move || removed("removed".to_owned()),
                on_rename: move |name, times| renamed(format!("{name} {times}")),
            )
        }
    };

    click(view(), Point::new(10.0, 10.0));
    click(view(), Point::new(30.0, 10.0));

    assert_eq!(*calls.borrow(), ["removed", "ADA 1", "ada 2"]);
}

/// Closures that say everything there is to say about what they are given and return.
#[component]
fn Search(
    #[prop(default)] on_pick: impl Fn(usize, &str),
    #[prop(default)] on_close: impl Fn() -> (),
    #[prop(default = |name| name.len() > 2)] shows: impl Fn(&str) -> bool,
    #[prop(default = |name| name.trim())] short: impl for<'a> Fn(&'a str) -> &'a str,
    #[prop(default = |name| name.len())] rank: Option<impl for<'a> Fn(&'a str) -> usize>,
) -> impl IntoView {
    let name = " Ada ";
    let picked = short(name).to_owned();
    let rank = rank.map_or(0, |rank| rank(&picked));

    elg! {
        HStack(spacing: 0) {
            {square(move || on_pick(rank, &picked))}
            {square(on_close)}
            if shows(name) {
                {square(|| {})}
            }
        }
    }
}

#[test]
fn a_default_closure_and_one_with_lifetimes_need_no_types() {
    let (calls, call) = calls();

    // All that it does by default can be done.
    for x in [10.0, 30.0] {
        click(elg! { Search() }, Point::new(x, 10.0));
    }

    assert_eq!(size_of(elg! { Search() }).0, 60.0);
    assert_eq!(size_of(elg! { Search(shows: |_| false) }).0, 40.0);

    let picked = call.clone();
    let search = elg! {
        Search(
            on_pick: move |rank, name| picked(format!("{rank} {name}")),
            short: |name| name.trim_start(),
        )
    };

    click(search, Point::new(10.0, 10.0));
    click(
        elg! { Search(on_close: move || call("closed".to_owned())) },
        Point::new(30.0, 10.0),
    );

    assert_eq!(*calls.borrow(), ["4 Ada ", "closed"]);
}
