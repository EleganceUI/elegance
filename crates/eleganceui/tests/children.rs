//! The block of a component: what it takes, where the component puts it, and what a block of none is.

use eleganceui::prelude::*;
use elg_geometry::{Point, ProposedSize};
use elg_ui::{EnvironmentValues, Mount, TreeRef};

/// A row of a block: it is `height` tall, and as wide as its number of tens.
fn bar(tens: i32, height: i32) -> View {
    Rectangle().frame(tens * 10, height).into_view()
}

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

#[component]
fn Card(title: i32, children: Children) -> impl IntoView {
    elg! {
        VStack(spacing: 5) {
            { bar(title, 10) }
            { children }
        }
    }
}

#[derive(Default, ChildrenExt)]
struct Panel {
    children: Children,
}

#[elg_builder(constructor)]
impl Panel {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Component for Panel {
    fn body(&self) -> impl IntoView {
        elg! {
            HStack(spacing: 5) {
                { self.children.clone() }
            }
        }
    }
}

/// Gives back what is not itself: its block is all there is of it.
struct Shelf;

impl ChildrenExt<View> for Shelf {
    fn children(self, children: Children) -> View {
        HStack::new().spacing(0).children(children).into_view()
    }
}

#[test]
fn the_children_are_views_of_the_layout_they_are_put_in() {
    let card = elg! {
        Card(title: 3) {
            { bar(1, 20) }
            { bar(2, 30) }
        }
    };

    // Three rows and two gaps of the card's own stack: the children are not a stack inside it.
    assert_eq!(size_of(card), (30.0, 10.0 + 5.0 + 20.0 + 5.0 + 30.0));
}

#[test]
fn a_component_without_a_block_or_with_an_empty_one_has_no_children() {
    assert_eq!(size_of(elg! { Card(title: 3) }), (30.0, 10.0));
    assert_eq!(size_of(elg! { Card(title: 3) {} }), (30.0, 10.0));
}

#[test]
fn the_children_can_be_given_by_name() {
    let rows: Children = [bar(1, 20), bar(1, 20)].into_iter().collect();

    assert_eq!(
        size_of(elg! { Card(title: 1, children: rows) }),
        (10.0, 60.0)
    );
}

#[test]
fn a_struct_takes_a_block_by_its_derive() {
    let panel = elg! {
        Panel() {
            { bar(1, 20) }
            { bar(2, 30) }
        }
    };

    assert_eq!(size_of(panel), (35.0, 30.0));
}

#[test]
fn an_element_can_become_another_view_with_its_block() {
    let shelf: View = ChildrenExt::children(Shelf, vec![bar(1, 20), bar(2, 30)].into());

    assert_eq!(size_of(shelf), (30.0, 30.0));
}

#[test]
fn children_alone_are_one_view() {
    assert_eq!(size_of(Children::new()), (0.0, 0.0));
    assert_eq!(size_of(Children::from(vec![bar(2, 20)])), (20.0, 20.0));

    let column = VStack::new().children([bar(1, 20), bar(1, 20)]);
    let several = Children::from(vec![bar(1, 20), bar(1, 20)]);

    assert_eq!(size_of(several), size_of(column));
}

/// A container that reads what kind of view its children are is given them as they were written.
#[test]
fn a_component_hands_its_children_on_to_a_container_that_looks_at_them() {
    #[component]
    fn Lazy(children: Children) -> impl IntoView {
        elg! { LazyVStack { { children } } }
    }

    let items = State::new(vec![1, 2, 3]);
    let list = elg! {
        Lazy() {
            ForEach(items, id: |item| *item) { _ in { bar(1, 20) } }
        }
    };

    size_of(list);
}

#[test]
fn a_component_with_the_same_children_is_the_same() {
    let text = Text::new("one").into_view();
    let card = |children: Vec<View>| Card::new().title(1).children(children);

    assert!(card(vec![text.clone()]).same_as(&card(vec![text.clone()])));
    assert!(!card(vec![text.clone()]).same_as(&card(vec![])));
    assert!(!card(vec![text]).same_as(&card(vec![Text::new("two").into_view()])));
}

#[test]
fn the_children_of_a_component_that_runs_again_are_the_new_ones() {
    let wide = State::new(false);
    let view = View::component(move || {
        let tens = if wide.get() { 9 } else { 2 };

        elg! { Card(title: 1) { { bar(tens, 20) } } }.into_view()
    });
    let list = elg! {
        VStack {
            if wide.get() { { view.clone() } } else { { view.clone() } }
        }
    };
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &list.into_view(), EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(400.0),
        height: Some(400.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);
    assert_eq!(tree.frame(mount.root()).expect("placed").width, 20.0);

    wide.set(true);
    elg_reactive::flush_effects();
    tree.place_settled(mount.root(), Point::default(), proposal);
    assert_eq!(tree.frame(mount.root()).expect("placed").width, 90.0);
}
