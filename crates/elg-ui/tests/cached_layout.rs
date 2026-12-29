//! A layout with a cache of its own: made once, kept across passes, and brought up to date when the
//! children change.

mod common;

use common::{Window, square};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::State;
use elg_ui::{
    CachedLayout, EnvironmentValues, ForEach, If, IntoView, Layout, LayoutChild, LayoutExt, Mount,
    TreeRef, View, cached_container,
};
use std::cell::Cell;
use std::rc::Rc;

/// How often the layout was asked to make or update its cache, to measure and to place.
#[derive(Default)]
struct Counts {
    made: Cell<u32>,
    updated: Cell<u32>,
    measured: Cell<u32>,
    placed: Cell<u32>,
    /// Panic when the cache is made, once.
    panic_on_make: Cell<bool>,
}

/// Puts its children in a row. Its cache is the widths of the children, read when it was made.
struct Row(Rc<Counts>);

impl Row {
    fn widths(layout: &mut Layout<'_>, children: &[LayoutChild]) -> Vec<f32> {
        children
            .iter()
            .map(|child| child.size_that_fits(layout, ProposedSize::default()).width)
            .collect()
    }
}

impl CachedLayout for Row {
    type Cache = Vec<f32>;

    fn make_cache(&self, layout: &mut Layout<'_>, children: &[LayoutChild]) -> Vec<f32> {
        self.0.made.set(self.0.made.get() + 1);

        if self.0.panic_on_make.replace(false) {
            panic!("a layout that cannot make its cache");
        }

        Self::widths(layout, children)
    }

    fn update_cache(
        &self,
        cache: &mut Vec<f32>,
        layout: &mut Layout<'_>,
        children: &[LayoutChild],
    ) {
        self.0.updated.set(self.0.updated.get() + 1);

        *cache = Self::widths(layout, children);
    }

    fn size_that_fits(
        &self,
        _: &mut Layout<'_>,
        _: ProposedSize,
        _: &[LayoutChild],
        cache: &mut Vec<f32>,
    ) -> Size {
        self.0.measured.set(self.0.measured.get() + 1);

        Size::new(cache.iter().sum(), 10.0)
    }

    fn place_children(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        children: &[LayoutChild],
        cache: &mut Vec<f32>,
    ) {
        self.0.placed.set(self.0.placed.get() + 1);

        let mut x = bounds.x;

        for (child, width) in children.iter().zip(cache.iter()) {
            child.place(layout, Point::new(x, bounds.y), proposal);

            x += width;
        }
    }
}

/// A child `width` wide: a number, or a state that it follows.
fn wide(width: impl Into<Wide>) -> View {
    let width = width.into();

    square().frame_with(|o| {
        o.width(move || width.get())
            .height(10.0)
            .alignment(elg_geometry::Alignment::TOP_LEADING)
    })
}

#[derive(Clone, Copy)]
enum Wide {
    Fixed(f32),
    Follows(State<f32>),
}

impl Wide {
    fn get(self) -> f32 {
        match self {
            Wide::Fixed(width) => width,
            Wide::Follows(state) => state.get(),
        }
    }
}

impl From<f32> for Wide {
    fn from(width: f32) -> Self {
        Wide::Fixed(width)
    }
}

impl From<State<f32>> for Wide {
    fn from(state: State<f32>) -> Self {
        Wide::Follows(state)
    }
}

fn row(counts: &Rc<Counts>, children: Vec<View>) -> View {
    cached_container(Row(counts.clone()), children)
}

#[test]
fn the_cache_is_made_once_and_kept_across_sizes_places_and_frames() {
    let counts = Rc::new(Counts::default());
    let mut window = Window::fill(row(&counts, vec![wide(10.0), wide(20.0)]));
    let root = window.mount().root();

    for width in [100.0, 50.0, 300.0] {
        window.tree.size_that_fits(
            root,
            ProposedSize {
                width: Some(width),
                height: None,
            },
        );
    }

    window.relayout();
    window.frame();
    window.relayout();

    assert_eq!(counts.made.get(), 1, "made once");
    assert_eq!(counts.updated.get(), 0, "nothing changed");
    assert!(counts.measured.get() >= 1 && counts.placed.get() >= 1);
}

