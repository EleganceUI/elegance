//! What the elements that a page gives its screen readers say of the nodes of a window's tree (ARIA): their roles,
//! their attributes, and what is said when the focus moves. The elements themselves are made by the page
//! (`accessibility`); this needs no browser, and is tested on every target.

use crate::{AccessNode, AccessRole, AccessSnapshot, AccessibilityInfo, ToggleState};

/// The ARIA role of a node; none for one that is only a box of others, the window, or text, which is read as it is. A
/// group has its role only where it has a name (`named`): a screen reader says "group" for each that it goes into, and
/// one with no name says nothing else.
pub fn aria_role(role: AccessRole, named: bool) -> Option<&'static str> {
    Some(match role {
        AccessRole::None | AccessRole::Window | AccessRole::Label => return None,
        AccessRole::Group | AccessRole::ScrollView if !named => return None,
        AccessRole::Group | AccessRole::ScrollView => "group",
        AccessRole::Heading => "heading",
        AccessRole::Button => "button",
        AccessRole::Link => "link",
        AccessRole::Toggle => "switch",
        AccessRole::Checkbox => "checkbox",
        AccessRole::Slider => "slider",
        AccessRole::Stepper => "spinbutton",
        AccessRole::Progress => "progressbar",
        AccessRole::TextField | AccessRole::TextArea | AccessRole::PasswordField => "textbox",
        AccessRole::Image | AccessRole::Video => "img",
        AccessRole::List => "list",
        AccessRole::ListItem => "listitem",
        AccessRole::ListBox => "listbox",
        AccessRole::ListBoxOption => "option",
        AccessRole::Tab => "tab",
        AccessRole::Menu => "menu",
        AccessRole::MenuItem => "menuitem",
        AccessRole::PopupButton => "button",
        AccessRole::Separator => "separator",
    })
}

/// Whether the node's name is its text, which is read as it is, rather than an `aria-label`, which a screen reader
/// reads only for an element of a role.
pub fn name_is_text(role: AccessRole) -> bool {
    matches!(
        role,
        AccessRole::None | AccessRole::Label | AccessRole::Heading
    )
}

fn number(value: f64) -> String {
    if value.is_finite() {
        format!("{value}")
    } else {
        "0".to_owned()
    }
}

/// The DOM `id` of the element for accessibility node `id`, used by ARIA ID references such as
/// `aria-activedescendant`.
pub fn aria_element_id(id: u64) -> String {
    format!("elg-access-{id}")
}

/// The ARIA attributes of a node, with their values; the name is among them where it is not the element's text.
pub fn aria_attributes(info: &AccessibilityInfo) -> Vec<(&'static str, String)> {
    let mut attributes = Vec::new();
    let mut add = |name: &'static str, value: String| attributes.push((name, value));

    if !name_is_text(info.role) && !info.label.is_empty() {
        add("aria-label", info.label.clone());
    }

    if !info.hint.is_empty() {
        add("aria-description", info.hint.clone());
    }

    if !info.placeholder.is_empty() {
        add("aria-placeholder", info.placeholder.clone());
    }

    if info.disabled {
        add("aria-disabled", "true".to_owned());
    }

    if info.read_only {
        add("aria-readonly", "true".to_owned());
    }

    if let Some(toggled) = info.toggled {
        let state = match toggled {
            ToggleState::Off => "false",
            ToggleState::On => "true",
            ToggleState::Mixed => "mixed",
        };

        add("aria-checked", state.to_owned());
    }

    if let Some(expanded) = info.expanded {
        add("aria-expanded", expanded.to_string());
    }

    if info.selected {
        if info.role == AccessRole::Link {
            add("aria-current", "page".to_owned());
        } else {
            add("aria-selected", "true".to_owned());
        }
    }

    if !info.url.is_empty() {
        add("data-href", info.url.clone());
    }

    if info.multiselectable {
        add("aria-multiselectable", "true".to_owned());
    }

    if let Some(active) = info.active_descendant {
        add("aria-activedescendant", aria_element_id(active));
    }

    if info.role == AccessRole::TextArea {
        add("aria-multiline", "true".to_owned());
    }

    if info.role == AccessRole::PopupButton {
        add("aria-haspopup", "menu".to_owned());
    }

    if let Some(value) = info.numeric {
        add("aria-valuenow", number(value));
    }

    if let Some(minimum) = info.minimum {
        add("aria-valuemin", number(minimum));
    }

    if let Some(maximum) = info.maximum {
        add("aria-valuemax", number(maximum));
    }

    if !info.value.is_empty() && info.numeric.is_some() {
        add("aria-valuetext", info.value.clone());
    }

    attributes
}

/// The text of the element of a node: its name where that is its text, or the value of a text field; a password
/// is not told.
pub fn element_text(info: &AccessibilityInfo) -> &str {
    match info.role {
        role if name_is_text(role) => &info.label,
        AccessRole::TextField | AccessRole::TextArea => &info.value,
        _ => "",
    }
}

/// Whether a node of `role` takes typed text: the window's text field types into it while it has the focus.
pub fn takes_text(role: AccessRole) -> bool {
    matches!(
        role,
        AccessRole::TextField | AccessRole::TextArea | AccessRole::PasswordField
    )
}

