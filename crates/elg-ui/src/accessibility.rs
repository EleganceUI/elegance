//! What a screen reader is told: a tree of nodes with a role, a name, a value and what can be done
//! to them, built from the elements of a window, and the modifiers that say what a view is.

use crate::environment::EnvironmentValues;
use crate::event_element::DisabledKey;
use crate::prop::{IntoProp, Prop};
use crate::tree::{ElementId, ElementKind, TreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{ProposedSize, Rect, Size};
use elg_reactive::untrack;
use std::collections::HashMap;
use std::rc::Rc;

/// What a node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccessRole {
    #[default]
    None,
    Window,
    Group,
    Label,
    Heading,
    Button,
    Link,
    /// A switch.
    Toggle,
    Checkbox,
    Slider,
    Stepper,
    Progress,
    TextField,
    /// A text field of several lines.
    TextArea,
    PasswordField,
    Image,
    Video,
    List,
    ListItem,
    /// A stack with rows that can be selected.
    ListBox,
    ListBoxOption,
    ScrollView,
    Tab,
    Menu,
    MenuItem,
    /// A button that opens a menu.
    PopupButton,
    Separator,
}

/// The state of a toggle or a check box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleState {
    Off,
    On,
    Mixed,
}

/// What a node is to a screen reader.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AccessibilityInfo {
    pub role: AccessRole,
    /// Its name.
    pub label: String,
    /// What a text field holds, or a slider as text.
    pub value: String,
    pub hint: String,
    pub placeholder: String,
    /// It and everything inside are left out.
    pub hidden: bool,
    /// What is inside gives it its label, and is not there itself.
    pub combine: bool,
    pub disabled: bool,
    pub toggled: Option<ToggleState>,
    pub expanded: Option<bool>,
    pub selected: bool,
    pub multiselectable: bool,
    pub numeric: Option<f64>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub step: Option<f64>,
    /// The actions it takes, which its element does.
    pub can_click: bool,
    pub can_focus: bool,
    pub can_adjust: bool,
    pub can_set_value: bool,
}

/// What a screen reader asks of a node.
#[derive(Debug, Clone, PartialEq)]
pub enum AccessibilityActionKind {
    Click,
    Focus,
    Increment,
    Decrement,
    SetValue,
    SetNumeric,
    ScrollIntoView,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AccessibilityAction {
    pub kind: AccessibilityActionKind,
    pub text: String,
    pub number: f64,
}

impl AccessibilityAction {
    pub fn new(kind: AccessibilityActionKind) -> Self {
        Self {
            kind,
            text: String::new(),
            number: 0.0,
        }
    }
}

/// A node of the tree: an element, or the window.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessNode {
    /// The same for as long as the element lives, and no other element of the process has it.
    pub id: u64,
    pub info: AccessibilityInfo,
    /// Where it is in the window, in points.
    pub bounds: Rect,
    pub children: Vec<u64>,
}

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
    pub const ROOT: u64 = 1;
}

/// A number that names an element for as long as it lives: the window is 1, and elements are
/// told apart from it.
pub fn access_id(element: ElementId) -> u64 {
    element.number() + 2
}

/// The element a number names, if it was one.
pub fn element_of_access_id(id: u64, tree: &TreeRef, root: ElementId) -> Option<ElementId> {
    fn find(tree: &TreeRef, at: ElementId, id: u64) -> Option<ElementId> {
        if access_id(at) == id {
            return Some(at);
        }

        tree.children(at)
            .into_iter()
            .find_map(|child| find(tree, child, id))
    }

    find(tree, root, id)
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
    pub(crate) hidden: bool,
    combine: bool,
    action: Option<Rc<dyn Fn()>>,
    action_disabled: bool,
    toggled: Option<Rc<dyn Fn() -> Option<ToggleState>>>,
    selected: Option<Rc<dyn Fn() -> bool>>,
}

impl AccessibilitySpec {
    /// Where the view is: what its settings read comes from the environment there.
    pub fn in_environment(mut self, environment: EnvironmentValues) -> Self {
        self.environment = Some(environment);

        self
    }

    pub(crate) fn resolve(&self) -> ResolvedSpec {
        let environment = self.environment.clone().unwrap_or_default();
        let read = |prop: &Option<Prop<String>>| {
            prop.as_ref().map(|prop| untrack(|| prop.get(&environment)))
        };

        ResolvedSpec {
            label: read(&self.label),
            value: read(&self.value),
            hint: read(&self.hint),
            role: self.role,
            hidden: self.hidden.unwrap_or(false),
            combine: self.combine,
            action: self.action.clone(),
            action_disabled: untrack(|| environment.get::<DisabledKey>()),
            toggled: self.toggled.clone(),
            selected: self.selected.clone(),
        }
    }
}

