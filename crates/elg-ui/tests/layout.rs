//! The layout protocol: kept sizes, what placing skips, what invalidation reaches, and how a pass
//! treats the tree.

use elg_core::{Error, ErrorKind};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::{State, flush_effects};
use elg_ui::{
    Change, ElementId, ElementKind, EnvironmentValues, IntoProp, Layout, LowerContext, Mount, Prop,
    TreeRef, View, ViewNode,
};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

/// What a probe was asked, shared with the test.
#[derive(Default)]
struct Counts {
    measures: Cell<u32>,
    arranges: Cell<u32>,
}

/// An element of a size that counts how often it is measured and arranged, and places its children
/// at its own origin with the proposal it was placed with.
struct Probe {
    size: Size,
    counts: Rc<Counts>,
    /// Panics while measuring when set.
    fail: bool,
    /// Asks the tree while measuring when set, which a pass does not allow.
    ask_tree: Option<TreeRef>,
}

impl Probe {
    fn new(width: f32, height: f32, counts: &Rc<Counts>) -> Self {
        Self {
            size: Size::new(width, height),
            counts: counts.clone(),
            fail: false,
            ask_tree: None,
        }
    }
}

impl ElementKind for Probe {
    fn name(&self) -> &'static str {
        "Probe"
    }

    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, _: ProposedSize) -> Size {
        self.counts.measures.set(self.counts.measures.get() + 1);

        assert!(!self.fail, "the probe fails");

        if let Some(tree) = &self.ask_tree {
            tree.len();
        }

        self.size
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        element: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        self.counts.arranges.set(self.counts.arranges.get() + 1);

        for child in layout.children(element) {
            layout.place(child, Point::new(bounds.x, bounds.y), proposal);
        }
    }
}

fn proposal(width: f32) -> ProposedSize {
    ProposedSize {
        width: Some(width),
        height: None,
    }
}

fn probe(tree: &TreeRef, counts: &Rc<Counts>) -> ElementId {
    tree.insert(Probe::new(10.0, 20.0, counts))
}

#[test]
fn a_size_asked_for_twice_is_measured_once() {
    let tree = TreeRef::new();
    let counts = Rc::new(Counts::default());
    let id = probe(&tree, &counts);

    assert_eq!(
        tree.size_that_fits(id, proposal(5.0)),
        Size::new(10.0, 20.0)
    );
    assert_eq!(
        tree.size_that_fits(id, proposal(5.0)),
        Size::new(10.0, 20.0)
    );
    assert_eq!(counts.measures.get(), 1);

    // Another proposal is another question, and nothing and zero are different ones.
    tree.size_that_fits(id, proposal(6.0));
    tree.size_that_fits(id, ProposedSize::unspecified());
    tree.size_that_fits(id, ProposedSize::zero());

    assert_eq!(counts.measures.get(), 4);
}

#[test]
fn a_proposal_that_is_not_a_number_is_never_found_again() {
    let tree = TreeRef::new();
    let counts = Rc::new(Counts::default());
    let id = probe(&tree, &counts);

    tree.size_that_fits(id, proposal(f32::NAN));
    tree.size_that_fits(id, proposal(f32::NAN));

    assert_eq!(counts.measures.get(), 2);
}

#[test]
fn the_kept_sizes_are_dropped_all_at_once_when_a_seventeenth_comes() {
    let tree = TreeRef::new();
    let counts = Rc::new(Counts::default());
    let id = probe(&tree, &counts);

    for width in 0..16 {
        tree.size_that_fits(id, proposal(width as f32));
    }

    assert_eq!(counts.measures.get(), 16);

    // All sixteen are still kept.
    tree.size_that_fits(id, proposal(0.0));
    tree.size_that_fits(id, proposal(15.0));

    assert_eq!(counts.measures.get(), 16);

    // The seventeenth empties the cache before it is kept itself.
    tree.size_that_fits(id, proposal(16.0));
    tree.size_that_fits(id, proposal(16.0));

    assert_eq!(counts.measures.get(), 17);

    tree.size_that_fits(id, proposal(1.0));

    assert_eq!(counts.measures.get(), 18);
}

#[test]
fn placing_what_is_already_there_arranges_nothing_again() {
    let tree = TreeRef::new();
    let counts = Rc::new(Counts::default());
    let id = probe(&tree, &counts);
    let at = Point::new(3.0, 4.0);

    tree.place(id, at, proposal(5.0));

    assert_eq!(counts.arranges.get(), 1);
    assert_eq!(tree.frame(id), Some(Rect::new(3.0, 4.0, 10.0, 20.0)));
    assert!(!tree.needs_arrange(id));

    tree.place(id, at, proposal(5.0));

    assert_eq!(counts.arranges.get(), 1);

    // Another place, or another proposal, or a change inside, is arranged again.
    tree.place(id, Point::new(3.0, 5.0), proposal(5.0));
    tree.place(id, Point::new(3.0, 5.0), proposal(6.0));

    assert_eq!(counts.arranges.get(), 3);

    tree.invalidate_layout(id);
    tree.place(id, Point::new(3.0, 5.0), proposal(6.0));

    assert_eq!(counts.arranges.get(), 4);
}

#[test]
fn an_element_never_placed_has_no_frame() {
    let tree = TreeRef::new();
    let counts = Rc::new(Counts::default());
    let id = probe(&tree, &counts);

    assert_eq!(tree.frame(id), None);
    assert!(tree.needs_arrange(id));
}

