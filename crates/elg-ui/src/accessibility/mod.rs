//! What a screen reader is told: a tree of nodes with a role, a name, a value and what can be done
//! to them, built from the elements of a window, and the modifiers that say what a view is.

pub(crate) mod inspect;

use crate::environment::EnvironmentValues;
use crate::environment::prop::{IntoProp, Prop};
use crate::events::callback;
use crate::events::event_element::DisabledKey;
use crate::tree::{ElementId, ElementKind, TreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{ProposedSize, Rect, Size};
use elg_reactive::untrack;
use std::collections::HashMap;
use std::rc::Rc;

pub use elg_platform::{
    AccessNode, AccessRole, AccessSnapshot, AccessibilityAction, AccessibilityActionKind,
    AccessibilityInfo, LiveRegion, ToggleState,
};

/// What can be done for a node besides what its element does.
pub struct AccessTarget {
    /// What a click does where the view has an action of its own.
    pub action: Option<Rc<dyn Fn()>>,
    /// A click does nothing: a disabled control, or an action of a disabled view.
    pub disabled: bool,
}

/// The tree for one window, as it was when it was built.
pub struct AccessTree {
    /// The window first, then the rest, each after what is inside it.
    pub nodes: Vec<AccessNode>,
    /// The node with focus, or the window.
    pub focus: u64,
    /// One for each node that was added; valid until the tree is built again.
    pub targets: HashMap<u64, AccessTarget>,
}

impl AccessTree {
    /// The node of the window.
    pub const ROOT: u64 = AccessSnapshot::ROOT;

    /// What the platform is given: the nodes and the focus.
    pub fn snapshot(&self) -> AccessSnapshot {
        AccessSnapshot {
            nodes: self.nodes.clone(),
            focus: self.focus,
        }
    }
}

/// A number that names an element for as long as it lives: the window is 1, and elements are
/// told apart from it.
pub fn access_id(element: ElementId) -> u64 {
    element.number() + 2
}

/// The element a number names, if it is live and within `root`'s subtree.
pub fn element_of_access_id(id: u64, tree: &TreeRef, root: ElementId) -> Option<ElementId> {
    let number = id.checked_sub(2)?;
    let candidate = ElementId::from_number(number);

    if !tree.contains(candidate) {
        return None;
    }

    let mut at = Some(candidate);

    while let Some(current) = at {
        if current == root {
            return Some(candidate);
        }

        at = tree.parent(current);
    }

    None
}

/// Tells what a view is to a screen reader.
pub type Describe = Rc<dyn Fn(&mut AccessibilityInfo)>;

/// Does what a screen reader asked: the work, which runs outside the borrow of the tree.
pub type Perform = Rc<dyn Fn(&AccessibilityAction) -> Option<Box<dyn FnOnce()>>>;

/// What the `accessibility_*` modifiers set.
#[derive(Clone, Default)]
pub struct AccessibilitySpec {
    pub label: Option<Prop<String>>,
    pub value: Option<Prop<String>>,
    pub hint: Option<Prop<String>>,
    pub role: Option<AccessRole>,
    pub live: Option<Prop<LiveRegion>>,
    pub hidden: Option<bool>,
    pub combine: bool,
    /// What a click does, for a custom control.
    pub action: Option<Rc<dyn Fn()>>,
    pub toggled: Option<Rc<dyn Fn() -> Option<ToggleState>>>,
    pub selected: Option<Rc<dyn Fn() -> bool>>,
    /// For a view made of others that is one thing to a screen reader: what it is, and what it
    /// does about what is asked of it.
    pub describe: Option<Describe>,
    pub perform: Option<Perform>,
    pub(crate) environment: Option<EnvironmentValues>,
}

/// The settings with what reads the environment read: their values now.
pub(crate) struct ResolvedSpec {
    label: Option<String>,
    value: Option<String>,
    hint: Option<String>,
    role: Option<AccessRole>,
    live: Option<LiveRegion>,
    pub(crate) hidden: bool,
    combine: bool,
    action: Option<Rc<dyn Fn()>>,
    action_disabled: bool,
    toggled: Option<Rc<dyn Fn() -> Option<ToggleState>>>,
    selected: Option<Rc<dyn Fn() -> bool>>,
    describe: Option<Describe>,
}

#[crate::dot_helpers]
impl AccessibilitySpec {
    /// Where the view is: what its settings read comes from the environment there.
    pub fn in_environment(mut self, environment: EnvironmentValues) -> Self {
        self.environment = Some(environment);

        self
    }

    pub(crate) fn resolve(&self) -> ResolvedSpec {
        let environment = self.environment.clone().unwrap_or_default();
        let read = |prop: &Option<Prop<String>>| {
            prop.as_ref().and_then(|prop| {
                let mut value = None;

                elg_core::run_app_code(elg_core::AppCode::Body, || {
                    value = Some(untrack(|| prop.get(&environment)));
                });

                value
            })
        };
        let live = self.live.as_ref().and_then(|prop| {
            let mut value = None;

            elg_core::run_app_code(elg_core::AppCode::Body, || {
                value = Some(untrack(|| prop.get(&environment)));
            });

            value
        });
        let mut action_disabled = false;

        elg_core::run_app_code(elg_core::AppCode::Body, || {
            action_disabled = untrack(|| environment.get::<DisabledKey>());
        });

        ResolvedSpec {
            label: read(&self.label),
            value: read(&self.value),
            hint: read(&self.hint),
            role: self.role,
            live,
            hidden: self.hidden.unwrap_or(false),
            combine: self.combine,
            action: self.action.clone(),
            action_disabled,
            toggled: self.toggled.clone(),
            selected: self.selected.clone(),
            describe: self.describe.clone(),
        }
    }
}

/// Snapshot taken inside `Tree::borrow()` before resolving app `Prop` closures outside the borrow.
pub(crate) struct RawAccess {
    pub info: AccessibilityInfo,
    pub spec: Option<AccessibilitySpec>,
    pub children: Vec<ElementId>,
    pub frame: Rect,
    pub content_offset: elg_geometry::Point,
}

/// What the tree knows of one element.
pub(crate) struct Access {
    pub info: AccessibilityInfo,
    pub spec: Option<ResolvedSpec>,
    pub children: Vec<ElementId>,
    pub frame: Rect,
    pub content_offset: elg_geometry::Point,
}

/// Settings on their way down to the element they describe: the outermost wins.
#[derive(Default)]
struct Pending {
    label: Option<String>,
    value: Option<String>,
    hint: Option<String>,
    role: Option<AccessRole>,
    live: Option<LiveRegion>,
    combine: bool,
    action: Option<Rc<dyn Fn()>>,
    action_disabled: bool,
    toggled: Option<Rc<dyn Fn() -> Option<ToggleState>>>,
    selected: Option<Rc<dyn Fn() -> bool>>,
    describe: Option<Describe>,
}

impl Pending {
    fn any(&self) -> bool {
        self.label.is_some()
            || self.value.is_some()
            || self.hint.is_some()
            || self.role.is_some()
            || self.live.is_some()
            || self.combine
            || self.action.is_some()
            || self.toggled.is_some()
            || self.selected.is_some()
            || self.describe.is_some()
    }

    fn absorb(&mut self, spec: &ResolvedSpec, already_described: bool) {
        fn first(own: &mut Option<String>, theirs: &Option<String>) {
            if own.is_none() {
                *own = theirs.clone();
            }
        }

        first(&mut self.label, &spec.label);
        first(&mut self.value, &spec.value);
        first(&mut self.hint, &spec.hint);

        if self.role.is_none() {
            self.role = spec.role;
        }

        if self.live.is_none() {
            self.live = spec.live;
        }

        self.combine |= spec.combine;

        if self.action.is_none() && spec.action.is_some() {
            self.action = spec.action.clone();
            self.action_disabled = spec.action_disabled;
        }

        if self.toggled.is_none() {
            self.toggled = spec.toggled.clone();
        }

        if self.selected.is_none() {
            self.selected = spec.selected.clone();
        }

        if !already_described && self.describe.is_none() {
            self.describe = spec.describe.clone();
        }
    }

    fn apply(&self, info: &mut AccessibilityInfo) {
        // Run inherited `describe` first so outer modifiers (`.accessibility_role`, `.accessibility_label`, ...)
        // always take precedence over the described control's defaults.
        if let Some(describe) = &self.describe {
            elg_core::run_app_code(elg_core::AppCode::Body, || describe(info));
        }

        if let Some(role) = self.role {
            info.role = role;
        }

        if let Some(live) = self.live {
            info.live = Some(live);
        }

        if let Some(label) = &self.label {
            info.label = label.clone();
        }

        if let Some(value) = &self.value {
            info.value = value.clone();
        }

        if let Some(hint) = &self.hint {
            info.hint = hint.clone();
        }

        info.combine |= self.combine;

        if self.action.is_some() {
            info.can_click = true;
        }

        if let Some(toggled) = &self.toggled {
            elg_core::run_app_code(elg_core::AppCode::Body, || {
                info.toggled = untrack(|| toggled());
            });
        }

        if let Some(selected) = &self.selected {
            elg_core::run_app_code(elg_core::AppCode::Body, || {
                info.selected = untrack(|| selected());
            });
        }
    }
}

struct Builder<'a> {
    tree: &'a TreeRef,
    out: AccessTree,
}

