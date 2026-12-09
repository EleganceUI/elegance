//! A list of views that follows a list of items: each item has a key, its view is made once and kept
//! while its key and its value stay, and it ends, with what it made, when the item goes.

use crate::environment::EnvironmentValues;
use crate::layout::Layout;
use crate::paint::DisplayList;
use crate::prop::IntoProp;
use crate::tree::{ElementId, ElementKind, TreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_core::log_warning;
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::{Scope, Signal, State, effect, on_scope_end, untrack};
use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// What names an item among the others: a number or a text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemKey {
    Number(i64),
    Text(String),
}

/// What can be the key of an item.
pub trait IntoItemKey {
    fn into_item_key(self) -> ItemKey;
}

macro_rules! number_keys {
    ($($number:ty),*) => {$(
        impl IntoItemKey for $number {
            fn into_item_key(self) -> ItemKey {
                ItemKey::Number(self as i64)
            }
        }
    )*};
}

number_keys!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

impl IntoItemKey for &str {
    fn into_item_key(self) -> ItemKey {
        ItemKey::Text(self.to_owned())
    }
}

impl IntoItemKey for String {
    fn into_item_key(self) -> ItemKey {
        ItemKey::Text(self)
    }
}

impl IntoItemKey for ItemKey {
    fn into_item_key(self) -> ItemKey {
        self
    }
}

/// One item of a list, as it is given to what mounts it.
#[derive(Clone)]
pub(crate) struct ForEachItem {
    pub key: ItemKey,
    /// What the item is, to tell a change of it: none for an item that is kept whatever it becomes.
    pub value: Option<Rc<dyn Any>>,
    pub equals: fn(&dyn Any, &dyn Any) -> bool,
    pub view: Rc<dyn Fn() -> View>,
}

fn same_value<T: PartialEq + 'static>(old: &dyn Any, new: &dyn Any) -> bool {
    match (old.downcast_ref::<T>(), new.downcast_ref::<T>()) {
        (Some(old), Some(new)) => old == new,
        _ => false,
    }
}

fn always(_: &dyn Any, _: &dyn Any) -> bool {
    true
}

/// What makes the items of a list, in the environment where the list is.
pub(crate) type Items = Rc<dyn Fn(&EnvironmentValues) -> Vec<ForEachItem>>;

/// A list of views, one for each item of a list that can change. The views of the items that are
/// kept are kept, and only those of new items, or of items whose value changed, are made.
#[derive(Clone)]
pub struct ForEach {
    pub(crate) items: Items,
}

impl ForEach {
    /// A view for each item, as `content` makes it. An item is kept while its key is in the list and
    /// its value is equal to what it was; one whose value changed is made again.
    pub fn new<T, K, V>(
        items: impl IntoProp<Vec<T>>,
        key: impl Fn(&T) -> K + 'static,
        content: impl Fn(&T) -> V + 'static,
    ) -> Self
    where
        T: Clone + PartialEq + 'static,
        K: IntoItemKey,
        V: IntoView,
    {
        let items = items.into_prop();
        let (key, content) = (Rc::new(key), Rc::new(content));

        Self {
            items: Rc::new(move |environment: &EnvironmentValues| {
                items
                    .get(environment)
                    .into_iter()
                    .map(|item| {
                        let key = key(&item).into_item_key();
                        let content = content.clone();
                        let shown = item.clone();

                        ForEachItem {
                            key,
                            value: Some(Rc::new(item)),
                            equals: same_value::<T>,
                            view: Rc::new(move || content(&shown).into_view()),
                        }
                    })
                    .collect()
            }),
        }
    }

    /// A view for each key, which follows its item: the view is made once and kept while the key is
    /// in the list, and `content` is given a signal of the item that changes with it.
    pub fn signals<T, K, V>(
        items: impl IntoProp<Vec<T>>,
        key: impl Fn(&T) -> K + 'static,
        content: impl Fn(Signal<T>) -> V + 'static,
    ) -> Self
    where
        T: Clone + PartialEq + 'static,
        K: IntoItemKey,
        V: IntoView,
    {
        let items = items.into_prop();
        let (key, content) = (Rc::new(key), Rc::new(content));
        let states: Rc<RefCell<HashMap<ItemKey, State<T>>>> = Rc::default();

        Self {
            items: Rc::new(move |environment: &EnvironmentValues| {
                let list = items.get(environment);
                let mut states = states.borrow_mut();
                let mut kept = HashSet::new();
                let mut made = Vec::new();

                for item in list {
                    let key = key(&item).into_item_key();

                    // Each key has a state that follows its item.
                    let state = match states.get(&key) {
                        Some(state) => {
                            state.set(item.clone());

                            state.clone()
                        }
                        None => {
                            let state = State::new(item.clone());

                            states.insert(key.clone(), state.clone());

                            state
                        }
                    };

                    kept.insert(key.clone());

                    let content = content.clone();

                    made.push(ForEachItem {
                        key,
                        value: None,
                        equals: always,
                        view: Rc::new(move || content(Signal::from(state.clone())).into_view()),
                    });
                }

                states.retain(|key, _| kept.contains(key));

                made
            }),
        }
    }
}