#[test]
fn a_child_that_changes_size_has_the_cache_brought_up_to_date_before_the_next_pass() {
    let counts = Rc::new(Counts::default());
    let second = State::new(20.0_f32);
    let mut window = Window::fill(row(&counts, vec![wide(10.0), wide(second)]));
    let root = window.mount().root();

    window.relayout();

    assert_eq!(
        window
            .tree
            .size_that_fits(root, ProposedSize::default())
            .width,
        30.0
    );

    second.set(50.0);
    window.frame();

    assert_eq!(
        window
            .tree
            .size_that_fits(root, ProposedSize::default())
            .width,
        60.0
    );
    assert_eq!(counts.made.get(), 1);
    assert_eq!(
        counts.updated.get(),
        1,
        "brought up to date once, not made again"
    );
}

#[test]
fn a_child_that_comes_or_goes_has_the_cache_brought_up_to_date() {
    let counts = Rc::new(Counts::default());
    let shown = State::new(false);
    let items = State::new(vec![1, 2]);
    let mut window = Window::fill(row(
        &counts,
        vec![
            wide(10.0),
            If::new(shown, wide(100.0)).into_view(),
            ForEach::new(items, |item| *item, |_| wide(1.0)).into_view(),
        ],
    ));
    let root = window.mount().root();

    window.relayout();

    assert_eq!(
        window
            .tree
            .size_that_fits(root, ProposedSize::default())
            .width,
        12.0
    );

    shown.set(true);
    window.frame();
    window.relayout();

    assert_eq!(
        window
            .tree
            .size_that_fits(root, ProposedSize::default())
            .width,
        112.0
    );

    items.set(vec![1, 2, 3, 4]);
    window.frame();
    window.relayout();

    assert_eq!(
        window
            .tree
            .size_that_fits(root, ProposedSize::default())
            .width,
        114.0
    );
    assert_eq!(counts.made.get(), 1);
    assert!(
        counts.updated.get() >= 2,
        "updated for each change: {}",
        counts.updated.get()
    );
}

#[test]
fn a_layout_that_panics_in_making_its_cache_is_reported_once_and_makes_it_again_when_invalidated() {
    let counts = Rc::new(Counts::default());
    let view = row(&counts, vec![wide(10.0), wide(20.0)]);
    let tree = TreeRef::new();

    counts.panic_on_make.set(true);
    elg_core::begin_app_errors();

    let mounted = Mount::new(&tree, &view, EnvironmentValues::new());
    let root = mounted.root();
    let proposal = ProposedSize::default();

    assert_eq!(tree.size_that_fits(root, proposal), Size::default());
    assert_eq!(counts.made.get(), 1);

    // Asked again, it is not run again: it failed.
    assert_eq!(
        tree.size_that_fits(
            root,
            ProposedSize {
                width: Some(5.0),
                height: None
            }
        ),
        Size::default()
    );
    assert_eq!(counts.made.get(), 1);

    // Invalidated, it is tried again, and the cache is made again, not updated from nothing.
    tree.invalidate_layout(tree.children(root)[0]);

    assert_eq!(tree.size_that_fits(root, proposal).width, 30.0);
    assert_eq!(counts.made.get(), 2);
    assert_eq!(counts.updated.get(), 0);

    let heard = std::cell::RefCell::new(Vec::new());

    elg_core::handle_app_errors(&mut |exception, code| {
        heard.borrow_mut().push((code, exception.message()));

        elg_core::ErrorAction::Resume
    });
    elg_core::end_app_errors();

    assert_eq!(
        *heard.borrow(),
        vec![(
            elg_core::AppCode::Layout,
            "a layout that cannot make its cache".to_owned()
        )]
    );
}