impl Builder<'_> {
    fn visit(
        &mut self,
        element: ElementId,
        children_out: &mut Vec<u64>,
        mut pending: Pending,
        shift: elg_geometry::Point,
    ) {
        let Some(access) = self.tree.access_of(element) else {
            return;
        };

        if let Some(spec) = &access.spec {
            if spec.hidden {
                return;
            }

            // `AccessibilityElement::accessibility` already ran `spec.describe` on `access.info`
            // if this element stops the walk; only absorb `describe` when passing through.
            let already_described = access.info.role != AccessRole::None;

            pending.absorb(spec, already_described);
        }

        if access.info.hidden {
            return;
        }

        let child_shift = elg_geometry::Point::new(
            shift.x + access.content_offset.x,
            shift.y + access.content_offset.y,
        );

        if access.info.role != AccessRole::None {
            self.add(element, access, children_out, &pending, shift, child_shift);

            return;
        }

        // Transparent. Settings waiting for an element go to an only child; around several
        // children they make a group.
        let count = access.children.len();

        if pending.any() && count != 1 {
            let mut info = access.info.clone();

            info.role = AccessRole::Group;

            let access = Access { info, ..access };

            self.add(element, access, children_out, &pending, shift, child_shift);

            return;
        }

        let children = access.children;

        for child in children {
            self.visit(
                child,
                children_out,
                if count == 1 {
                    std::mem::take(&mut pending)
                } else {
                    Pending::default()
                },
                child_shift,
            );
        }
    }

    fn add(
        &mut self,
        element: ElementId,
        access: Access,
        children_out: &mut Vec<u64>,
        pending: &Pending,
        shift: elg_geometry::Point,
        child_shift: elg_geometry::Point,
    ) {
        let mut info = access.info;

        pending.apply(&mut info);

        let mut node = AccessNode {
            id: access_id(element),
            info: AccessibilityInfo::default(),
            // Where it is drawn: what scrolls or is offset is not where it was laid out.
            bounds: access.frame.translated(shift.x, shift.y),
            children: Vec::new(),
        };

        if info.combine {
            // What is inside gives the name, and is not exposed itself.
            if info.label.is_empty() {
                info.label = self.text_of(element);
            }
        } else {
            let from = self.out.nodes.len();

            for child in access.children {
                self.visit(child, &mut node.children, Pending::default(), child_shift);
            }

            if info.covers {
                self.keep_what_acts(&mut node.children, from);
            }
        }

        let disabled = pending.action_disabled || info.disabled;

        node.info = info;

        self.out.targets.insert(
            node.id,
            AccessTarget {
                action: pending.action.clone(),
                disabled,
            },
        );
        children_out.push(node.id);
        self.out.nodes.push(node);
    }

    /// Leaves out those of `children`, whose nodes and the ones inside them are the nodes since `from`, in
    /// which there is nothing that can be acted on.
    fn keep_what_acts(&mut self, children: &mut Vec<u64>, from: usize) {
        let mut one: Vec<AccessNode> = Vec::new();

        for node in self.out.nodes.split_off(from) {
            let id = node.id;

            one.push(node);

            // What is inside a node is before it.
            if !children.contains(&id) {
                continue;
            }

            let whole = std::mem::take(&mut one);

            if whole
                .iter()
                .any(|node| node.info.can_click || node.info.can_focus)
            {
                self.out.nodes.extend(whole);
            } else {
                children.retain(|child| *child != id);

                for node in whole {
                    self.out.targets.remove(&node.id);
                }
            }
        }
    }

    /// The names of what is inside, in order, joined by spaces.
    fn text_of(&self, element: ElementId) -> String {
        let mut text = String::new();

        fn gather(tree: &TreeRef, element: ElementId, text: &mut String) {
            let Some(access) = tree.access_of(element) else {
                return;
            };
            let join = |text: &mut String, label: &str| {
                if !text.is_empty() && !label.is_empty() {
                    text.push(' ');
                }

                text.push_str(label);
            };

            if let Some(spec) = &access.spec {
                if spec.hidden {
                    return;
                }

                if let Some(label) = &spec.label {
                    join(text, label);

                    return;
                }
            }

            if access.info.hidden {
                return;
            }

            if access.info.role == AccessRole::Label && !access.info.label.is_empty() {
                join(text, &access.info.label);

                return;
            }

            for child in access.children {
                gather(tree, child, text);
            }
        }

        if let Some(access) = self.tree.access_of(element) {
            for child in access.children {
                gather(self.tree, child, &mut text);
            }
        }

        text
    }
}

