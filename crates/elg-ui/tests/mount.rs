//! Mounting views into a tree: when bodies run, in what order a mount ends, what stale ids do, and
//! what removal during dispatch does.

use elg_core::{AppCode, ErrorAction};
use elg_reactive::{Scope, State, effect, flush_effects, on_scope_end};
use elg_ui::{
    Change, Component, ElementId, ElementKind, EnvironmentValues, Group, IntoProp, IntoView,
    LowerContext, Mount, Prop, TreeRef, View, ViewNode,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// An element with one number, which is what a property of a real one would be.
struct Label {
    value: i32,
}

impl ElementKind for Label {
    fn name(&self) -> &'static str {
        "Label"
    }
}

struct LabelView {
    value: Prop<i32>,
}

impl ViewNode for LabelView {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(Label { value: 0 });

        context.bind(id, self.value.clone(), |label: &mut Label, value| {
            label.value = value;

            Change::None
        });

        id
    }
}

fn label(value: impl IntoProp<i32>) -> View {
    View::new(LabelView {
        value: value.into_prop(),
    })
}

fn value_of(tree: &TreeRef, id: ElementId) -> Option<i32> {
    tree.with_kind_mut::<Label, _>(id, |label| label.value)
}

fn mount(tree: &TreeRef, view: &View) -> Mount {
    Mount::new(tree, view, EnvironmentValues::new())
}

/// A component that counts how often its body runs.
struct Counted {
    runs: Rc<Cell<u32>>,
    state: State<i32>,
}

impl Component for Counted {
    fn body(&self) -> impl IntoView {
        self.runs.set(self.runs.get() + 1);

        label(self.state.clone())
    }
}

#[test]
fn a_body_runs_once_for_each_mount_and_not_when_the_state_it_reads_changes() {
    let tree = TreeRef::new();
    let runs = Rc::new(Cell::new(0));
    let state = State::new(1);

    let view = Counted {
        runs: runs.clone(),
        state: state.clone(),
    }
    .into_view();

    let first = mount(&tree, &view);

    assert_eq!(runs.get(), 1);
    assert_eq!(value_of(&tree, first.root()), Some(1));

    // The state is read by the property, which is updated, and not by the body.
    state.set(2);
    flush_effects();

    assert_eq!(runs.get(), 1);
    assert_eq!(value_of(&tree, first.root()), Some(2));

    // Another mount of the same view runs the body again, and they do not share what they made.
    let second = mount(&tree, &view);

    assert_eq!(runs.get(), 2);
    assert_ne!(first.root(), second.root());

    state.set(3);
    flush_effects();

    assert_eq!(value_of(&tree, first.root()), Some(3));
    assert_eq!(value_of(&tree, second.root()), Some(3));
}

/// A node that notes what the tree looks like when its scope ends.
struct Watching {
    log: Rc<RefCell<Vec<String>>>,
    tree: TreeRef,
    name: &'static str,
}

impl ViewNode for Watching {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(Label { value: 0 });
        let (log, tree, name) = (self.log.clone(), self.tree.clone(), self.name);

        on_scope_end(move || {
            log.borrow_mut()
                .push(format!("{name} ends, element there: {}", tree.contains(id)));
        });

        id
    }
}

#[test]
fn a_mount_ends_its_scopes_before_any_element_is_removed() {
    let tree = TreeRef::new();
    let log = Rc::new(RefCell::new(Vec::new()));

    let watching = |name| {
        View::new(Watching {
            log: log.clone(),
            tree: tree.clone(),
            name,
        })
    };

    // A component inside a component, with elements inside a group.
    let inner = {
        let (a, b) = (watching("a"), watching("b"));

        View::component(move || Group::of(vec![a.clone(), b.clone()]))
    };
    let outer = View::component(move || inner.clone());

    let mounted = mount(&tree, &outer);
    let count = tree.len();

    assert_eq!(count, 3, "a group and its two elements");

    drop(mounted);

    // Every scope ended while its elements were still there, and then they went.
    assert_eq!(
        *log.borrow(),
        vec![
            "b ends, element there: true".to_owned(),
            "a ends, element there: true".to_owned()
        ]
    );
    assert_eq!(tree.len(), 0);
}

