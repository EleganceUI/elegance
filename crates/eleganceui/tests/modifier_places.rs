//! Where a component puts the modifiers it is given, and which it takes: `ViewModifiers` in it, `#[ext(except(..))]`
//! and `#[ext(only(..))]`.

mod common;

use common::{click, size_of};
use eleganceui::prelude::*;
use elg_geometry::Point;

/// A label over a box. Presses are for the box, and everything else is for the whole.
#[component]
#[derive(ViewExt)]
fn Field(
    height: f32,
    modifiers: ViewModifiers,
    #[ext(EventExt)] input: ViewModifiers,
) -> impl IntoView {
    elg! {
        VStack(spacing: 0) {
            Rectangle().frame(40, height)
            Rectangle().frame(40, 20).modifiers(input)
        }
        .modifiers(modifiers)
    }
}

/// The same as a struct.
#[derive(Default, ViewExt)]
struct FieldStruct {
    height: f32,
    modifiers: ViewModifiers,
    #[ext(EventExt, AccessibilityExt)]
    input: ViewModifiers,
}

#[elg_builder(constructor)]
impl FieldStruct {
    fn new() -> Self {
        Self::default()
    }

    fn height(mut self, height: f32) -> Self {
        self.height = height;

        self
    }
}

impl Component for FieldStruct {
    fn body(&self) -> impl IntoView {
        elg! {
            VStack(spacing: 0) {
                Rectangle().frame(40, self.height)
                Rectangle().frame(40, 20).modifiers(self.input.clone())
            }
            .modifiers(self.modifiers.clone())
        }
    }
}

#[test]
fn a_component_puts_each_family_where_it_says() {
    let count = State::new(0);
    let field = move || {
        elg! {
            Field(height: 30.0)
                .on_click(move |_| count.set(count.get() + 1))
                .padding(5)
        }
    };

    assert_eq!(size_of(field()), (50.0, 60.0));

    // The label, and then the box.
    click(field(), Point::new(10.0, 15.0));
    assert_eq!(count.get(), 0);

    click(field(), Point::new(10.0, 45.0));
    assert_eq!(count.get(), 1);
}

#[test]
fn a_struct_puts_each_family_where_it_says_and_keeps_its_own_methods() {
    let count = State::new(0);
    let field = move || {
        elg! {
            FieldStruct()
                .padding(5)
                .on_click(move |_| count.set(count.get() + 1))
                .height(30.0)
        }
    };

    assert_eq!(size_of(field()), (50.0, 60.0));

    click(field(), Point::new(10.0, 15.0));
    click(field(), Point::new(10.0, 45.0));
    assert_eq!(count.get(), 1);
}

#[test]
fn modifiers_can_be_given_before_a_prop() {
    let field = elg! { Field().padding(5).height(30.0) };

    assert_eq!(size_of(field), (50.0, 60.0));
}

#[test]
fn modifiers_as_a_value_are_added_to_those_there_are() {
    let look = ViewModifiers::new().padding(1);
    let field = elg! { Field(height: 30.0).padding(5).modifiers(look) };

    assert_eq!(size_of(field), (52.0, 62.0));
}

/// Derives its families one by one, each of which has a place.
#[component]
#[derive(LayoutExt, EventExt)]
fn Search(modifiers: ViewModifiers, #[ext(EventExt)] input: ViewModifiers) -> impl IntoView {
    elg! {
        VStack(spacing: 0) {
            Rectangle().frame(40, 30)
            Rectangle().frame(40, 20).modifiers(input)
        }
        .modifiers(modifiers)
    }
}

/// Takes events and nothing else, in the box alone.
#[component]
#[derive(ViewExt)]
#[ext(only(EventExt))]
fn Key(#[ext(EventExt)] input: ViewModifiers) -> impl IntoView {
    elg! {
        VStack(spacing: 0) {
            Rectangle().frame(40, 30)
            Rectangle().frame(40, 20).modifiers(input)
        }
    }
}

/// Writes one family by hand, and derives the others.
#[derive(Default, ViewExt)]
#[ext(except(EventExt))]
struct Dial {
    modifiers: ViewModifiers,
    #[ext(EventExt)]
    input: ViewModifiers,
}

impl EventExt for Dial {
    fn add_event(mut self, modifier: impl ModifierFn) -> Self {
        self.input.push(modifier);

        self
    }
}

impl Component for Dial {
    fn body(&self) -> impl IntoView {
        elg! {
            VStack(spacing: 0) {
                Rectangle().frame(40, 30)
                Rectangle().frame(40, 20).modifiers(self.input.clone())
            }
            .modifiers(self.modifiers.clone())
        }
    }
}

