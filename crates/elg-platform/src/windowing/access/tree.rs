//! The tree of a window for the screen readers of the system, through AccessKit.

use crate::{
    AccessNode, AccessRole, AccessSnapshot, AccessibilityAction, AccessibilityActionKind,
    LiveRegion, ToggleState,
};
use accesskit::{
    Action, ActionData, ActionRequest, Live, Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo,
    TreeUpdate,
};

fn role_of(role: AccessRole) -> Role {
    match role {
        AccessRole::None | AccessRole::Group => Role::Group,
        AccessRole::Window => Role::Window,
        AccessRole::Label => Role::Label,
        AccessRole::Heading => Role::Heading,
        AccessRole::Button => Role::Button,
        AccessRole::Link => Role::Link,
        AccessRole::Toggle => Role::Switch,
        AccessRole::Checkbox => Role::CheckBox,
        AccessRole::Slider => Role::Slider,
        AccessRole::Stepper => Role::SpinButton,
        AccessRole::Progress => Role::ProgressIndicator,
        AccessRole::TextField => Role::TextInput,
        AccessRole::TextArea => Role::MultilineTextInput,
        AccessRole::PasswordField => Role::PasswordInput,
        AccessRole::Image => Role::Image,
        AccessRole::Video => Role::Video,
        AccessRole::List => Role::List,
        AccessRole::ListItem => Role::ListItem,
        AccessRole::ListBox => Role::ListBox,
        AccessRole::ListBoxOption => Role::ListBoxOption,
        AccessRole::ScrollView => Role::ScrollView,
        AccessRole::Tab => Role::Tab,
        AccessRole::Menu => Role::Menu,
        AccessRole::MenuItem => Role::MenuItem,
        AccessRole::PopupButton => Role::ComboBox,
        // ARIA's separator, which Chromium makes of a splitter too.
        AccessRole::Separator => Role::Splitter,
    }
}

/// A node of the tree as AccessKit has it. `scale` is pixels to a point: the bounds are in pixels.
fn convert_node(node: &AccessNode, scale: f32, is_root: bool) -> Node {
    let info = &node.info;
    let mut out = Node::new(role_of(info.role));
    let k = f64::from(scale);

    out.set_bounds(Rect {
        x0: f64::from(node.bounds.x) * k,
        y0: f64::from(node.bounds.y) * k,
        x1: f64::from(node.bounds.max_x()) * k,
        y1: f64::from(node.bounds.max_y()) * k,
    });

    // Static text is a label whose value is the text.
    if info.role == AccessRole::Label {
        out.set_value(info.label.clone());
    } else if !info.label.is_empty() {
        out.set_label(info.label.clone());
    }

    let is_field = matches!(
        info.role,
        AccessRole::TextField | AccessRole::TextArea | AccessRole::PasswordField
    );

    // Fields always have a value, even an empty one.
    if is_field || !info.value.is_empty() {
        out.set_value(info.value.clone());
    }

    if !info.hint.is_empty() {
        out.set_description(info.hint.clone());
    }

    if !info.placeholder.is_empty() {
        out.set_placeholder(info.placeholder.clone());
    }

    if !info.url.is_empty() {
        out.set_url(info.url.clone());
    }

    if info.disabled {
        out.set_disabled();
    }

    if info.read_only {
        out.set_read_only();
    }

    if let Some(state) = info.toggled {
        out.set_toggled(match state {
            ToggleState::Off => Toggled::False,
            ToggleState::On => Toggled::True,
            ToggleState::Mixed => Toggled::Mixed,
        });
    }

    if let Some(expanded) = info.expanded {
        out.set_expanded(expanded);
    }

    if info.selected {
        out.set_selected(true);
    } else if info.role == AccessRole::ListBoxOption {
        out.set_selected(false);
    }

    if info.multiselectable {
        out.set_multiselectable();
    }

    if let Some(active) = info.active_descendant {
        out.set_active_descendant(NodeId(active));
    }

    if let Some(value) = info.numeric {
        out.set_numeric_value(value);
    }

    if let Some(value) = info.minimum {
        out.set_min_numeric_value(value);
    }

    if let Some(value) = info.maximum {
        out.set_max_numeric_value(value);
    }

    if let Some(value) = info.step {
        out.set_numeric_value_step(value);
    }

    if let Some(live) = info.live {
        out.set_live(match live {
            LiveRegion::Off => Live::Off,
            LiveRegion::Polite => Live::Polite,
            LiveRegion::Assertive => Live::Assertive,
        });
    }

    if info.can_click {
        out.add_action(Action::Click);
    }

    if info.can_focus {
        out.add_action(Action::Focus);
    }

    if info.can_adjust {
        out.add_action(Action::Increment);
        out.add_action(Action::Decrement);
    }

    if info.can_set_value {
        out.add_action(Action::SetValue);
    }

    if !is_root {
        out.add_action(Action::ScrollIntoView);
    }

    out.set_children(
        node.children
            .iter()
            .map(|child| NodeId(*child))
            .collect::<Vec<_>>(),
    );

    out
}