fn valid_text(text: &mut String) {
    // Text that is not valid UTF-8 was already made valid where it came in.
    if text.contains('\0') {
        *text = text.replace('\0', "\u{fffd}");
    }
}

/// The tree of the window: the window with `title` and `size`, and what is in `root`, with
/// `focused`, the element with focus, as the node that has it or the nearest around it.
pub fn build_accessibility_tree(
    tree: &TreeRef,
    root: ElementId,
    title: &str,
    size: Size,
    focused: Option<ElementId>,
) -> AccessTree {
    let mut builder = Builder {
        tree,
        out: AccessTree {
            nodes: Vec::new(),
            focus: AccessTree::ROOT,
            targets: HashMap::new(),
        },
    };
    let mut window = AccessNode {
        id: AccessTree::ROOT,
        info: AccessibilityInfo {
            role: AccessRole::Window,
            label: title.to_owned(),
            ..AccessibilityInfo::default()
        },
        bounds: Rect::new(0.0, 0.0, size.width, size.height),
        children: Vec::new(),
    };

    builder.out.nodes.push(window.clone());

    let mut children = Vec::new();

    builder.visit(
        root,
        &mut children,
        Pending::default(),
        elg_geometry::Point::default(),
    );

    window.children = children;
    builder.out.nodes[0] = window;

    for node in &mut builder.out.nodes {
        valid_text(&mut node.info.label);
        valid_text(&mut node.info.value);
        valid_text(&mut node.info.hint);
        valid_text(&mut node.info.placeholder);
        valid_text(&mut node.info.url);

        if let Some(active) = node.info.active_descendant
            && !builder.out.targets.contains_key(&active)
        {
            node.info.active_descendant = None;
        }
    }

    // Focus: the node of the focused element, or of the nearest one around it that has one.
    let mut at = focused;

    while let Some(element) = at {
        if builder.out.targets.contains_key(&access_id(element)) {
            builder.out.focus = access_id(element);

            break;
        }

        at = tree.parent(element);
    }

    builder.out
}

