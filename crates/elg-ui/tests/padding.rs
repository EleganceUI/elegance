//! Padding, with the numbers the C++ tests of the same cases pin.

use elg_geometry::{EdgeInsets, Edges, Point, ProposedSize, Rect, Size};
use elg_reactive::{State, flush_effects};
use elg_ui::{EnvironmentValues, Mount, Rectangle, TreeRef, View, ViewExt};

const INFINITY: f32 = f32::INFINITY;

fn mount(tree: &TreeRef, view: &View) -> Mount {
    Mount::new(tree, view, EnvironmentValues::new())
}

fn proposal(width: f32, height: f32) -> ProposedSize {
    ProposedSize {
        width: Some(width),
        height: Some(height),
    }
}

fn size_of(view: &View, proposal: ProposedSize) -> Size {
    let tree = TreeRef::new();
    let mounted = mount(&tree, view);

    tree.size_that_fits(mounted.root(), proposal)
}

#[test]
fn padding_follows_the_state_it_is_bound_to() {
    let tree = TreeRef::new();
    let inset = State::new(10.0_f32);
    let view = Rectangle.frame(20.0, 20.0).padding(inset.clone());
    let mounted = mount(&tree, &view);
    let root = mounted.root();

    assert_eq!(
        tree.size_that_fits(root, ProposedSize::unspecified()),
        Size::new(40.0, 40.0)
    );

    inset.set(4.0);
    flush_effects();

    assert_eq!(
        tree.size_that_fits(root, ProposedSize::unspecified()),
        Size::new(28.0, 28.0)
    );

    let top = State::new(0.0_f32);
    let edges = Rectangle
        .frame(20.0, 20.0)
        .padding_edges(Edges::TOP, top.clone());
    let edges = mount(&tree, &edges);

    assert_eq!(
        tree.size_that_fits(edges.root(), ProposedSize::unspecified()),
        Size::new(20.0, 20.0)
    );

    top.set(6.0);
    flush_effects();

    // Only the named edge gets the space.
    assert_eq!(
        tree.size_that_fits(edges.root(), ProposedSize::unspecified()),
        Size::new(20.0, 26.0)
    );
}

#[test]
fn padding_by_edge_insets_adds_each_edge_and_a_closure_is_a_reactive_length() {
    let view = Rectangle.frame(20.0, 20.0).padding_insets(EdgeInsets {
        top: 1.0,
        leading: 2.0,
        bottom: 3.0,
        trailing: 4.0,
    });

    assert_eq!(
        size_of(&view, ProposedSize::unspecified()),
        Size::new(26.0, 24.0)
    );

    let on = State::new(true);
    let reactive = {
        let on = on.clone();

        Rectangle
            .frame(20.0, 20.0)
            .padding(move || if on.get() { 4.0_f32 } else { 8.0 })
    };
    let tree = TreeRef::new();
    let mounted = mount(&tree, &reactive);

    assert_eq!(
        tree.size_that_fits(mounted.root(), ProposedSize::unspecified()),
        Size::new(28.0, 28.0)
    );

    on.set(false);
    flush_effects();

    assert_eq!(
        tree.size_that_fits(mounted.root(), ProposedSize::unspecified()),
        Size::new(36.0, 36.0)
    );
}

#[test]
fn padding_takes_its_insets_off_the_offer_but_never_below_zero_or_off_nothing() {
    let tree = TreeRef::new();
    let view = Rectangle.padding(10);
    let mounted = mount(&tree, &view);
    let root = mounted.root();

    // Placed in 100 by 80, the rectangle has what is left.
    tree.place(root, Point::default(), proposal(100.0, 80.0));

    let inner = tree.children(root)[0];

    assert_eq!(tree.frame(root), Some(Rect::new(0.0, 0.0, 100.0, 80.0)));
    assert_eq!(tree.frame(inner), Some(Rect::new(10.0, 10.0, 80.0, 60.0)));

    // In less room than the insets take there is none left.
    tree.place(root, Point::default(), proposal(20.0, 20.0));

    assert_eq!(tree.frame(inner), Some(Rect::new(10.0, 10.0, 0.0, 0.0)));

    // A side that is not offered stays so, and infinity stays infinity.
    assert_eq!(
        size_of(&view, ProposedSize::unspecified()),
        Size::new(30.0, 30.0)
    );
    assert_eq!(
        size_of(&view, ProposedSize::infinite()),
        Size::new(INFINITY, INFINITY)
    );
}

#[test]
fn modifiers_apply_in_the_order_they_are_written() {
    // The frame holds the padded rectangle, and the last padding holds the frame.
    let view = Rectangle.padding(5).frame(40.0, 30.0).padding(10);

    assert_eq!(
        size_of(&view, proposal(200.0, 200.0)),
        Size::new(60.0, 50.0)
    );

    // The other way round, the padding holds the frame.
    let other = Rectangle.frame(40.0, 30.0).padding(5);

    assert_eq!(
        size_of(&other, proposal(200.0, 200.0)),
        Size::new(50.0, 40.0)
    );
}

#[test]
fn padding_set_to_what_it_was_asks_for_no_layout() {
    let tree = TreeRef::new();
    let other = State::new(0);

    // A length that is read from state, and is the same whatever the state.
    let view = {
        let other = other.clone();

        Rectangle.padding(move || {
            other.get();

            4.0_f32
        })
    };
    let mounted = mount(&tree, &view);
    let root = mounted.root();

    tree.place(root, Point::default(), ProposedSize::unspecified());

    assert!(!tree.needs_arrange(root));

    other.set(1);
    flush_effects();

    assert!(!tree.needs_arrange(root));
}

#[test]
fn padding_shrinks_the_offer_by_each_of_its_own_edges() {
    let tree = TreeRef::new();
    let view = Rectangle.padding_insets(EdgeInsets {
        top: 1.0,
        leading: 2.0,
        bottom: 3.0,
        trailing: 4.0,
    });
    let mounted = mount(&tree, &view);
    let root = mounted.root();

    tree.place(root, Point::default(), proposal(100.0, 100.0));

    let inner = tree.children(root)[0];

    // Leading and top are where it starts, and what is left is its size.
    assert_eq!(tree.frame(inner), Some(Rect::new(2.0, 1.0, 94.0, 96.0)));

    // Offered less than the insets take, it gets none and never a negative size.
    tree.place(root, Point::default(), proposal(3.0, 2.0));

    assert_eq!(tree.frame(inner), Some(Rect::new(2.0, 1.0, 0.0, 0.0)));
}
