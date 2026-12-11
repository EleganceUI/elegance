//! Size observers: a view is told its size in device pixels once it is placed, and then when that
//! changes. Ported from the C++ tests of size observation.

use elg_geometry::{PixelSize, Point, ProposedSize};
use elg_ui::{
    EnvironmentValues, Mount, Rectangle, ShapeExt, SizeObserverExt, TreeRef, View, ViewExt,
};
use std::cell::RefCell;
use std::rc::Rc;

fn both(width: f32, height: f32) -> ProposedSize {
    ProposedSize {
        width: Some(width),
        height: Some(height),
    }
}

fn observed() -> (View, Rc<RefCell<Vec<PixelSize>>>) {
    let sizes: Rc<RefCell<Vec<PixelSize>>> = Rc::default();
    let seen = sizes.clone();
    let view = Rectangle
        .fill(elg_paint::Color::WHITE)
        .on_size_change(move |size| seen.borrow_mut().push(size));

    (view, sizes)
}

fn px(width: u32, height: u32) -> PixelSize {
    PixelSize { width, height }
}

#[test]
fn size_observers_report_after_placement_on_a_resize_and_on_a_change_of_scale() {
    let (view, sizes) = observed();
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let root = mount.root();

    // Nothing is reported for what is placed nowhere, nor for what is measured on the way.
    tree.notify_render_size(2.0);
    tree.size_that_fits(root, both(500.0, 500.0));
    tree.size_that_fits(root, both(10.0, 10.0));
    tree.notify_render_size(2.0);

    assert!(sizes.borrow().is_empty());

    tree.place(root, Point::default(), both(100.0, 50.0));
    tree.notify_render_size(2.0);

    assert_eq!(*sizes.borrow(), [px(200, 100)]);

    // The same again tells nothing; another scale with the same frame is another size.
    tree.place(root, Point::default(), both(100.0, 50.0));
    tree.notify_render_size(2.0);

    assert_eq!(sizes.borrow().len(), 1);

    tree.notify_render_size(1.5);

    assert_eq!(sizes.borrow().last(), Some(&px(150, 75)));

    // A frame that is a fraction larger is rounded up to a pixel.
    tree.place(root, Point::default(), both(100.25, 50.25));
    tree.notify_render_size(1.5);

    assert_eq!(sizes.borrow().last(), Some(&px(151, 76)));
    assert_eq!(sizes.borrow().len(), 3);

    // The same size in pixels after rounding, and a change of place alone, tell nothing.
    tree.place(root, Point::default(), both(100.3, 50.3));
    tree.notify_render_size(1.5);
    tree.place(root, Point::new(20.0, 30.0), both(100.3, 50.3));
    tree.notify_render_size(1.5);

    assert_eq!(sizes.borrow().len(), 3);
}

#[test]
fn every_mount_of_a_view_is_told_on_its_own() {
    let (view, sizes) = observed();
    let first = TreeRef::new();
    let a = Mount::new(&first, &view, EnvironmentValues::new());

    first.place(a.root(), Point::default(), both(100.3, 50.3));
    first.notify_render_size(1.5);

    let second = TreeRef::new();
    let b = Mount::new(&second, &view, EnvironmentValues::new());

    second.place(b.root(), Point::default(), both(100.3, 50.3));
    second.notify_render_size(1.5);

    assert_eq!(*sizes.borrow(), [px(151, 76), px(151, 76)]);

    // A view that is mounted again after the first went has a mount of its own.
    drop(a);

    let third = TreeRef::new();
    let c = Mount::new(&third, &view, EnvironmentValues::new());

    third.place(c.root(), Point::default(), both(100.3, 50.3));
    third.notify_render_size(1.5);

    assert_eq!(sizes.borrow().len(), 3);
}

#[test]
fn the_size_is_that_of_the_observed_view_inside_what_is_around_it_and_zero_may_be_told() {
    let sizes: Rc<RefCell<Vec<PixelSize>>> = Rc::default();
    let seen = sizes.clone();
    let view = Rectangle
        .fill(elg_paint::Color::WHITE)
        .on_size_change(move |size| seen.borrow_mut().push(size))
        .padding(10.0);
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());

    tree.place(mount.root(), Point::default(), both(100.0, 80.0));
    tree.notify_render_size(2.0);

    assert_eq!(sizes.borrow().last(), Some(&px(160, 120)));

    tree.place(mount.root(), Point::default(), both(20.0, 20.0));
    tree.notify_render_size(2.0);

    assert_eq!(sizes.borrow().last(), Some(&px(0, 0)));
    assert_eq!(sizes.borrow().len(), 2);

    // A change of scale that leaves the pixels as they were tells nothing.
    tree.notify_render_size(3.0);

    assert_eq!(sizes.borrow().len(), 2);
}

#[test]
fn a_scale_that_is_not_positive_is_ignored_and_a_huge_one_saturates() {
    let (view, sizes) = observed();
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());

    tree.place(mount.root(), Point::default(), both(100.0, 50.0));
    tree.notify_render_size(0.0);
    tree.notify_render_size(-1.0);
    tree.notify_render_size(f32::NAN);

    assert!(sizes.borrow().is_empty());

    tree.notify_render_size(f32::MAX);

    assert_eq!(*sizes.borrow(), [px(u32::MAX, u32::MAX)]);
}

#[test]
fn painting_tells_the_observers_the_size_at_the_scale_it_paints_at() {
    let (view, sizes) = observed();
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());

    tree.place(mount.root(), Point::default(), both(30.0, 10.0));
    tree.paint(mount.root(), 2.0);

    assert_eq!(*sizes.borrow(), [px(60, 20)]);
}