/// What the tree knows of one element.
pub(crate) struct Access {
    pub info: AccessibilityInfo,
    pub spec: Option<ResolvedSpec>,
    pub children: Vec<ElementId>,
    pub frame: Rect,
}

/// Settings on their way down to the element they describe: the outermost wins.
#[derive(Default)]
struct Pending {
    label: Option<String>,
    value: Option<String>,
    hint: Option<String>,
    role: Option<AccessRole>,
    combine: bool,
    action: Option<Rc<dyn Fn()>>,
    action_disabled: bool,
    toggled: Option<Rc<dyn Fn() -> Option<ToggleState>>>,
    selected: Option<Rc<dyn Fn() -> bool>>,
}

impl Pending {
    fn any(&self) -> bool {
        self.label.is_some()
            || self.value.is_some()
            || self.hint.is_some()
            || self.role.is_some()
            || self.combine
            || self.action.is_some()
            || self.toggled.is_some()
            || self.selected.is_some()
    }

    fn absorb(&mut self, spec: &ResolvedSpec) {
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
    }

    fn apply(&self, info: &mut AccessibilityInfo) {
        if let Some(role) = self.role {
            info.role = role;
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
            info.toggled = untrack(|| toggled());
        }

        if let Some(selected) = &self.selected {
            info.selected = untrack(|| selected());
        }
    }
}

struct Builder<'a> {
    tree: &'a TreeRef,
    out: AccessTree,
}

impl Builder<'_> {
    fn visit(&mut self, element: ElementId, children_out: &mut Vec<u64>, mut pending: Pending) {
        let Some(access) = self.tree.access_of(element) else {
            return;
        };

        if let Some(spec) = &access.spec {
            if spec.hidden {
                return;
            }

            // Its settings are for the element inside, such as the button of a toggle.
            pending.absorb(spec);
        }

        if access.info.hidden {
            return;
        }

        if access.info.role != AccessRole::None {
            self.add(element, access, children_out, &pending);

            return;
        }

        // Transparent. Settings waiting for an element go to an only child; around several
        // children they make a group.
        let count = access.children.len();

        if pending.any() && count != 1 {
            let mut info = access.info.clone();

            info.role = AccessRole::Group;

            let access = Access { info, ..access };

            self.add(element, access, children_out, &pending);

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
            );
        }
    }

    fn add(
        &mut self,
        element: ElementId,
        access: Access,
        children_out: &mut Vec<u64>,
        pending: &Pending,
    ) {
        let mut info = access.info;

        pending.apply(&mut info);

        let mut node = AccessNode {
            id: access_id(element),
            info: AccessibilityInfo::default(),
            bounds: access.frame,
            children: Vec::new(),
        };

        if info.combine {
            // What is inside gives the name, and is not exposed itself.
            if info.label.is_empty() {
                info.label = self.text_of(element);
            }
        } else {
            for child in access.children {
                self.visit(child, &mut node.children, Pending::default());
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

    builder.visit(root, &mut children, Pending::default());

    window.children = children;
    builder.out.nodes[0] = window;

    for node in &mut builder.out.nodes {
        valid_text(&mut node.info.label);
        valid_text(&mut node.info.value);
        valid_text(&mut node.info.hint);
        valid_text(&mut node.info.placeholder);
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

    fn layout_priority(&mut self, layout: &mut crate::layout::Layout<'_>, id: ElementId) -> f32 {
        layout
            .children(id)
            .first()
            .map_or(0.0, |content| layout.layout_priority(*content))
    }

    fn z_index(&mut self, layout: &mut crate::layout::Layout<'_>, id: ElementId) -> f32 {
        layout
            .children(id)
            .first()
            .map_or(0.0, |content| layout.z_index(*content))
    }

    fn is_spacer(&mut self, layout: &mut crate::layout::Layout<'_>, id: ElementId) -> bool {
        layout
            .children(id)
            .first()
            .is_some_and(|content| layout.is_spacer(*content))
    }

    fn paint(
        &mut self,
        layout: &mut crate::layout::Layout<'_>,
        id: ElementId,
        list: &mut crate::paint::DisplayList,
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
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(AccessibilityElement {
            spec: self
                .spec
                .clone()
                .in_environment(context.environment().clone()),
        });
        let content = self.content.lower(context);

        context.tree().attach(id, content);

        id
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
    fn accessibility_role(self, role: AccessRole) -> View {
        with_accessibility(
            self.into_view(),
            AccessibilitySpec {
                role: Some(role),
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
    fn accessibility_action(self, action: impl Fn() + 'static) -> View {
        with_accessibility(
            self.into_view(),
            AccessibilitySpec {
                action: Some(Rc::new(action)),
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
    focus: &crate::focus::FocusManager,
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

    match action.kind {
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
                return false;
            }

            if let Some(custom) = &known.action {
                custom();

                return true;
            }

            elements.accessibility_action(element, action)
        }
        _ => elements.accessibility_action(element, action),
    }
}
