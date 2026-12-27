//! What a screen reader is told of a window, and what it asks: a tree of nodes with a role, a name, a
//! value, a state and the actions they take. The views make the tree; the platform gives it to the
//! screen readers.

use elg_geometry::Rect;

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

/// How changes to a node or its descendants are announced by a screen reader without moving focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiveRegion {
    /// Changes are not announced automatically.
    #[default]
    Off,
    /// Changes are announced when the screen reader is idle.
    Polite,
    /// Changes are announced immediately, interrupting current speech.
    Assertive,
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
    /// Destination URL for links, when known.
    pub url: String,
    /// It and everything inside are left out.
    pub hidden: bool,
    /// What is inside gives it its label, and is not there itself.
    pub combine: bool,
    /// Its label says what is inside as well, of which only what can be acted on is there itself.
    pub covers: bool,
    pub disabled: bool,
    pub read_only: bool,
    pub toggled: Option<ToggleState>,
    pub expanded: Option<bool>,
    pub selected: bool,
    pub multiselectable: bool,
    /// The node id of the active descendant (for example, the active row of a list driven by a text field).
    pub active_descendant: Option<u64>,
    pub numeric: Option<f64>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub step: Option<f64>,
    /// Live-region politeness when explicitly set on this node; `None` inherits from ancestors.
    pub live: Option<LiveRegion>,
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

/// The tree of a window as it is given to the platform: the nodes, the window first and each after
/// what is inside it, and the node with focus.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessSnapshot {
    pub nodes: Vec<AccessNode>,
    pub focus: u64,
}

impl AccessSnapshot {
    /// The node of the window.
    pub const ROOT: u64 = 1;
}
