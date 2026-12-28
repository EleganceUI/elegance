//! The modifiers of what a view is to a screen reader.

use crate::accessibility::{AccessibilitySpec, described};
use crate::events::callback;
use crate::ext::ModifierFn;
use crate::{AccessRole, IntoProp, LiveRegion};

/// What a view is to a screen reader.
#[crate::modifier_family(add_accessibility)]
pub trait AccessibilityExt<Out = Self>: Sized {
    /// Takes one modifier: the only method that an implementation by hand has. The others are made of it.
    fn add_accessibility(self, modifier: impl ModifierFn) -> Out;

    /// The name of the view, instead of what its text says.
    fn accessibility_label(self, label: impl IntoProp<String>) -> Out {
        self.add_accessibility(described(AccessibilitySpec {
            label: Some(label.into_prop()),
            ..AccessibilitySpec::default()
        }))
    }

    /// What the view holds, such as a number as text.
    fn accessibility_value(self, value: impl IntoProp<String>) -> Out {
        self.add_accessibility(described(AccessibilitySpec {
            value: Some(value.into_prop()),
            ..AccessibilitySpec::default()
        }))
    }

    /// What using the view does, where its name does not say.
    fn accessibility_hint(self, hint: impl IntoProp<String>) -> Out {
        self.add_accessibility(described(AccessibilitySpec {
            hint: Some(hint.into_prop()),
            ..AccessibilitySpec::default()
        }))
    }

    /// Leaves the view, and what is inside it, out: it only decorates.
    fn accessibility_hidden(self, hidden: bool) -> Out {
        self.add_accessibility(described(AccessibilitySpec {
            hidden: Some(hidden),
            ..AccessibilitySpec::default()
        }))
    }

    /// What the view is.
    fn accessibility_role(self, role: impl Into<AccessRole>) -> Out {
        self.add_accessibility(described(AccessibilitySpec {
            role: Some(role.into()),
            ..AccessibilitySpec::default()
        }))
    }

    /// Marks the view as a live region so screen readers announce changes without moving focus.
    fn accessibility_live_region(self, live: impl IntoProp<LiveRegion>) -> Out {
        self.add_accessibility(described(AccessibilitySpec {
            live: Some(live.into_prop()),
            ..AccessibilitySpec::default()
        }))
    }

    /// The view and what is inside it are one thing, named by the text inside.
    fn accessibility_element(self) -> Out {
        self.add_accessibility(described(AccessibilitySpec {
            combine: true,
            ..AccessibilitySpec::default()
        }))
    }

    /// What a click on the view does, for a view that is a control of its own making.
    fn accessibility_action(self, action: impl FnMut() + 'static) -> Out {
        self.add_accessibility(described(AccessibilitySpec {
            action: Some(callback::action(action)),
            ..AccessibilitySpec::default()
        }))
    }
}
