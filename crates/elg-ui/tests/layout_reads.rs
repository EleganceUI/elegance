//! Layout code of an app's own that reads state is laid out again when that changes.

mod common;

use common::square;
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::{State, flush_effects};
use elg_ui::{
    CachedLayout, ContainerLayout, ElementId, ElementKind, EnvironmentValues, HStack, IntoView,
    Layout, LayoutChild, LayoutExt, LayoutModifier, LowerContext, ModifierExt, Mount, Rectangle,
    TreeRef, View, ViewNode, cached_container, container,
};
use std::cell::Cell;
use std::rc::Rc;

fn mount(tree: &TreeRef, view: View) -> Mount {
    Mount::new(tree, &view, EnvironmentValues::new())
}

fn wide(width: f32) -> ProposedSize {
    ProposedSize {
        width: Some(width),
        height: None,
    }
}

/// Takes the room beside a column, or `least` where no width is offered, and puts its content `down` from its top.
struct Beside {
    column: State<f32>,
    least: State<f32>,
    down: State<f32>,
}

impl LayoutModifier for Beside {
    fn size_that_fits(&self, _: &mut Layout<'_>, proposal: ProposedSize, _: LayoutChild) -> Size {
        let width = match proposal.width {
            Some(room) => room - self.column.get(),
            None => self.least.get(),
        };

        Size::new(width, 10.0)
    }

    fn place(&self, layout: &mut Layout<'_>, bounds: Rect, _: ProposedSize, content: LayoutChild) {
        let at = Point::new(bounds.x, bounds.y + self.down.get());

        content.place(layout, at, wide(bounds.width));
    }
}

#[test]
fn a_layout_modifier_goes_by_all_the_state_that_it_read_for_any_size() {
    let _owner = elg_reactive::Scope::new();
    let (column, least, down) = (State::new(60.0), State::new(20.0), State::new(0.0));
    let tree = TreeRef::new();
    let mounted = mount(
        &tree,
        Rectangle.layout_modifier(Beside {
            column,
            least,
            down,
        }),
    );
    let root = mounted.root();
    let sizes = || {
        [
            tree.size_that_fits(root, wide(100.0)).width,
            tree.size_that_fits(root, ProposedSize::unspecified()).width,
        ]
    };

    assert_eq!(sizes(), [40.0, 20.0]);

    // It was read for the size before the last one.
    column.set(70.0);
    flush_effects();
    assert_eq!(sizes(), [30.0, 20.0]);

    least.set(25.0);
    flush_effects();
    assert_eq!(sizes(), [30.0, 25.0]);

    // What is only read to place the content is followed too.
    let content = tree.children(root)[0];
    let top = || {
        tree.place(root, Point::default(), wide(100.0));

        tree.frame(content).expect("it is placed").y
    };

    assert_eq!(top(), 0.0);

    down.set(5.0);
    flush_effects();
    assert_eq!(top(), 5.0);
}

/// Gives its children the same width, and `gap` between them.
struct Even {
    width: State<f32>,
    gap: State<f32>,
}

impl ContainerLayout for Even {
    fn size_that_fits(
        &self,
        _: &mut Layout<'_>,
        _: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        Size::new(self.width.get() * children.len() as f32, 10.0)
    }

    fn place_children(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        _: ProposedSize,
        children: &[LayoutChild],
    ) {
        let step = self.width.peek() + self.gap.get();

        for (index, child) in children.iter().enumerate() {
            let at = Point::new(bounds.x + step * index as f32, bounds.y);

            child.place(layout, at, wide(self.width.peek()));
        }
    }
}

/// Keeps how wide it is, which it reads as it makes its cache.
struct Kept(State<f32>);

impl CachedLayout for Kept {
    type Cache = f32;

    fn make_cache(&self, _: &mut Layout<'_>, _: &[LayoutChild]) -> f32 {
        self.0.get()
    }

    fn size_that_fits(
        &self,
        _: &mut Layout<'_>,
        _: ProposedSize,
        _: &[LayoutChild],
        width: &mut f32,
    ) -> Size {
        Size::new(*width, 10.0)
    }

    fn place_children(
        &self,
        _: &mut Layout<'_>,
        _: Rect,
        _: ProposedSize,
        _: &[LayoutChild],
        _: &mut f32,
    ) {
    }
}

#[test]
fn a_layout_of_an_app_follows_the_state_that_it_reads_with_or_without_a_cache() {
    let _owner = elg_reactive::Scope::new();
    let (width, gap) = (State::new(10.0), State::new(0.0));
    let tree = TreeRef::new();
    let children = vec![square(), square()];
    let even = mount(&tree, container(Even { width, gap }, children));
    let kept = mount(&tree, cached_container(Kept(width), vec![square()]));
    let last = tree.children(even.root())[1];
    let look = || {
        for mounted in [&even, &kept] {
            tree.place(mounted.root(), Point::default(), wide(100.0));
        }

        [
            tree.frame(even.root()).expect("it is placed").width,
            tree.frame(last).expect("it is placed").x,
            tree.frame(kept.root()).expect("it is placed").width,
        ]
    };

    assert_eq!(look(), [20.0, 10.0, 10.0]);

    width.set(30.0);
    flush_effects();
    assert_eq!(look(), [60.0, 30.0, 30.0]);

    gap.set(4.0);
    flush_effects();
    assert_eq!(look(), [60.0, 34.0, 30.0]);
}