#[test]
fn invalidating_reaches_every_ancestor_and_no_sibling() {
    let tree = TreeRef::new();
    let (root_counts, a_counts, b_counts, c_counts) = (
        Rc::new(Counts::default()),
        Rc::new(Counts::default()),
        Rc::new(Counts::default()),
        Rc::new(Counts::default()),
    );
    let root = probe(&tree, &root_counts);
    let a = probe(&tree, &a_counts);
    let b = probe(&tree, &b_counts);
    let c = probe(&tree, &c_counts);

    tree.attach(root, a);
    tree.attach(a, b);
    tree.attach(root, c);

    let offer = proposal(100.0);

    tree.place(root, Point::default(), offer);

    for id in [root, a, b, c] {
        assert!(!tree.needs_arrange(id));
    }

    tree.invalidate_layout(b);

    assert!(tree.needs_arrange(b));
    assert!(tree.needs_arrange(a));
    assert!(tree.needs_arrange(root));
    assert!(!tree.needs_arrange(c));

    // The sizes kept by the ancestors are gone, and the sibling's is kept.
    for id in [root, a, b, c] {
        tree.size_that_fits(id, offer);
    }

    assert_eq!(
        [&root_counts, &a_counts, &b_counts, &c_counts].map(|counts| counts.measures.get()),
        [2, 2, 2, 1]
    );

    // Placing again arranges what needs it, and the sibling is left as it is.
    tree.place(root, Point::default(), offer);

    assert_eq!(
        [&root_counts, &a_counts, &b_counts, &c_counts].map(|counts| counts.arranges.get()),
        [2, 2, 2, 1]
    );
}

/// A view of a probe whose size follows a prop and says it asks for layout.
struct SizedView {
    width: Prop<f32>,
    counts: Rc<Counts>,
    children: Vec<View>,
}

impl ViewNode for SizedView {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(Probe::new(0.0, 20.0, &self.counts));

        context.bind(id, self.width.clone(), |probe: &mut Probe, width| {
            probe.size.width = width;

            Change::Layout
        });

        for child in &self.children {
            let child = child.lower(context);

            context.tree().attach(id, child);
        }

        id
    }
}

#[test]
fn a_property_that_asks_for_layout_drops_the_kept_sizes_above_it() {
    let tree = TreeRef::new();
    let parent_counts = Rc::new(Counts::default());
    let child_counts = Rc::new(Counts::default());
    let width = State::new(10.0_f32);

    let child = View::new(SizedView {
        width: width.clone().into_prop(),
        counts: child_counts.clone(),
        children: Vec::new(),
    });
    let parent = View::new(SizedView {
        width: 50.0_f32.into_prop(),
        counts: parent_counts.clone(),
        children: vec![child],
    });

    let mounted = Mount::new(&tree, &parent, EnvironmentValues::new());
    let root = mounted.root();
    let offer = proposal(100.0);

    tree.place(root, Point::default(), offer);

    let inner = tree.children(root)[0];

    assert_eq!(tree.size_that_fits(inner, offer).width, 10.0);
    assert_eq!(parent_counts.measures.get(), 1);
    assert!(!tree.needs_arrange(root));

    width.set(30.0);
    flush_effects();

    assert!(tree.needs_arrange(root));
    assert_eq!(tree.size_that_fits(inner, offer).width, 30.0);

    // The parent's kept size went too, and it measures again.
    tree.size_that_fits(root, offer);

    assert_eq!(parent_counts.measures.get(), 2);
}

#[test]
fn an_element_whose_measuring_panics_is_there_afterwards_and_the_tree_is_free() {
    let tree = TreeRef::new();
    let counts = Rc::new(Counts::default());
    let id = tree.insert(Probe {
        fail: true,
        ..Probe::new(10.0, 20.0, &counts)
    });

    let outcome = catch_unwind(AssertUnwindSafe(|| {
        tree.size_that_fits(id, proposal(5.0));
    }));

    assert!(outcome.is_err());

    // Its behaviour is back, and the tree can be used.
    assert!(tree.contains(id));
    assert_eq!(tree.name(id), Some("Probe"));
    assert_eq!(
        tree.with_kind_mut::<Probe, _>(id, |probe| {
            probe.fail = false;
            probe.size
        }),
        Some(Size::new(10.0, 20.0))
    );
    assert_eq!(
        tree.size_that_fits(id, proposal(5.0)),
        Size::new(10.0, 20.0)
    );
}

#[test]
fn the_tree_cannot_be_asked_while_a_pass_has_it() {
    let tree = TreeRef::new();
    let counts = Rc::new(Counts::default());
    let id = tree.insert(Probe {
        ask_tree: Some(tree.clone()),
        ..Probe::new(10.0, 20.0, &counts)
    });

    let outcome = catch_unwind(AssertUnwindSafe(|| {
        tree.size_that_fits(id, proposal(5.0));
    }));

    let payload = outcome.expect_err("asking the tree in a pass is refused");
    let error = payload.downcast_ref::<Error>().expect("a usage error");

    assert_eq!(error.kind(), ErrorKind::Usage);
    assert!(error.message().contains("laid out"), "{}", error.message());

    // The element is still there, and the tree is free again.
    assert_eq!(tree.name(id), Some("Probe"));
}