impl IntoView for ForEach {
    fn into_view(self) -> View {
        View::new(Fragment { items: self.items })
    }
}

/// A child of a list that is shown: its key, what it was made of, and the scope that its views made
/// their effects in.
struct Child {
    key: ItemKey,
    value: Option<Rc<dyn Any>>,
    element: ElementId,
    scope: Scope,
    /// Which of the items with this key it is: 0, unless keys repeat.
    occurrence: usize,
}

struct Fragment {
    items: Items,
}

impl ViewNode for Fragment {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let holder = context.tree().insert(FragmentElement);
        let children: Rc<RefCell<Vec<Child>>> = Rc::default();
        let reported = Rc::new(RefCell::new(false));
        let (tree, context) = (context.tree().clone(), context.clone());
        let items = self.items.clone();
        let environment = context.environment().clone();
        let ending = children.clone();

        // Reading the items subscribes this effect; making the views of the items does not.
        effect({
            let children = children.clone();

            move || {
                let list = items(&environment);

                untrack(|| set_items(&tree, &context, holder, &children, &reported, list));
            }
        });

        // What the items made ends with the scope above, effects first.
        on_scope_end(move || {
            let ended: Vec<Child> = ending.borrow_mut().drain(..).collect();

            for child in ended {
                drop(child.scope);
            }
        });

        holder
    }
}

/// Shows exactly `items`, in order. A child whose key and value are the same is kept; one that is
/// not is made, and the children that are no longer there end.
fn set_items(
    tree: &TreeRef,
    context: &LowerContext,
    holder: ElementId,
    shown: &Rc<RefCell<Vec<Child>>>,
    reported: &Rc<RefCell<bool>>,
    items: Vec<ForEachItem>,
) {
    let mut old: Vec<Option<Child>> = shown.borrow_mut().drain(..).map(Some).collect();
    let mut seen: HashSet<ItemKey> = HashSet::new();
    let mut next: Vec<Child> = Vec::with_capacity(items.len());

    for item in &items {
        let first = seen.insert(item.key.clone());

        if !first && !std::mem::replace(&mut *reported.borrow_mut(), true) {
            log_warning(
                "ForEach has duplicate keys; items with a repeated key are rebuilt on every change",
            );
        }

        // The first item with a key can keep the child that had it, if its value is the same.
        let kept = first
            .then(|| {
                old.iter().position(|child| {
                    child.as_ref().is_some_and(|child| {
                        child.key == item.key && child.occurrence == 0 && same(child, item)
                    })
                })
            })
            .flatten();

        match kept.and_then(|index| old[index].take()) {
            Some(child) => next.push(child),
            None => next.push(mount(context, item, if first { 0 } else { 1 })),
        }
    }

    // What is not kept ends: its effects first, then its elements.
    for child in old.into_iter().flatten() {
        drop(child.scope);
        tree.remove(child.element);
    }

    let order: Vec<ElementId> = next.iter().map(|child| child.element).collect();

    for child in &next {
        // New children are put under the holder; kept ones already are.
        tree.attach(holder, child.element);
    }

    tree.set_child_order(holder, &order);
    tree.invalidate_layout(holder);

    *shown.borrow_mut() = next;
}

fn same(child: &Child, item: &ForEachItem) -> bool {
    match (&child.value, &item.value) {
        (None, None) => true,
        (Some(old), Some(new)) => (item.equals)(old.as_ref(), new.as_ref()),
        _ => false,
    }
}

fn mount(context: &LowerContext, item: &ForEachItem, occurrence: usize) -> Child {
    let scope = Scope::new();
    let element = scope.run(|| untrack(|| (item.view)().lower(context)));

    Child {
        key: item.key.clone(),
        value: item.value.clone(),
        element,
        scope,
        occurrence,
    }
}

/// The element of a list: its children are those that a layout around it lays out, and on its own it
/// stacks them in a column.
struct FragmentElement;

impl ElementKind for FragmentElement {
    fn name(&self) -> &'static str {
        "ForEach"
    }

    fn flattened_by_layouts(&self) -> bool {
        true
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let mut size = Size::default();

        for child in layout.layout_children(id) {
            let fitted = layout.size_that_fits(child, proposal);

            size = Size::new(size.width.max(fitted.width), size.height + fitted.height);
        }

        size
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        let mut y = bounds.y;

        for child in layout.layout_children(id) {
            let size = layout.size_that_fits(child, proposal);

            layout.place(child, Point::new(bounds.x, y), proposal);

            y += size.height;
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        for child in layout.paint_order(id) {
            layout.paint(child, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        layout
            .paint_order(id)
            .into_iter()
            .rev()
            .any(|child| layout.hit_test(child, point, path))
    }
}
