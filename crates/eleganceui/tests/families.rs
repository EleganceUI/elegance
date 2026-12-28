//! The families of modifiers: a component has those it derives, wherever it is in a chain, and what it says to the
//! view around it it always has.

use eleganceui::prelude::*;
use elg_geometry::{Point, ProposedSize};
use elg_platform::{Modifiers, PointerButton};
use elg_ui::ext::{Modified, Placed};
use elg_ui::{
    EnvironmentValues, EventDispatcher, FocusKey, FocusManager, Mount, PointerKind, TreeRef,
};
use std::cell::Cell;
use std::rc::Rc;

fn size_of(view: impl IntoView) -> (f32, f32) {
    let view = view.into_view();
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(400.0),
        height: Some(400.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let frame = tree.frame(mount.root()).expect("it is placed");

    (frame.width, frame.height)
}

/// Clicks at `at` in `view`, in a tree of its own.
fn click(view: impl IntoView, at: Point) {
    let tree = TreeRef::new();
    let focus = FocusManager::new(&tree);
    let mut environment = EnvironmentValues::new();

    environment.set::<FocusKey>(Some(focus.clone()));

    let mount = Mount::new(&tree, &view.into_view(), environment);

    tree.place_settled(mount.root(), Point::default(), ProposedSize::default());

    let mut events = EventDispatcher::new(&tree, mount.root(), focus);

    for kind in [PointerKind::Down, PointerKind::Up] {
        events.pointer_button(kind, at, PointerButton::Left, 1, Modifiers::default());
    }
}

#[component]
#[derive(LayoutExt)]
fn Avatar(size: f32) -> impl IntoView {
    elg! { Circle().frame(size, size) }
}

#[component]
#[derive(ViewExt)]
fn Badge(text: String) -> impl IntoView {
    elg! { Text(text) }
}

/// Nothing is derived: it is only where it is put.
#[component]
fn Bare() -> impl IntoView {
    elg! { Rectangle().frame(20, 20) }
}

#[derive(StyleExt, EventExt)]
struct Pair<T: Clone + 'static> {
    values: (T, T),
}

impl<T: Clone + Into<f32> + 'static> Component for Pair<T> {
    fn body(&self) -> impl IntoView {
        let (width, height) = self.values.clone();

        elg! { Rectangle().frame(width.into(), height.into()) }
    }
}

/// Written by hand: one method, and all of the family is there.
#[derive(Default)]
struct Field {
    clicks: ViewModifiers,
}

impl EventExt for Field {
    fn add_event(mut self, modifier: impl ModifierFn) -> Self {
        self.clicks.push(modifier);

        self
    }
}

#[test]
fn a_component_has_the_family_it_derives_and_stays_of_its_type() {
    let avatar: Modified<_> = elg! { Avatar(size: 30.0).padding(5).frame(60, 50) };

    assert_eq!(size_of(avatar.padding(1.0)), (62.0, 52.0));
}

#[test]
fn a_component_with_every_family_has_what_a_view_of_the_framework_has() {
    let clicked = Rc::new(Cell::new(0));
    let counted = clicked.clone();
    let badge = elg! {
        Badge(text: "New")
            .padding(8)
            .background(.accent)
            .font(.headline)
            .tooltip("It is new")
            .on_click(move |_| counted.set(counted.get() + 1))
            .accessibility_label("New")
            .on_appear(|| {})
            .animation(Animation::linear(0.2), State::new(0))
            .tint(.accent)
            .apply(|view| view.opacity(0.9))
    };
    click(badge, Point::new(5.0, 5.0));

    assert_eq!(clicked.get(), 1);
}

#[test]
fn a_struct_with_type_parameters_derives_its_families() {
    let pair = Pair {
        values: (30.0_f32, 20.0_f32),
    };

    assert_eq!(size_of(pair.opacity(0.5).on_click(|_| {})), (30.0, 20.0));
}

#[test]
fn a_family_by_hand_is_one_method() {
    let field: Field = Field::default().on_click(|_| {}).disabled(true);

    assert!(!field.clicks.is_empty());
}

#[test]
fn a_component_that_derives_nothing_can_be_placed() {
    let grid = elg! {
        Grid(horizontal_spacing: 0, vertical_spacing: 0) {
            GridRow {
                Rectangle().frame(50, 10)
                Rectangle().frame(50, 10)
            }
            GridRow {
                Bare().grid_cell_columns(2)
            }
        }
    };

    assert_eq!(size_of(grid), (100.0, 30.0));
}

struct Weight;

impl LayoutKey for Weight {
    type Value = i32;

    const NAME: &'static str = "weight";

    fn default_value() -> i32 {
        0
    }
}

/// As tall as the weights of its children.
struct Weighed;

impl ContainerLayout for Weighed {
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        _: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        let weights: i32 = children
            .iter()
            .map(|child| child.value::<Weight>(layout))
            .sum();

        Size::new(1.0, weights as f32)
    }

    fn place_children(&self, _: &mut Layout<'_>, _: Rect, _: ProposedSize, _: &[LayoutChild]) {}
}

#[test]
fn what_a_component_says_to_its_layout_stays_around_its_modifiers() {
    let before: Placed<_> = elg! { Avatar(size: 10.0).layout_value::<Weight>(7).padding(2) };
    let after = elg! { Avatar(size: 10.0).padding(2).layout_value::<Weight>(5) };
    let weighed = elg! {
        (Weighed) {
            { before }
            { after }
        }
    };

    assert_eq!(size_of(weighed).1, 12.0);
}

#[test]
fn modifiers_as_a_value_are_put_on_views_in_the_order_they_were_given() {
    let look = ViewModifiers::new().padding(5).frame(50, 50).padding(1);
    let view = elg! { Rectangle().frame(10, 10).modifiers(look.clone()) };

    assert_eq!(size_of(view), (52.0, 52.0));
    assert_eq!(
        size_of(elg! { Badge(text: "").modifiers(look) }),
        (52.0, 52.0)
    );
}

#[test]
fn modifiers_are_equal_where_they_make_the_same_view() {
    let padded = |by: f32| ViewModifiers::new().padding(by);

    assert!(padded(4.0) == padded(4.0));
    assert!(padded(4.0) != padded(5.0));
    assert!(padded(4.0) != ViewModifiers::new());
}

/// A view that is not a component, which has what the views of the framework have.
struct Dot;

impl IntoView for Dot {
    fn into_view(self) -> View {
        elg_ui::Circle.frame(4.0, 4.0)
    }
}

impl BasicView for Dot {}

#[test]
fn a_view_that_is_no_component_can_have_every_modifier() {
    let dot: View = elg! { { Dot }.padding(3).id(1) };

    assert_eq!(size_of(dot), (10.0, 10.0));
}