/// An element that holds settings and is otherwise transparent.
struct AccessibilityElement {
    spec: AccessibilitySpec,
}

impl ElementKind for AccessibilityElement {
    fn name(&self) -> &'static str {
        "Accessibility"
    }

    fn flows_in_text(&self) -> bool {
        true
    }

    fn accessibility_spec(&self) -> Option<&AccessibilitySpec> {
        Some(&self.spec)
    }

    fn accessibility(&self, info: &mut AccessibilityInfo) {
        if let Some(describe) = &self.spec.describe {
            describe(info);
        }
    }

    fn accessibility_action(&mut self, action: &AccessibilityAction) -> Option<Box<dyn FnOnce()>> {
        self.spec
            .perform
            .as_ref()
            .and_then(|perform| perform(action))
    }

    fn measure(
        &mut self,
        layout: &mut crate::layout::Layout<'_>,
        id: ElementId,
        proposal: ProposedSize,
    ) -> Size {
        layout
            .children(id)
            .first()
            .map_or(Size::default(), |content| {
                layout.size_that_fits(*content, proposal)
            })
    }

    fn arrange(
        &mut self,
        layout: &mut crate::layout::Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(content) = layout.children(id).first().copied() {
            layout.place(
                content,
                elg_geometry::Point::new(bounds.x, bounds.y),
                proposal,
            );
        }
    }

    fn wrapped_child(
        &self,
        layout: &crate::layout::Layout<'_>,
        id: ElementId,
    ) -> Option<ElementId> {
        layout.children(id).first().copied()
    }

    fn paint(
        &mut self,
        layout: &mut crate::layout::Layout<'_>,
        id: ElementId,
        list: &mut crate::graphics::paint::DisplayList,
    ) {
        if let Some(content) = layout.children(id).first().copied() {
            layout.paint(content, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut crate::layout::Layout<'_>,
        id: ElementId,
        point: elg_geometry::Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        layout
            .children(id)
            .first()
            .copied()
            .is_some_and(|content| layout.hit_test(content, point, path))
    }
}

struct AccessibilityNode {
    content: View,
    spec: AccessibilitySpec,
}

impl ViewNode for AccessibilityNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(AccessibilityElement {
            spec: self
                .spec
                .clone()
                .in_environment(context.environment().clone()),
        });

        crate::view::update::watch_owned_children(context, id);

        let content = self.content.lower_owned(context);

        context.tree().attach(id, content);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<AccessibilityNode>())
        else {
            return false;
        };

        let spec = self
            .spec
            .clone()
            .in_environment(context.environment().clone());
        let updated = context
            .tree()
            .update_kind::<AccessibilityElement>(id, |element| {
                element.spec = spec;

                crate::tree::Change::None
            })
            .is_some();

        updated && crate::view::update::update_only_child(&self.content, &old.content, id, context)
    }
}