/// What the text field of the window is told while it types into the node `info`, which takes text: its name (its
/// placeholder where it has none), and whether it has lines.
pub fn field_attributes(info: &AccessibilityInfo) -> Vec<(&'static str, String)> {
    let name = if info.label.is_empty() {
        &info.placeholder
    } else {
        &info.label
    };
    let multiline = info.role == AccessRole::TextArea;
    let mut attributes = vec![
        ("aria-label", name.clone()),
        ("aria-multiline", multiline.to_string()),
    ];

    if let Some(active) = info.active_descendant {
        attributes.push(("aria-activedescendant", aria_element_id(active)));
    }

    attributes
}

/// What is said when the focus moves to the node `focus` of `tree`: its name, and its value where it has one; none
/// for the window or a node it does not have.
pub fn focus_announcement(tree: &AccessSnapshot) -> Option<String> {
    if tree.focus == AccessSnapshot::ROOT {
        return None;
    }

    let node: &AccessNode = tree.nodes.iter().find(|node| node.id == tree.focus)?;
    let info = &node.info;
    let value = if info.role == AccessRole::PasswordField {
        ""
    } else {
        info.value.as_str()
    };
    let said: Vec<&str> = [info.label.as_str(), value]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect();

    (!said.is_empty()).then(|| said.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_geometry::Rect;

    fn info(role: AccessRole, label: &str) -> AccessibilityInfo {
        AccessibilityInfo {
            role,
            label: label.to_owned(),
            ..AccessibilityInfo::default()
        }
    }

    #[test]
    fn a_control_is_named_by_its_label_and_text_by_its_text() {
        let button = info(AccessRole::Button, "Save");
        let label = info(AccessRole::Label, "Hello");

        assert_eq!(aria_role(button.role, true), Some("button"));
        assert!(aria_attributes(&button).contains(&("aria-label", "Save".to_owned())));
        assert_eq!(element_text(&button), "");
        assert_eq!(element_text(&label), "Hello");
        assert!(
            !aria_attributes(&label)
                .iter()
                .any(|(name, _)| *name == "aria-label")
        );
        assert_eq!(aria_role(AccessRole::Window, true), None);
        assert_eq!(aria_role(label.role, true), None, "text is read as it is");
        assert_eq!(aria_role(AccessRole::Group, false), None);
        assert_eq!(aria_role(AccessRole::Group, true), Some("group"));
    }

    #[test]
    fn the_state_and_the_value_of_a_control_are_told() {
        let toggle = AccessibilityInfo {
            toggled: Some(ToggleState::Mixed),
            disabled: true,
            ..info(AccessRole::Checkbox, "All")
        };
        let slider = AccessibilityInfo {
            numeric: Some(0.5),
            minimum: Some(0.0),
            maximum: Some(f64::NAN),
            value: "50 %".to_owned(),
            ..info(AccessRole::Slider, "Volume")
        };
        let toggle = aria_attributes(&toggle);
        let slider = aria_attributes(&slider);

        assert!(toggle.contains(&("aria-checked", "mixed".to_owned())));
        assert!(toggle.contains(&("aria-disabled", "true".to_owned())));
        assert!(slider.contains(&("aria-valuenow", "0.5".to_owned())));
        assert!(slider.contains(&("aria-valuemax", "0".to_owned())));
        assert!(slider.contains(&("aria-valuetext", "50 %".to_owned())));

        let readonly = AccessibilityInfo {
            read_only: true,
            active_descendant: Some(42),
            ..info(AccessRole::TextField, "Code")
        };
        let readonly_attrs = aria_attributes(&readonly);

        assert!(readonly_attrs.contains(&("aria-readonly", "true".to_owned())));
        assert!(readonly_attrs.contains(&("aria-activedescendant", aria_element_id(42))));
        assert!(
            field_attributes(&readonly).contains(&("aria-activedescendant", aria_element_id(42)))
        );
    }

    #[test]
    fn the_text_field_that_types_is_named_by_the_field_it_types_into() {
        let mut named = info(AccessRole::TextArea, "Notes");
        let mut unnamed = info(AccessRole::TextField, "");

        named.placeholder = "Write here".into();
        unnamed.placeholder = "What needs doing?".into();

        assert!(takes_text(AccessRole::PasswordField));
        assert!(!takes_text(AccessRole::Button));
        assert_eq!(
            field_attributes(&named),
            vec![
                ("aria-label", "Notes".to_string()),
                ("aria-multiline", "true".to_string())
            ]
        );
        assert_eq!(
            field_attributes(&unnamed),
            vec![
                ("aria-label", "What needs doing?".to_string()),
                ("aria-multiline", "false".to_string())
            ]
        );
    }

    #[test]
    fn the_focus_is_said_with_its_name_and_value_but_not_a_password() {
        let node = |id: u64, info: AccessibilityInfo| AccessNode {
            id,
            info,
            bounds: Rect::default(),
            children: Vec::new(),
        };
        let mut tree = AccessSnapshot {
            nodes: vec![
                node(1, info(AccessRole::Window, "App")),
                node(
                    2,
                    AccessibilityInfo {
                        value: "Ada".to_owned(),
                        ..info(AccessRole::TextField, "Name")
                    },
                ),
                node(
                    3,
                    AccessibilityInfo {
                        value: "secret".to_owned(),
                        ..info(AccessRole::PasswordField, "Password")
                    },
                ),
            ],
            focus: 2,
        };

        assert_eq!(focus_announcement(&tree).as_deref(), Some("Name, Ada"));

        tree.focus = 3;

        assert_eq!(focus_announcement(&tree).as_deref(), Some("Password"));

        tree.focus = AccessSnapshot::ROOT;

        assert_eq!(focus_announcement(&tree), None);
    }
}