/// The whole tree, as an update that can start one. `scale` is pixels to a point.
pub(crate) fn convert(tree: &AccessSnapshot, scale: f32) -> TreeUpdate {
    TreeUpdate {
        nodes: tree
            .nodes
            .iter()
            .map(|node| {
                (
                    NodeId(node.id),
                    convert_node(node, scale, node.id == AccessSnapshot::ROOT),
                )
            })
            .collect(),
        tree: Some(TreeInfo::new(NodeId(AccessSnapshot::ROOT))),
        tree_id: TreeId::ROOT,
        focus: NodeId(tree.focus),
    }
}

/// Maximum byte length accepted from an untrusted screen reader `SetValue` text payload.
const MAX_ACTION_TEXT_BYTES: usize = 1 << 20;

/// What a screen reader asked, as Elegance knows it: the node and the action. What is not known is
/// not an action.
pub(crate) fn action_of(request: &ActionRequest) -> Option<(u64, AccessibilityAction)> {
    if request.target_tree != TreeId::ROOT {
        return None;
    }

    let kind = match (&request.action, &request.data) {
        (Action::Click, _) => AccessibilityActionKind::Click,
        (Action::Focus, _) => AccessibilityActionKind::Focus,
        (Action::Increment, _) => AccessibilityActionKind::Increment,
        (Action::Decrement, _) => AccessibilityActionKind::Decrement,
        (Action::ScrollIntoView, _) => AccessibilityActionKind::ScrollIntoView,
        (Action::SetValue, Some(ActionData::Value(_))) => AccessibilityActionKind::SetValue,
        (Action::SetValue, Some(ActionData::NumericValue(number))) if number.is_finite() => {
            AccessibilityActionKind::SetNumeric
        }
        _ => return None,
    };
    let mut action = AccessibilityAction::new(kind);

    match &request.data {
        Some(ActionData::Value(text)) => {
            let end = if text.len() > MAX_ACTION_TEXT_BYTES {
                text.floor_char_boundary(MAX_ACTION_TEXT_BYTES)
            } else {
                text.len()
            };
            action.text = text[..end].to_owned();
        }
        Some(ActionData::NumericValue(number)) => action.number = *number,
        _ => {}
    }

    Some((request.target_node.0, action))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AccessibilityInfo;
    use elg_geometry::Rect as Bounds;

    fn node(id: u64, info: AccessibilityInfo, children: Vec<u64>) -> AccessNode {
        AccessNode {
            id,
            info,
            bounds: Bounds::new(10.0, 20.0, 30.0, 40.0),
            children,
        }
    }

    #[test]
    fn a_tree_is_converted_with_bounds_in_pixels_and_the_actions_each_node_takes() {
        let tree = AccessSnapshot {
            nodes: vec![
                node(
                    1,
                    AccessibilityInfo {
                        role: AccessRole::Window,
                        label: "W".into(),
                        ..Default::default()
                    },
                    vec![5],
                ),
                node(
                    5,
                    AccessibilityInfo {
                        role: AccessRole::Slider,
                        numeric: Some(2.0),
                        minimum: Some(0.0),
                        maximum: Some(4.0),
                        can_adjust: true,
                        can_set_value: true,
                        ..Default::default()
                    },
                    vec![],
                ),
            ],
            focus: 5,
        };
        let update = convert(&tree, 2.0);

        assert_eq!(update.focus, NodeId(5));
        assert_eq!(update.tree.as_ref().unwrap().root, NodeId(1));

        let (_, slider) = update
            .nodes
            .iter()
            .find(|(id, _)| *id == NodeId(5))
            .unwrap();

        assert_eq!(slider.role(), Role::Slider);
        assert_eq!(
            slider.bounds(),
            Some(Rect {
                x0: 20.0,
                y0: 40.0,
                x1: 80.0,
                y1: 120.0
            })
        );
        assert_eq!(slider.numeric_value(), Some(2.0));
        assert!(
            slider.supports_action(Action::Increment) && slider.supports_action(Action::SetValue)
        );
        assert!(slider.supports_action(Action::ScrollIntoView));
        assert!(!slider.supports_action(Action::Click));

        let (_, window) = update
            .nodes
            .iter()
            .find(|(id, _)| *id == NodeId(1))
            .unwrap();

        assert_eq!(window.children(), [NodeId(5)]);
        assert!(!window.supports_action(Action::ScrollIntoView));
    }

    #[test]
    fn labels_are_values_and_fields_always_have_one() {
        let text = convert_node(
            &node(
                2,
                AccessibilityInfo {
                    role: AccessRole::Label,
                    label: "Hi".into(),
                    ..Default::default()
                },
                vec![],
            ),
            1.0,
            false,
        );

        assert_eq!(text.value(), Some("Hi"));
        assert_eq!(text.label(), None);

        let field = convert_node(
            &node(
                3,
                AccessibilityInfo {
                    role: AccessRole::TextField,
                    ..Default::default()
                },
                vec![],
            ),
            1.0,
            false,
        );

        assert_eq!(field.value(), Some(""));
        assert!(!field.is_read_only());

        let readonly = convert_node(
            &node(
                4,
                AccessibilityInfo {
                    role: AccessRole::TextField,
                    read_only: true,
                    active_descendant: Some(9),
                    ..Default::default()
                },
                vec![],
            ),
            1.0,
            false,
        );

        assert!(readonly.is_read_only());
        assert_eq!(readonly.active_descendant(), Some(NodeId(9)));
        assert_eq!(field.active_descendant(), None);
    }

    #[test]
    fn what_a_screen_reader_asks_is_an_action_of_a_node_or_nothing() {
        let request = |action, data| ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: NodeId(7),
            data,
        };
        let (target, click) = action_of(&request(Action::Click, None)).unwrap();

        assert_eq!((target, click.kind), (7, AccessibilityActionKind::Click));

        let (_, set) = action_of(&request(
            Action::SetValue,
            Some(ActionData::Value("a".into())),
        ))
        .unwrap();

        assert_eq!(
            (set.kind, set.text.as_str()),
            (AccessibilityActionKind::SetValue, "a")
        );

        let (_, number) = action_of(&request(
            Action::SetValue,
            Some(ActionData::NumericValue(3.5)),
        ))
        .unwrap();

        assert_eq!(
            (number.kind, number.number),
            (AccessibilityActionKind::SetNumeric, 3.5)
        );
        assert!(action_of(&request(Action::ShowContextMenu, None)).is_none());
    }

    #[test]
    fn live_regions_map_off_polite_and_assertive_and_leave_unset_nodes_inheriting() {
        let plain = convert_node(
            &node(
                2,
                AccessibilityInfo {
                    role: AccessRole::Label,
                    label: "Plain".into(),
                    ..Default::default()
                },
                vec![],
            ),
            1.0,
            false,
        );
        let off = convert_node(
            &node(
                3,
                AccessibilityInfo {
                    role: AccessRole::Label,
                    label: "Muted".into(),
                    live: Some(LiveRegion::Off),
                    ..Default::default()
                },
                vec![],
            ),
            1.0,
            false,
        );
        let polite = convert_node(
            &node(
                4,
                AccessibilityInfo {
                    role: AccessRole::Label,
                    label: "Saved".into(),
                    live: Some(LiveRegion::Polite),
                    ..Default::default()
                },
                vec![],
            ),
            1.0,
            false,
        );
        let assertive = convert_node(
            &node(
                5,
                AccessibilityInfo {
                    role: AccessRole::Label,
                    label: "Connection lost".into(),
                    live: Some(LiveRegion::Assertive),
                    ..Default::default()
                },
                vec![],
            ),
            1.0,
            false,
        );

        assert_eq!(plain.live(), None);
        assert_eq!(off.live(), Some(Live::Off));
        assert_eq!(polite.live(), Some(Live::Polite));
        assert_eq!(assertive.live(), Some(Live::Assertive));
    }

    #[test]
    fn converting_a_live_region_update_keeps_focus_on_the_focused_control() {
        let tree = AccessSnapshot {
            nodes: vec![
                node(
                    1,
                    AccessibilityInfo {
                        role: AccessRole::Window,
                        label: "App".into(),
                        ..Default::default()
                    },
                    vec![2, 3],
                ),
                node(
                    2,
                    AccessibilityInfo {
                        role: AccessRole::Button,
                        label: "Save".into(),
                        can_click: true,
                        can_focus: true,
                        ..Default::default()
                    },
                    vec![],
                ),
                node(
                    3,
                    AccessibilityInfo {
                        role: AccessRole::Label,
                        label: "Saved".into(),
                        live: Some(LiveRegion::Polite),
                        ..Default::default()
                    },
                    vec![],
                ),
            ],
            focus: 2,
        };
        let update = convert(&tree, 1.0);

        assert_eq!(update.focus, NodeId(2));

        let (_, status) = update
            .nodes
            .iter()
            .find(|(id, _)| *id == NodeId(3))
            .unwrap();

        assert_eq!(status.live(), Some(Live::Polite));
        assert_eq!(status.value(), Some("Saved"));
    }
}