/// Puts settings around an element that was made, and returns the element that holds them.
pub(crate) fn wrap_element(
    context: &LowerContext,
    element: ElementId,
    spec: AccessibilitySpec,
) -> ElementId {
    let id = context.tree().insert(AccessibilityElement {
        spec: spec.in_environment(context.environment().clone()),
    });

    context.tree().attach(id, element);

    id
}

/// Puts settings around `content`.
pub(crate) fn with_accessibility(content: View, spec: AccessibilitySpec) -> View {
    View::new(AccessibilityNode { content, spec })
}

/// What a view is to a screen reader.
#[doc(alias = "a11y")]
#[doc(alias = "aria")]
#[doc(alias = "live_region")]
#[doc(alias = "accessibility_live_region")]
#[crate::dot_helpers]
pub trait AccessibilityExt: IntoView + Sized {
    /// The name of the view, instead of what its text says.
    fn accessibility_label(self, label: impl IntoProp<String>) -> View {
        with_accessibility(
            self.into_view(),
            AccessibilitySpec {
                label: Some(label.into_prop()),
                ..AccessibilitySpec::default()
            },
        )
    }

    /// What the view holds, such as a number as text.
    fn accessibility_value(self, value: impl IntoProp<String>) -> View {
        with_accessibility(
            self.into_view(),
            AccessibilitySpec {
                value: Some(value.into_prop()),
                ..AccessibilitySpec::default()
            },
        )
    }