#[test]
fn a_body_that_fails_leaves_a_stand_in_and_ends_what_it_made() {
    let tree = TreeRef::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let ended = log.clone();

    let broken = View::component(move || {
        let ended = ended.clone();

        on_scope_end(move || ended.borrow_mut().push("the broken body's scope ended"));

        panic!("the body is broken");
    });

    elg_core::begin_app_errors();

    let mounted = mount(&tree, &Group::of(vec![label(1), broken, label(3)]));

    let heard = RefCell::new(Vec::new());
    let quit = elg_core::handle_app_errors(&mut |exception, code| {
        heard.borrow_mut().push((code, exception.message()));

        ErrorAction::Resume
    });

    elg_core::end_app_errors();

    assert!(quit.is_none());
    assert_eq!(
        *heard.borrow(),
        vec![(AppCode::Body, "the body is broken".to_owned())]
    );

    // The scope of the failed body ended at once, and the siblings are there.
    assert_eq!(*log.borrow(), vec!["the broken body's scope ended"]);

    let children = tree.children(mounted.root());
    let names: Vec<_> = children.iter().map(|id| tree.name(*id)).collect();

    assert_eq!(
        names,
        vec![Some("Label"), Some("BodyFailed"), Some("Label")]
    );
}

#[test]
fn a_static_prop_is_applied_once_and_a_reactive_one_follows_its_state() {
    let tree = TreeRef::new();
    let state = State::new(10);
    let mounted = mount(
        &tree,
        &Group::of(vec![
            label(4),
            label(state.clone()),
            label({
                let state = state.clone();

                move || state.get() * 2
            }),
        ]),
    );

    let ids = tree.children(mounted.root());

    assert_eq!(
        ids.iter()
            .map(|id| value_of(&tree, *id))
            .collect::<Vec<_>>(),
        vec![Some(4), Some(10), Some(20)]
    );

    state.set(11);
    flush_effects();

    assert_eq!(
        ids.iter()
            .map(|id| value_of(&tree, *id))
            .collect::<Vec<_>>(),
        vec![Some(4), Some(11), Some(22)]
    );
}

#[test]
fn what_a_gone_elements_property_read_does_nothing_to_the_element_that_took_its_slot() {
    let tree = TreeRef::new();
    let state = State::new(5);

    let first = mount(&tree, &label(state.clone()));
    let old = first.root();

    drop(first);

    assert!(!tree.contains(old));

    let second = mount(&tree, &label(9));

    assert_ne!(second.root(), old);

    state.set(6);
    flush_effects();

    assert_eq!(value_of(&tree, second.root()), Some(9));
    assert_eq!(value_of(&tree, old), None);
}

#[test]
fn removals_during_a_dispatch_wait_for_the_mount_too() {
    let tree = TreeRef::new();
    let mounted = mount(&tree, &Group::of(vec![label(1), label(2)]));
    let root = mounted.root();

    let guard = tree.begin_dispatch();

    drop(mounted);

    assert!(tree.contains(root));
    assert_eq!(tree.len(), 3);

    drop(guard);

    assert_eq!(tree.len(), 0);
}

#[test]
fn mounting_inside_an_effect_does_not_make_the_effect_depend_on_what_bodies_read() {
    let tree = TreeRef::new();
    let runs = Rc::new(Cell::new(0));
    let effect_runs = Rc::new(Cell::new(0));
    let state = State::new(1);
    let owner = Scope::new();
    let mounted: Rc<RefCell<Vec<Mount>>> = Rc::default();

    // The body reads the state itself, which is what an effect that mounts it could depend on.
    let view = {
        let (runs, state) = (runs.clone(), state.clone());

        View::component(move || {
            runs.set(runs.get() + 1);

            label(state.get())
        })
    };

    {
        let (tree, view, effect_runs, mounted) =
            (tree.clone(), view, effect_runs.clone(), mounted.clone());

        owner.run(|| {
            effect(move || {
                effect_runs.set(effect_runs.get() + 1);
                mounted.borrow_mut().push(mount(&tree, &view));
            });
        });
    }

    assert_eq!((runs.get(), effect_runs.get()), (1, 1));

    // The body and the effect that mounted it do not run again.
    state.set(2);
    flush_effects();

    assert_eq!((runs.get(), effect_runs.get()), (1, 1));

    // What was read in the body was read once, for the first value.
    let id = mounted.borrow()[0].root();

    assert_eq!(value_of(&tree, id), Some(1));
}
