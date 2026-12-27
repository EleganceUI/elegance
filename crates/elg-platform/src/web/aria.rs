//! What the elements that a page gives its screen readers say of the nodes of a window's tree (ARIA): their roles,
//! their attributes, and what is said when the focus moves. The elements themselves are made by the page
//! (`accessibility`); this needs no browser, and is tested on every target.

use crate::{AccessNode, AccessRole, AccessSnapshot, AccessibilityInfo, LiveRegion, ToggleState};
use std::collections::{HashMap, HashSet};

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

    if let Some(live) = info.live {
        let mode = match live {
            LiveRegion::Off => "off",
            LiveRegion::Polite => "polite",
            LiveRegion::Assertive => "assertive",
        };

        add("aria-live", mode.to_owned());

        if live != LiveRegion::Off {
            add("aria-atomic", "true".to_owned());
        }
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

fn announced_text(info: &AccessibilityInfo) -> Option<String> {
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

/// What is said when the focus moves to the node `focus` of `tree`: its name, and its value where it has one; none
/// for the window or a node it does not have.
pub fn focus_announcement(tree: &AccessSnapshot) -> Option<String> {
    if tree.focus == AccessSnapshot::ROOT {
        return None;
    }

    let node: &AccessNode = tree.nodes.iter().find(|node| node.id == tree.focus)?;

    announced_text(&node.info)
}

struct VisibleTree<'a> {
    nodes: HashMap<u64, &'a AccessNode>,
    parents: HashMap<u64, u64>,
    order: Vec<u64>,
}

fn visible_tree(tree: &AccessSnapshot) -> VisibleTree<'_> {
    let all: HashMap<u64, &AccessNode> = tree.nodes.iter().map(|node| (node.id, node)).collect();
    let mut nodes = HashMap::new();
    let mut parents = HashMap::new();
    let mut order = Vec::new();
    let mut stack = vec![AccessSnapshot::ROOT];

    while let Some(id) = stack.pop() {
        let Some(&node) = all.get(&id) else {
            continue;
        };

        if nodes.contains_key(&id) {
            continue;
        }

        if id != AccessSnapshot::ROOT {
            if node.info.hidden {
                continue;
            }

            nodes.insert(id, node);
            order.push(id);

            if node.info.combine {
                continue;
            }
        } else {
            nodes.insert(id, node);
        }

        for &child in node.children.iter().rev() {
            if !nodes.contains_key(&child)
                && all.get(&child).is_some_and(|child| !child.info.hidden)
            {
                parents.entry(child).or_insert(id);
                stack.push(child);
            }
        }
    }

    VisibleTree {
        nodes,
        parents,
        order,
    }
}

fn effective_live_in(id: u64, tree: &VisibleTree<'_>) -> LiveRegion {
    let mut at = Some(id);
    let mut seen = HashSet::new();

    while let Some(current) = at {
        if !seen.insert(current) {
            break;
        }

        if let Some(node) = tree.nodes.get(&current)
            && let Some(live) = node.info.live
        {
            return live;
        }

        at = tree.parents.get(&current).copied();
    }

    LiveRegion::Off
}

/// Effective live-region politeness of `id` in `tree`, inheriting from ancestors until an explicit
/// setting (including `LiveRegion::Off`) is reached.
pub fn effective_live(tree: &AccessSnapshot, id: u64) -> LiveRegion {
    let visible = visible_tree(tree);

    effective_live_in(id, &visible)
}

fn has_mounted_live_ancestor(
    id: u64,
    live: LiveRegion,
    previous: &VisibleTree<'_>,
    current: &VisibleTree<'_>,
) -> bool {
    let mut at = current.parents.get(&id).copied();
    let mut seen = HashSet::new();

    while let Some(ancestor) = at {
        if !seen.insert(ancestor) {
            break;
        }

        if previous.nodes.contains_key(&ancestor) && effective_live_in(ancestor, previous) == live {
            return true;
        }

        at = current.parents.get(&ancestor).copied();
    }

    false
}

