//! A layout of the app's in the DSL: `(MyLayout { .. }) { children }`, and `(Cached(MyLayout)) { children }` for
//! one with a cache. An element that is a parenthesised expression takes its block as it always did.

use eleganceui::prelude::*;
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_ui::{EnvironmentValues, Mount, TreeRef};
use std::cell::Cell;
use std::rc::Rc;

/// Puts its children in a row, `gap` apart.
struct Row {
    gap: f32,
}

impl ContainerLayout for Row {
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        _: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        let sizes: Vec<Size> = children
            .iter()
            .map(|child| child.size_that_fits(layout, ProposedSize::default()))
            .collect();
        let gaps = self.gap * sizes.len().saturating_sub(1) as f32;

        Size::new(
            sizes.iter().map(|size| size.width).sum::<f32>() + gaps,
            sizes.iter().map(|size| size.height).fold(0.0, f32::max),
        )
    }

    fn place_children(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        _: ProposedSize,
        children: &[LayoutChild],
    ) {
        let mut x = bounds.x;

        for child in children {
            let size = child.size_that_fits(layout, ProposedSize::default());

            child.place(
                layout,
                Point::new(x, bounds.y),
                ProposedSize {
                    width: Some(size.width),
                    height: Some(size.height),
                },
            );

            x += size.width + self.gap;
        }
    }
}

/// The same, with the widths of the children as its cache, and a count of how often it makes it.
struct CachedRow {
    made: Rc<Cell<u32>>,
}

impl CachedLayout for CachedRow {
    type Cache = Vec<Size>;

    fn make_cache(&self, layout: &mut Layout<'_>, children: &[LayoutChild]) -> Vec<Size> {
        self.made.set(self.made.get() + 1);

        children
            .iter()
            .map(|child| child.size_that_fits(layout, ProposedSize::default()))
            .collect()
    }

    fn size_that_fits(
        &self,
        _: &mut Layout<'_>,
        _: ProposedSize,
        _: &[LayoutChild],
        cache: &mut Vec<Size>,
    ) -> Size {
        Size::new(cache.iter().map(|size| size.width).sum(), 10.0)
    }

    fn place_children(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        _: ProposedSize,
        children: &[LayoutChild],
        cache: &mut Vec<Size>,
    ) {
        let mut x = bounds.x;

        for (child, size) in children.iter().zip(cache.iter()) {
            child.place(
                layout,
                Point::new(x, bounds.y),
                ProposedSize {
                    width: Some(size.width),
                    height: Some(size.height),
                },
            );

            x += size.width;
        }
    }
}

fn size_of(view: View) -> Size {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());

    tree.place_settled(mount.root(), Point::default(), ProposedSize::default());

    let frame = tree.frame(mount.root()).expect("it is placed");

    Size::new(frame.width, frame.height)
}

#[test]
fn a_layout_of_the_apps_arranges_the_block_that_follows_it() {
    let view = elg! {
        (Row { gap: 4.0 }) {
            Rectangle().frame(10, 20)
            Rectangle().frame(30, 5)
        }
    };

    assert_eq!(size_of(view.into_view()), Size::new(44.0, 20.0));
}

#[test]
fn a_cached_layout_is_written_in_cached_and_makes_its_cache_once() {
    let made = Rc::new(Cell::new(0));
    let view = elg! {
        (Cached(CachedRow { made: made.clone() })) {
            Rectangle().frame(10, 20)
            Rectangle().frame(30, 5)
        }
    };

    assert_eq!(size_of(view.into_view()), Size::new(40.0, 10.0));
    assert_eq!(made.get(), 1);
}

#[test]
fn a_parenthesised_element_still_takes_its_block_and_a_layout_can_take_modifiers() {
    let view = elg! {
        (VStack::new().spacing(0.0)) {
            Rectangle().frame(10, 20)
            Rectangle().frame(30, 5)
        }
    };

    assert_eq!(size_of(view.into_view()), Size::new(30.0, 25.0));

    let padded = elg! {
        (Row { gap: 0.0 }) {
            Rectangle().frame(10, 20)
        }
        .padding(2)
    };

    assert_eq!(size_of(padded.into_view()), Size::new(14.0, 24.0));
}

#[test]
fn a_layout_makes_a_view_of_views_in_plain_rust_and_a_size_is_a_proposal() {
    let children = vec![
        Rectangle().frame(10, 20).into_view(),
        Rectangle().frame(30, 5).into_view(),
    ];
    let row = Row { gap: 4.0 }.view(children);

    assert_eq!(size_of(row), Size::new(44.0, 20.0));
    assert_eq!(
        ProposedSize::from(Size::new(3.0, 4.0)),
        ProposedSize {
            width: Some(3.0),
            height: Some(4.0)
        }
    );
}