/// How many of two clicks a view of 40 by 50 points counts, one at its top and one in the box at its bottom.
fn clicks_in_the_box(view: impl Fn(State<i32>) -> View) -> i32 {
    let count = State::new(0);

    assert_eq!(size_of(view(count)), (40.0, 50.0));

    click(view(count), Point::new(10.0, 10.0));
    assert_eq!(count.get(), 0, "the click was above the box");

    click(view(count), Point::new(10.0, 40.0));

    count.get()
}

#[test]
fn families_that_are_derived_one_by_one_have_their_places() {
    let clicks = clicks_in_the_box(|count| {
        elg! { Search().on_click(move |_| count.set(count.get() + 1)).padding(0) }.into_view()
    });

    assert_eq!(clicks, 1);
}

#[test]
fn a_family_that_only_names_has_its_place() {
    let clicks = clicks_in_the_box(|count| {
        elg! { Key().on_click(move |_| count.set(count.get() + 1)) }.into_view()
    });

    assert_eq!(clicks, 1);
}

#[test]
fn a_family_written_by_hand_can_have_a_place_beside_those_derived() {
    let clicks = clicks_in_the_box(|count| {
        Dial::default()
            .on_click(move |_| count.set(count.get() + 1))
            .padding(0.0)
            .into_view()
    });

    assert_eq!(clicks, 1);
}

/// Where nothing is derived, a `ViewModifiers` is a prop as another.
#[component]
fn Rows(look: ViewModifiers) -> impl IntoView {
    elg! {
        VStack(spacing: 0) {
            Rectangle().frame(10, 10).modifiers(look.clone())
            Rectangle().frame(10, 10).modifiers(look)
        }
    }
}

#[test]
fn a_look_can_be_a_prop() {
    let rows = elg! { Rows(look: ViewModifiers::new().padding(1)) };

    assert_eq!(size_of(rows), (12.0, 24.0));
}

/// Has a method of its own where the framework has a modifier of the name, which it leaves out.
#[derive(Default, ViewExt)]
#[ext(except(EventExt, OverlayExt))]
struct Switch {
    pressed: bool,
}

impl Switch {
    fn on_click(mut self) -> Self {
        self.pressed = true;

        self
    }
}

impl Component for Switch {
    fn body(&self) -> impl IntoView {
        let width = if self.pressed { 20.0 } else { 10.0 };

        elg! { Rectangle().frame(width, 10) }
    }
}

/// `on_click` of every view, if `Switch` had it, would be called here.
trait Fallback: Sized {
    fn tooltip(self, _text: &str) -> &'static str {
        "not a modifier"
    }
}

impl Fallback for Switch {}

#[test]
fn a_component_leaves_out_the_families_it_says() {
    assert_eq!(
        size_of(Switch::default().on_click().padding(1.0)),
        (22.0, 12.0)
    );
    // It would be ambiguous if the family were there.
    assert_eq!(Switch::default().tooltip("on"), "not a modifier");
}

/// Four modifiers and no more, with nothing else to write.
#[component]
#[derive(ViewExt)]
#[ext(only(padding, border, shadow, on_click))]
fn Avatar(size: f32) -> impl IntoView {
    elg! { Circle().frame(size, size) }
}

/// A component that says where they go, and has a whole family beside them.
#[derive(Default, ViewExt)]
#[ext(only(frame, LifecycleExt))]
struct Tile {
    inside: ViewModifiers,
}

impl Component for Tile {
    fn body(&self) -> impl IntoView {
        elg! { Rectangle().modifiers(self.inside.clone()).padding(1) }
    }
}

#[test]
fn a_component_takes_only_the_modifiers_it_names() {
    let count = State::new(0);
    let avatar = move || {
        elg! {
            Avatar(size: 10.0)
                .padding(5)
                .on_click(move |_| count.set(count.get() + 1))
                .border(.accent, 2)
                .shadow(radius: 4, x: 1, y: 2)
                .padding(1)
        }
    };

    assert_eq!(size_of(avatar()), (22.0, 22.0));

    click(avatar(), Point::new(10.0, 10.0));
    assert_eq!(count.get(), 1);
}

#[test]
fn a_component_is_placed_after_its_single_modifiers() {
    let grid = elg! {
        Grid(horizontal_spacing: 0, vertical_spacing: 0) {
            GridRow {
                Avatar(size: 10.0).padding(5).grid_cell_columns(2)
            }
            GridRow {
                Rectangle().frame(30, 10)
                Rectangle().frame(30, 10)
            }
        }
    };

    assert_eq!(size_of(grid), (60.0, 30.0));
}

#[test]
fn single_modifiers_go_where_the_component_says_beside_a_family() {
    let tile = Tile::default().on_appear(|| {}).frame(10.0, 10.0);

    assert_eq!(size_of(tile), (12.0, 12.0));
}