    /// What using the view does, where its name does not say.
    fn accessibility_hint(self, hint: impl IntoProp<String>) -> View {
        with_accessibility(
            self.into_view(),
            AccessibilitySpec {
                hint: Some(hint.into_prop()),
                ..AccessibilitySpec::default()
            },
        )
    }

    /// Leaves the view, and what is inside it, out: it only decorates.
    fn accessibility_hidden(self, hidden: bool) -> View {
        with_accessibility(
            self.into_view(),
            AccessibilitySpec {
                hidden: Some(hidden),
                ..AccessibilitySpec::default()
            },
        )
    }

    /// What the view is.
    fn accessibility_role(self, role: impl Into<AccessRole>) -> View {
        with_accessibility(
            self.into_view(),
            AccessibilitySpec {
                role: Some(role.into()),
                ..AccessibilitySpec::default()
            },
        )
    }

    /// Marks the view as a live region so screen readers announce changes without moving focus.
    fn accessibility_live_region(self, live: impl IntoProp<LiveRegion>) -> View {
        with_accessibility(
            self.into_view(),
            AccessibilitySpec {
                live: Some(live.into_prop()),
                ..AccessibilitySpec::default()
            },
        )
    }

    /// The view and what is inside it are one thing, named by the text inside.
    fn accessibility_element(self) -> View {
        with_accessibility(
            self.into_view(),
            AccessibilitySpec {
                combine: true,
                ..AccessibilitySpec::default()
            },
        )
    }

    /// What a click on the view does, for a view that is a control of its own making.
    fn accessibility_action(self, action: impl FnMut() + 'static) -> View {
        with_accessibility(
            self.into_view(),
            AccessibilitySpec {
                action: Some(callback::action(action)),
                ..AccessibilitySpec::default()
            },
        )
    }
}

impl<V: IntoView> AccessibilityExt for V {}

/// Does what a screen reader asked of a node of `tree`, which was built from the elements under
/// `root`. A node whose element is gone does nothing, and a click does nothing to a disabled one.
/// Returns whether anything was done.
pub fn perform_access_request(
    elements: &TreeRef,
    root: ElementId,
    focus: &crate::events::focus::FocusManager,
    tree: &AccessTree,
    target: u64,
    action: &AccessibilityAction,
) -> bool {
    let Some(known) = tree.targets.get(&target) else {
        return false;
    };
    let Some(element) = element_of_access_id(target, elements, root) else {
        return false;
    };

    let _defer = elg_reactive::DeferEffects::new();
    let _dispatch = elements.begin_dispatch();
    let mut acted = false;

    elg_core::run_app_code(elg_core::AppCode::EventHandler, || {
        acted = match action.kind {
            AccessibilityActionKind::Focus => {
                // Only what can take focus does.
                if elements
                    .event_target(element)
                    .is_some_and(|handler| handler.focusable())
                {
                    focus.focus(Some(element), true, false)
                } else {
                    false
                }
            }
            AccessibilityActionKind::ScrollIntoView => elements.reveal(element),
            AccessibilityActionKind::Click => {
                if known.disabled {
                    false
                } else if let Some(custom) = &known.action {
                    custom();

                    true
                } else {
                    elements.accessibility_action(element, action)
                }
            }
            _ => elements.accessibility_action(element, action),
        };
    });

    acted
}