/// Has as much of a say about the room as `priority`.
struct Ranked(State<f32>);

impl LayoutModifier for Ranked {
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> Size {
        content.size_that_fits(layout, proposal)
    }

    fn place(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        content: LayoutChild,
    ) {
        content.place(layout, Point::new(bounds.x, bounds.y), proposal);
    }

    fn layout_priority(&self) -> Option<f32> {
        Some(self.0.get())
    }
}

#[test]
fn a_stack_shares_its_room_again_when_the_priority_that_a_modifier_reads_changes() {
    let _owner = elg_reactive::Scope::new();
    let priority = State::new(0.0);
    let tree = TreeRef::new();
    let ranked = Rectangle.layout_modifier(Ranked(priority));
    let stack = HStack::new()
        .spacing(0.0)
        .child(ranked)
        .child(Rectangle)
        .into_view();
    let mounted = mount(&tree, stack);
    let first = tree.children(mounted.root())[0];
    let width = || {
        tree.place(mounted.root(), Point::default(), wide(100.0));

        tree.frame(first).expect("it is placed").width
    };

    assert_eq!(width(), 50.0);

    priority.set(1.0);
    flush_effects();
    assert_eq!(width(), 100.0);
}

/// As wide as `wide` or `narrow` says, and counts how often it is asked.
struct Either {
    is_wide: Rc<Cell<bool>>,
    wide: State<f32>,
    narrow: State<f32>,
    asked: Rc<Cell<u32>>,
}

impl ContainerLayout for Either {
    fn size_that_fits(&self, _: &mut Layout<'_>, _: ProposedSize, _: &[LayoutChild]) -> Size {
        self.asked.set(self.asked.get() + 1);

        let width = if self.is_wide.get() {
            self.wide
        } else {
            self.narrow
        };

        Size::new(width.get(), 10.0)
    }

    fn place_children(&self, _: &mut Layout<'_>, _: Rect, _: ProposedSize, _: &[LayoutChild]) {}
}

#[test]
fn a_layout_does_not_go_by_what_it_read_before_it_was_worked_out_anew() {
    let _owner = elg_reactive::Scope::new();
    let (wide_state, narrow) = (State::new(50.0), State::new(20.0));
    let (is_wide, asked) = (Rc::new(Cell::new(true)), Rc::new(Cell::new(0)));
    let child = State::new(10.0);
    let tree = TreeRef::new();
    let mounted = mount(
        &tree,
        container(
            Either {
                is_wide: is_wide.clone(),
                wide: wide_state,
                narrow,
                asked: asked.clone(),
            },
            vec![Rectangle.frame(child, 10.0)],
        ),
    );
    let width = || tree.size_that_fits(mounted.root(), wide(100.0)).width;

    assert_eq!(width(), 50.0);

    // Something else than state has it laid out again, and it reads the other one now.
    is_wide.set(false);
    child.set(12.0);
    flush_effects();
    assert_eq!(width(), 20.0);

    let before = asked.get();

    wide_state.set(60.0);
    flush_effects();
    assert_eq!((width(), asked.get()), (20.0, before));

    narrow.set(25.0);
    flush_effects();
    assert_eq!(width(), 25.0);
}

/// Has the size of its one child, and counts how often it is asked.
struct Around(Rc<Cell<u32>>);

impl ContainerLayout for Around {
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        self.0.set(self.0.get() + 1);

        children[0].size_that_fits(layout, proposal)
    }

    fn place_children(&self, _: &mut Layout<'_>, _: Rect, _: ProposedSize, _: &[LayoutChild]) {}
}

/// An element that reads state as it is measured, and follows it in no way.
struct Reading(State<f32>);

impl ElementKind for Reading {
    fn name(&self) -> &'static str {
        "Reading"
    }

    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, _: ProposedSize) -> Size {
        Size::new(self.0.get(), 10.0)
    }
}

impl ViewNode for Reading {
    fn lower(&self, context: &LowerContext) -> ElementId {
        context.tree().insert(Reading(self.0))
    }
}

#[test]
fn what_a_child_reads_is_not_what_the_layout_around_it_goes_by() {
    let _owner = elg_reactive::Scope::new();
    let (width, asked) = (State::new(10.0), Rc::new(Cell::new(0)));
    let tree = TreeRef::new();
    let mounted = mount(
        &tree,
        container(Around(asked.clone()), vec![View::new(Reading(width))]),
    );
    let measure = || tree.size_that_fits(mounted.root(), wide(100.0)).width;

    assert_eq!((measure(), asked.get()), (10.0, 1));

    width.set(20.0);
    flush_effects();
    assert_eq!((measure(), asked.get()), (10.0, 1));
}
