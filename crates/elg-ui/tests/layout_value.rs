//! Values that views say to the layout they are in, and how their keys are told apart.

use elg_geometry::{ProposedSize, Rect, Size};
use elg_ui::{
    ContainerLayout, EnvironmentValues, IntoView, Layout, LayoutChild, LayoutKey, LayoutValueExt,
    Mount, Rectangle, TreeRef, ViewExt, container,
};
use std::cell::RefCell;
use std::rc::Rc;

struct Rank;

impl LayoutKey for Rank {
    type Value = i32;

    const NAME: &'static str = "test.rank";

    fn default_value() -> i32 {
        0
    }
}

/// Rank as another crate would define it: another type, the same name.
struct RankElsewhere;

impl LayoutKey for RankElsewhere {
    type Value = i32;

    const NAME: &'static str = "test.rank";

    fn default_value() -> i32 {
        0
    }
}

struct Order;

impl LayoutKey for Order {
    type Value = i32;

    const NAME: &'static str = "test.order";

    fn default_value() -> i32 {
        -1
    }
}

/// A layout that notes what its children say each time it is asked its size.
struct Reading(Rc<RefCell<Vec<(i32, i32)>>>);

impl ContainerLayout for Reading {
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        _: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        let mut seen = self.0.borrow_mut();

        seen.clear();

        for child in children {
            seen.push((
                child.value::<RankElsewhere>(layout),
                child.value::<Order>(layout),
            ));
        }

        Size::default()
    }

    fn place_children(&self, _: &mut Layout<'_>, _: Rect, _: ProposedSize, _: &[LayoutChild]) {}
}

#[test]
fn values_are_told_apart_by_the_names_of_their_keys_and_a_child_that_said_nothing_has_the_default()
{
    let seen = Rc::new(RefCell::new(Vec::new()));
    let view = container(
        Reading(seen.clone()),
        vec![
            Rectangle.layout_value::<Rank>(3),
            Rectangle.layout_value::<Order>(7),
            Rectangle.into_view(),
        ],
    );
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());

    tree.size_that_fits(mount.root(), ProposedSize::default());

    assert_eq!(*seen.borrow(), [(3, -1), (0, 7), (0, -1)]);
}

#[test]
fn a_value_said_twice_for_one_key_is_the_last_and_a_view_around_it_hides_it() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let view = container(
        Reading(seen.clone()),
        vec![
            Rectangle.layout_value::<Rank>(1).layout_value::<Rank>(2),
            Rectangle.layout_value::<Rank>(5).frame(10.0, 10.0),
        ],
    );
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());

    tree.size_that_fits(mount.root(), ProposedSize::default());

    assert_eq!(*seen.borrow(), [(2, -1), (0, -1)]);
}