/// Announcements for the page's pre-existing polite and assertive live regions when a live node
/// newly appears outside an already-mounted live container, changes its live politeness, or
/// updates an `aria-label`-backed live node whose DOM text is empty.
///
/// Updates to `textContent` on an already-mounted live node (or children inserted into an
/// already-mounted live container of the same politeness) are announced natively by the browser's
/// `aria-live` element and are not repeated here.
pub fn live_mount_announcements(
    previous: &AccessSnapshot,
    current: &AccessSnapshot,
) -> (Option<String>, Option<String>) {
    let prev = visible_tree(previous);
    let curr = visible_tree(current);
    let mut polite = Vec::new();
    let mut assertive = Vec::new();

    for &id in &curr.order {
        let Some(&node) = curr.nodes.get(&id) else {
            continue;
        };
        let live = effective_live_in(id, &curr);

        if live == LiveRegion::Off {
            continue;
        }

        let Some(text) = announced_text(&node.info) else {
            continue;
        };
        let needs_announcer = match prev.nodes.get(&id) {
            None => !has_mounted_live_ancestor(id, live, &prev, &curr),
            Some(prev_node) => {
                let prev_live = effective_live_in(id, &prev);

                prev_live != live
                    || (element_text(&node.info).is_empty()
                        && announced_text(&prev_node.info).as_deref() != Some(text.as_str()))
            }
        };

        if !needs_announcer {
            continue;
        }

        match live {
            LiveRegion::Polite => polite.push(text),
            LiveRegion::Assertive => assertive.push(text),
            LiveRegion::Off => {}
        }
    }

    let join = |parts: Vec<String>| (!parts.is_empty()).then(|| parts.join(", "));

    (join(polite), join(assertive))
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

    #[test]
    fn live_regions_emit_aria_live_and_atomic_without_affecting_unset_nodes() {
        let plain = info(AccessRole::Label, "Plain");
        let off = AccessibilityInfo {
            live: Some(LiveRegion::Off),
            ..info(AccessRole::Label, "Muted")
        };
        let polite = AccessibilityInfo {
            live: Some(LiveRegion::Polite),
            ..info(AccessRole::Label, "Saved")
        };
        let assertive = AccessibilityInfo {
            live: Some(LiveRegion::Assertive),
            ..info(AccessRole::Label, "Error")
        };

        assert!(
            !aria_attributes(&plain)
                .iter()
                .any(|(name, _)| *name == "aria-live" || *name == "aria-atomic")
        );

        let off_attrs = aria_attributes(&off);
        assert!(off_attrs.contains(&("aria-live", "off".to_owned())));
        assert!(!off_attrs.iter().any(|(name, _)| *name == "aria-atomic"));

        let polite_attrs = aria_attributes(&polite);
        assert!(polite_attrs.contains(&("aria-live", "polite".to_owned())));
        assert!(polite_attrs.contains(&("aria-atomic", "true".to_owned())));

        let assertive_attrs = aria_attributes(&assertive);
        assert!(assertive_attrs.contains(&("aria-live", "assertive".to_owned())));
        assert!(assertive_attrs.contains(&("aria-atomic", "true".to_owned())));
    }

    #[test]
    fn live_region_politeness_inherits_from_ancestors_and_off_overrides_it() {
        let node = |id: u64, info: AccessibilityInfo, children: Vec<u64>| AccessNode {
            id,
            info,
            bounds: Rect::default(),
            children,
        };
        let tree = AccessSnapshot {
            nodes: vec![
                node(1, info(AccessRole::Window, "App"), vec![2]),
                node(
                    2,
                    AccessibilityInfo {
                        live: Some(LiveRegion::Polite),
                        ..info(AccessRole::Group, "")
                    },
                    vec![3, 4],
                ),
                node(3, info(AccessRole::Label, "Inherited"), vec![]),
                node(
                    4,
                    AccessibilityInfo {
                        live: Some(LiveRegion::Off),
                        ..info(AccessRole::Label, "Silenced")
                    },
                    vec![],
                ),
            ],
            focus: AccessSnapshot::ROOT,
        };

        assert_eq!(effective_live(&tree, 1), LiveRegion::Off);
        assert_eq!(effective_live(&tree, 2), LiveRegion::Polite);
        assert_eq!(effective_live(&tree, 3), LiveRegion::Polite);
        assert_eq!(effective_live(&tree, 4), LiveRegion::Off);
    }

    #[test]
    fn live_mount_announcements_announce_new_regions_without_duplicating_native_text_updates() {
        let node = |id: u64, info: AccessibilityInfo, children: Vec<u64>| AccessNode {
            id,
            info,
            bounds: Rect::default(),
            children,
        };
        let initial = AccessSnapshot {
            nodes: vec![
                node(1, info(AccessRole::Window, "App"), vec![2, 3]),
                node(
                    2,
                    AccessibilityInfo {
                        can_focus: true,
                        ..info(AccessRole::Button, "Save")
                    },
                    vec![],
                ),
                node(
                    3,
                    AccessibilityInfo {
                        live: Some(LiveRegion::Polite),
                        ..info(AccessRole::Group, "")
                    },
                    vec![4],
                ),
                node(4, info(AccessRole::Label, "Ready"), vec![]),
            ],
            focus: 2,
        };

        // Text change on an already-mounted live label is handled natively by the DOM element.
        let updated_text = AccessSnapshot {
            nodes: vec![
                node(1, info(AccessRole::Window, "App"), vec![2, 3]),
                node(
                    2,
                    AccessibilityInfo {
                        can_focus: true,
                        ..info(AccessRole::Button, "Save")
                    },
                    vec![],
                ),
                node(
                    3,
                    AccessibilityInfo {
                        live: Some(LiveRegion::Polite),
                        ..info(AccessRole::Group, "")
                    },
                    vec![4],
                ),
                node(4, info(AccessRole::Label, "Saved"), vec![]),
            ],
            focus: 2,
        };

        assert_eq!(
            live_mount_announcements(&initial, &updated_text),
            (None, None)
        );
        assert_eq!(updated_text.focus, 2);

        // Child inserted into an already-mounted polite container is handled natively too.
        let child_added = AccessSnapshot {
            nodes: vec![
                node(1, info(AccessRole::Window, "App"), vec![2, 3]),
                node(
                    2,
                    AccessibilityInfo {
                        can_focus: true,
                        ..info(AccessRole::Button, "Save")
                    },
                    vec![],
                ),
                node(
                    3,
                    AccessibilityInfo {
                        live: Some(LiveRegion::Polite),
                        ..info(AccessRole::Group, "")
                    },
                    vec![4, 5],
                ),
                node(4, info(AccessRole::Label, "Saved"), vec![]),
                node(5, info(AccessRole::Label, "2 files"), vec![]),
            ],
            focus: 2,
        };

        assert_eq!(
            live_mount_announcements(&updated_text, &child_added),
            (None, None)
        );

        // Newly mounted assertive toast outside any live container needs the pre-existing announcer.
        let toast_mounted = AccessSnapshot {
            nodes: vec![
                node(1, info(AccessRole::Window, "App"), vec![2, 3, 6]),
                node(
                    2,
                    AccessibilityInfo {
                        can_focus: true,
                        ..info(AccessRole::Button, "Save")
                    },
                    vec![],
                ),
                node(
                    3,
                    AccessibilityInfo {
                        live: Some(LiveRegion::Polite),
                        ..info(AccessRole::Group, "")
                    },
                    vec![4],
                ),
                node(4, info(AccessRole::Label, "Saved"), vec![]),
                node(
                    6,
                    AccessibilityInfo {
                        live: Some(LiveRegion::Assertive),
                        ..info(AccessRole::Label, "Connection lost")
                    },
                    vec![],
                ),
            ],
            focus: 2,
        };

        assert_eq!(
            live_mount_announcements(&updated_text, &toast_mounted),
            (None, Some("Connection lost".to_owned()))
        );
        assert_eq!(toast_mounted.focus, 2);

        // An aria-label-backed live group whose label changes announces politely without moving focus.
        let labelled_before = AccessSnapshot {
            nodes: vec![
                node(1, info(AccessRole::Window, "App"), vec![7]),
                node(
                    7,
                    AccessibilityInfo {
                        live: Some(LiveRegion::Polite),
                        ..info(AccessRole::Group, "1 item")
                    },
                    vec![],
                ),
            ],
            focus: AccessSnapshot::ROOT,
        };
        let labelled_after = AccessSnapshot {
            nodes: vec![
                node(1, info(AccessRole::Window, "App"), vec![7]),
                node(
                    7,
                    AccessibilityInfo {
                        live: Some(LiveRegion::Polite),
                        ..info(AccessRole::Group, "2 items")
                    },
                    vec![],
                ),
            ],
            focus: AccessSnapshot::ROOT,
        };

        assert_eq!(
            live_mount_announcements(&labelled_before, &labelled_after),
            (Some("2 items".to_owned()), None)
        );
    }
}
