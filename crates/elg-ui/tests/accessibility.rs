//! What a screen reader is told of a window, and what it can ask.

mod common;

use common::Window;
use elg_geometry::Size;
use elg_reactive::State;
use elg_ui::{
    AccessNode, AccessRole, AccessTree, AccessibilityAction, AccessibilityActionKind,
    AccessibilityExt, Button, Checkbox, EventExt, If, IntoView, LayoutExt, LiveRegion, NumberInput,
    OverlayExt, PressSource, Progress, ScrollView, Separator, Slider, Text, TextField, Toggle,
    ToggleState, VStack, build_accessibility_tree, perform_access_request,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn tree_of(window: &Window) -> AccessTree {
    build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        Size::new(100.0, 100.0),
        window.focus.focused(),
    )
}

fn nodes_with(tree: &AccessTree, role: AccessRole) -> Vec<&AccessNode> {
    tree.nodes
        .iter()
        .filter(|node| node.info.role == role)
        .collect()
}

fn ask(
    window: &Window,
    tree: &AccessTree,
    node: &AccessNode,
    kind: AccessibilityActionKind,
) -> bool {
    perform_access_request(
        &window.tree,
        window.root,
        &window.focus,
        tree,
        node.id,
        &AccessibilityAction::new(kind),
    )
}

#[test]
fn the_window_is_the_root_and_text_is_a_label_with_what_it_says() {
    let window = Window::fill(VStack::new().child(Text::new("Hello")).child(Text::new("")));
    let tree = tree_of(&window);

    assert_eq!(tree.nodes[0].id, AccessTree::ROOT);
    assert_eq!(tree.nodes[0].info.role, AccessRole::Window);
    assert_eq!(tree.nodes[0].info.label, "Test");

    // The text that says nothing is left out, and the stack is transparent.
    let labels = nodes_with(&tree, AccessRole::Label);

    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].info.label, "Hello");
    assert_eq!(tree.nodes[0].children, [labels[0].id]);
    assert_eq!(tree.focus, AccessTree::ROOT);
}

#[test]
fn a_button_is_named_by_the_text_inside_and_a_click_does_what_it_does() {
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let heard = Rc::new(Cell::new(None));
    let hears = heard.clone();
    let window = Window::fill(
        Button::new("Save", move || counted.set(counted.get() + 1))
            .on_press(move |press| hears.set(Some(press.source))),
    );
    let tree = tree_of(&window);
    let buttons = nodes_with(&tree, AccessRole::Button);

    assert_eq!(buttons.len(), 1);
    assert_eq!(buttons[0].info.label, "Save");
    assert!(buttons[0].info.can_click && buttons[0].info.can_focus);
    // Its text is its name and is not a node of its own.
    assert!(nodes_with(&tree, AccessRole::Label).is_empty());

    assert!(ask(
        &window,
        &tree,
        buttons[0],
        AccessibilityActionKind::Click
    ));
    assert_eq!(clicks.get(), 1);
    assert_eq!(heard.get(), Some(PressSource::Accessibility));
}

#[test]
fn a_label_that_is_given_wins_and_hidden_views_and_icons_are_left_out() {
    let window = Window::fill(
        VStack::new()
            .child(
                Button::new(elg_ui::Image::system("phosphor.trash"), || {})
                    .into_view()
                    .accessibility_label("Delete draft"),
            )
            .child(
                Text::new("Decoration")
                    .into_view()
                    .accessibility_hidden(true),
            )
            .child(elg_ui::Image::system("phosphor.heart")),
    );
    let tree = tree_of(&window);
    let buttons = nodes_with(&tree, AccessRole::Button);

    assert_eq!(buttons[0].info.label, "Delete draft");
    assert!(
        nodes_with(&tree, AccessRole::Label).is_empty(),
        "icons and hidden text"
    );
}

#[test]
fn toggles_and_check_boxes_say_their_state_and_a_click_flips_it() {
    let on = State::new(false);
    let checked = State::new(true);
    let mut window = Window::fill(
        VStack::new()
            .child(Toggle::new("Wi-Fi", on.binding()))
            .child(Checkbox::new("Agree", checked.binding())),
    );
    let tree = tree_of(&window);
    let toggles = nodes_with(&tree, AccessRole::Toggle);
    let boxes = nodes_with(&tree, AccessRole::Checkbox);

    assert_eq!(toggles[0].info.toggled, Some(ToggleState::Off));
    assert_eq!(toggles[0].info.label, "Wi-Fi");
    assert_eq!(boxes[0].info.toggled, Some(ToggleState::On));

    assert!(ask(
        &window,
        &tree,
        toggles[0],
        AccessibilityActionKind::Click
    ));
    window.frame();

    assert!(on.get());
    assert_eq!(
        nodes_with(&tree_of(&window), AccessRole::Toggle)[0]
            .info
            .toggled,
        Some(ToggleState::On)
    );
}

#[test]
fn a_view_with_an_action_of_its_own_is_clicked_by_it_unless_it_is_disabled() {
    let done = Rc::new(Cell::new(0));
    let counted = done.clone();
    let off = State::new(false);
    let window = Window::fill(
        common::square()
            .frame(20.0, 20.0)
            .accessibility_action(move || counted.set(counted.get() + 1))
            .accessibility_label("Record")
            .disabled(off),
    );
    let tree = tree_of(&window);
    let record = nodes_with(&tree, AccessRole::Group);

    assert_eq!(record.len(), 1);
    assert_eq!(record[0].info.label, "Record");
    assert!(record[0].info.can_click);
    assert!(ask(
        &window,
        &tree,
        record[0],
        AccessibilityActionKind::Click
    ));
    assert_eq!(done.get(), 1);

    off.set(true);

    let mut window = window;

    window.frame();

    let tree = tree_of(&window);
    let record = nodes_with(&tree, AccessRole::Group);

    assert!(!ask(
        &window,
        &tree,
        record[0],
        AccessibilityActionKind::Click
    ));
    assert_eq!(done.get(), 1);
}

#[test]
fn a_view_with_on_press_is_a_button_with_the_controls_inside_it() {
    let heard = Rc::new(Cell::new(None));
    let hears = heard.clone();
    let off = State::new(false);
    let mut window = Window::fill(
        VStack::new()
            .child(Text::new("Trip"))
            .child(Text::new("3 photos"))
            .child(Button::new("Share", || {}))
            .accessibility_hint("Opens it")
            .on_press(move |press| hears.set(Some(press.source)))
            .disabled(off),
    );
    let tree = tree_of(&window);
    let buttons = nodes_with(&tree, AccessRole::Button);
    let [share, card] = buttons[..] else {
        panic!("{} buttons", buttons.len());
    };

    // The hint was given before `on_press`, and is one of the button still.
    assert_eq!(card.info.label, "Trip 3 photos");
    assert_eq!(card.info.hint, "Opens it");
    assert_eq!(card.children, [share.id]);

    assert!(ask(&window, &tree, card, AccessibilityActionKind::Click));
    assert_eq!(heard.take(), Some(PressSource::Accessibility));

    assert!(ask(&window, &tree, card, AccessibilityActionKind::Focus));
    assert_eq!(tree_of(&window).focus, card.id);

    off.set(true);
    window.frame();

    let tree = tree_of(&window);
    let card = nodes_with(&tree, AccessRole::Button)[0];

    assert!(card.info.disabled);
    assert!(!ask(&window, &tree, card, AccessibilityActionKind::Click));
    assert_eq!(heard.get(), None);
}

#[test]
fn sliders_steppers_and_progress_have_numbers_and_take_adjustments() {
    let level = State::new(5.0_f32);
    let count = State::new(2);
    let window = Window::fill(
        VStack::new()
            .child(Slider::new(level.binding()).min(0.0).max(10.0).step(0.5))
            .child(NumberInput::new(count.binding()).min(1.0).max(8.0))
            .child(Progress::new(0.25))
            .child(Progress::indeterminate()),
    );
    let tree = tree_of(&window);
    let slider = nodes_with(&tree, AccessRole::Slider)[0];

    assert_eq!(slider.info.numeric, Some(5.0));
    assert_eq!(
        (slider.info.minimum, slider.info.maximum),
        (Some(0.0), Some(10.0))
    );
    assert!(slider.info.can_adjust);

    assert!(ask(
        &window,
        &tree,
        slider,
        AccessibilityActionKind::Decrement
    ));
    assert_eq!(level.get(), 4.5);

    let stepper = nodes_with(&tree, AccessRole::Stepper)[0];

    assert_eq!(stepper.info.numeric, Some(2.0));
    assert_eq!(
        (stepper.info.minimum, stepper.info.maximum),
        (Some(1.0), Some(8.0))
    );
    assert!(ask(
        &window,
        &tree,
        stepper,
        AccessibilityActionKind::Increment
    ));
    assert_eq!(count.get(), 3);

    let mut set = AccessibilityAction::new(AccessibilityActionKind::SetNumeric);

    set.number = 40.0;

    assert!(perform_access_request(
        &window.tree,
        window.root,
        &window.focus,
        &tree,
        stepper.id,
        &set
    ));
    assert_eq!(count.get(), 8);

    let bars = nodes_with(&tree, AccessRole::Progress);

    assert_eq!(bars[0].info.numeric, Some(0.25));
    assert_eq!(bars[1].info.numeric, None);
}

#[test]
fn a_text_field_has_its_text_unless_it_is_a_secret_and_takes_a_new_one() {
    let text = State::new("abc".to_owned());
    let window = Window::fill(TextField::new("Name", text.binding()));
    let tree = tree_of(&window);
    let field = nodes_with(&tree, AccessRole::TextField)[0];

    assert_eq!(field.info.value, "abc");
    assert_eq!(field.info.placeholder, "Name");

    let mut set = AccessibilityAction::new(AccessibilityActionKind::SetValue);

    set.text = "new".to_owned();

    assert!(perform_access_request(
        &window.tree,
        window.root,
        &window.focus,
        &tree,
        field.id,
        &set
    ));
    assert_eq!(text.get(), "new");
}

#[test]
fn a_separator_a_scroll_view_and_the_focus_have_nodes_and_focus_is_taken_by_what_can() {
    let window = Window::fill(
        ScrollView::new(
            VStack::new()
                .child(Separator::horizontal())
                .child(Button::new("Go", || {})),
        )
        .into_view(),
    );
    let tree = tree_of(&window);

    assert_eq!(nodes_with(&tree, AccessRole::ScrollView).len(), 1);
    assert_eq!(nodes_with(&tree, AccessRole::Separator).len(), 1);

    let button = nodes_with(&tree, AccessRole::Button)[0];

    assert!(ask(&window, &tree, button, AccessibilityActionKind::Focus));
    assert_eq!(tree_of(&window).focus, button.id);

    // A separator takes no focus.
    let line = nodes_with(&tree, AccessRole::Separator)[0];

    assert!(!ask(&window, &tree, line, AccessibilityActionKind::Focus));
}

#[test]
fn a_covered_page_of_a_router_is_left_out() {
    let navigator: Rc<RefCell<elg_ui::Navigator>> = Rc::default();
    let found = navigator.clone();
    let router = elg_ui::Router::<elg_ui::UntypedRoute>::local("/root").render(move |route| {
        *found.borrow_mut() = elg_ui::Environment::<elg_ui::RouterKey>::new().get();

        Text::new(route.url().path()).into_view()
    });
    let mut window = Window::fill(router);

    navigator.borrow().push_url("/page");
    window.frame();
    window.relayout();

    let labels: Vec<String> = nodes_with(&tree_of(&window), AccessRole::Label)
        .iter()
        .map(|node| node.info.label.clone())
        .collect();

    assert_eq!(labels, ["/page"]);
}

#[test]
fn a_focused_text_field_is_the_focus_of_the_tree_and_a_screen_reader_can_focus_it() {
    let text = State::new(String::new());
    let window = Window::fill(
        VStack::new()
            .child(Button::new("Other", || {}))
            .child(TextField::new("Name", text.binding())),
    );
    let tree = tree_of(&window);
    let field = nodes_with(&tree, AccessRole::TextField)[0];

    assert!(field.info.can_focus);
    assert!(ask(&window, &tree, field, AccessibilityActionKind::Focus));

    // The window has focus where the field has it, and the node of the field is the one.
    assert_ne!(window.focus.focused(), None);
    assert_eq!(tree_of(&window).focus, field.id);
}

#[test]
fn a_node_is_where_it_is_drawn_when_a_scroll_view_moved_what_is_in_it() {
    let mut window = Window::sized(
        ScrollView::new(
            VStack::new()
                .child(common::square().frame(100.0, 80.0))
                .child(Button::new("Go", || {}))
                .child(common::square().frame(100.0, 400.0)),
        )
        .into_view(),
        100.0,
        100.0,
    );
    let at = |window: &Window| {
        let tree = tree_of(window);

        nodes_with(&tree, AccessRole::Button)[0].bounds.y
    };
    let before = at(&window);
    let mut event = elg_ui::ScrollEvent::new(elg_geometry::Point::new(50.0, 50.0), 0.0, 50.0);

    event.precise = true;
    window.events.scroll(event);
    window.frame();
    window.relayout();

    assert!(
        (at(&window) - (before - 50.0)).abs() < 0.01,
        "{before} {}",
        at(&window)
    );
}

#[test]
fn what_is_no_button_is_the_same_with_a_menu() {
    let menu = || elg_ui::Menu::new().child(elg_ui::MenuItem::new("A", || {}));
    let words = || {
        elg_ui::HStack::new()
            .child(elg_ui::Text::new("One"))
            .child(elg_ui::Text::new("Two"))
    };
    let said = |view: elg_ui::View| {
        let window = Window::sized(elg_ui::window_layer(view), 100.0, 100.0);

        tree_of(&window)
            .nodes
            .iter()
            .map(|node| (node.info.role, node.info.label.clone()))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        said(words().menu(elg_reactive::State::new(false), menu)),
        said(words().into_view())
    );
}

#[test]
fn a_button_with_a_menu_is_a_popup_button_that_can_be_clicked() {
    let mut window = Window::sized(
        elg_ui::window_layer(common::menu_button("File", || {
            elg_ui::Menu::new()
                .child(elg_ui::MenuItem::new("A", || {}))
                .into_view()
        })),
        100.0,
        100.0,
    );
    let tree = tree_of(&window);
    let buttons = nodes_with(&tree, AccessRole::PopupButton);

    assert_eq!(buttons.len(), 1);
    assert_eq!(buttons[0].info.label, "File");
    assert!(
        nodes_with(&tree, AccessRole::Button).is_empty(),
        "one node, not a button inside a popup button"
    );
    assert!(ask(
        &window,
        &tree,
        buttons[0],
        AccessibilityActionKind::Click
    ));

    window.frame();
    window.relayout();

    assert!(
        tree_of(&window).nodes.len() > tree.nodes.len(),
        "the click opened the menu, which is in the tree now"
    );
}

#[test]
fn a_row_that_is_leaving_in_an_animation_is_not_in_the_tree_and_its_ended_bindings_are_not_read() {
    use elg_animation::{
        Animation, LayoutAnimationScope, Transition, set_frame_time, take_flush_animation,
        with_animation,
    };
    use elg_reactive::Binding;
    use elg_ui::ForEach;
    use elg_ui::Placement;

    set_frame_time(100.0);

    // Each row binds its checkbox to its item through a binding that the row makes, as the todos example does: the
    // binding ends with the row's scope, when its item leaves the list, while the row is still drawn leaving.
    let items = State::new(vec![(1, false), (2, false)]);
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        items,
        |item: &(i32, bool)| item.0,
        move |item| {
            let id = item.0;
            let done = Binding::new(
                move || items.read().iter().any(|(of, done)| *of == id && *done),
                move |value| {
                    if let Some(item) = items.write().iter_mut().find(|(of, _)| *of == id) {
                        item.1 = value;
                    }
                },
            );

            Checkbox::new(format!("item {id}"), done)
                .frame(80.0, 30.0)
                .transition(Transition::opacity())
        },
    )));

    assert_eq!(nodes_with(&tree_of(&window), AccessRole::Checkbox).len(), 2);

    with_animation(Animation::linear(1.0), || {
        items.write().retain(|(id, _)| *id != 1)
    });
    window.frame();

    let scope = LayoutAnimationScope::new(take_flush_animation());

    window.relayout();
    drop(scope);
    set_frame_time(100.1);

    let tree = tree_of(&window);
    let boxes = nodes_with(&tree, AccessRole::Checkbox);

    assert_eq!(boxes.len(), 1, "only the row that stays");
    assert_eq!(boxes[0].info.label, "item 2");

    set_frame_time(0.0);
}

#[test]
fn live_region_politeness_is_carried_on_labels_and_containers_including_off_overrides() {
    let window = Window::fill(
        VStack::new()
            .child(Text::new("Plain"))
            .child(Text::new("Saved").accessibility_live_region(LiveRegion::Polite))
            .child(Text::new("Failed").accessibility_live_region(LiveRegion::Assertive))
            .child(Text::new("Muted").accessibility_live_region(LiveRegion::Off))
            .child(
                Text::new("Outer wins")
                    .accessibility_live_region(LiveRegion::Assertive)
                    .accessibility_live_region(LiveRegion::Polite),
            )
            .child(
                VStack::new()
                    .child(Text::new("Inherited"))
                    .child(Text::new("Silenced").accessibility_live_region(LiveRegion::Off))
                    .accessibility_live_region(LiveRegion::Polite),
            ),
    );
    let tree = tree_of(&window);
    let label = |text: &str| {
        nodes_with(&tree, AccessRole::Label)
            .into_iter()
            .find(|node| node.info.label == text)
            .unwrap_or_else(|| panic!("missing label {text:?}"))
    };

    assert_eq!(label("Plain").info.live, None);
    assert_eq!(label("Saved").info.live, Some(LiveRegion::Polite));
    assert_eq!(label("Failed").info.live, Some(LiveRegion::Assertive));
    assert_eq!(label("Muted").info.live, Some(LiveRegion::Off));
    assert_eq!(label("Outer wins").info.live, Some(LiveRegion::Polite));

    let groups = nodes_with(&tree, AccessRole::Group);

    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].info.live, Some(LiveRegion::Polite));
    assert_eq!(label("Inherited").info.live, None);
    assert_eq!(label("Silenced").info.live, Some(LiveRegion::Off));
}

#[test]
fn reactive_live_region_updates_text_and_politeness_without_moving_focus() {
    let status = State::new("Idle".to_owned());
    let live = State::new(LiveRegion::Polite);
    let mut window = Window::fill(
        VStack::new()
            .child(Button::new("Save", || {}))
            .child(Text::new(status).accessibility_live_region(live)),
    );
    let tree = tree_of(&window);
    let button = nodes_with(&tree, AccessRole::Button)[0];

    assert!(ask(&window, &tree, button, AccessibilityActionKind::Focus));

    let focused_element = window.focus.focused();

    assert!(focused_element.is_some());
    assert_eq!(tree_of(&window).focus, button.id);

    status.set("Saved".to_owned());
    window.frame();
    window.relayout();

    let after_text = tree_of(&window);
    let labels = nodes_with(&after_text, AccessRole::Label);

    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].info.label, "Saved");
    assert_eq!(labels[0].info.live, Some(LiveRegion::Polite));
    assert_eq!(after_text.focus, button.id);
    assert_eq!(window.focus.focused(), focused_element);

    live.set(LiveRegion::Assertive);
    status.set("Save failed".to_owned());
    window.frame();
    window.relayout();

    let after_assertive = tree_of(&window);
    let labels = nodes_with(&after_assertive, AccessRole::Label);

    assert_eq!(labels[0].info.label, "Save failed");
    assert_eq!(labels[0].info.live, Some(LiveRegion::Assertive));
    assert_eq!(after_assertive.focus, button.id);
    assert_eq!(window.focus.focused(), focused_element);

    live.set(LiveRegion::Off);
    window.frame();

    let after_off = tree_of(&window);
    let labels = nodes_with(&after_off, AccessRole::Label);

    assert_eq!(labels[0].info.live, Some(LiveRegion::Off));
    assert_eq!(after_off.focus, button.id);
}

#[test]
fn appearing_and_disappearing_live_regions_keep_focus_unchanged() {
    let input = State::new(String::new());
    let show_error = State::new(false);
    let show_toast = State::new(false);
    let mut window = Window::fill(
        VStack::new()
            .child(TextField::new("Name", input.binding()))
            .child(If::new(
                show_error,
                Text::new("Connection lost").accessibility_live_region(LiveRegion::Assertive),
            ))
            .child(
                If::new(show_toast, Text::new("Draft saved"))
                    .accessibility_live_region(LiveRegion::Polite),
            ),
    );
    let tree = tree_of(&window);
    let field = nodes_with(&tree, AccessRole::TextField)[0];

    assert!(ask(&window, &tree, field, AccessibilityActionKind::Focus));

    let focused_element = window.focus.focused();

    assert_eq!(tree_of(&window).focus, field.id);
    assert!(nodes_with(&tree, AccessRole::Label).is_empty());
    assert_eq!(
        nodes_with(&tree, AccessRole::Group)
            .iter()
            .filter(|node| node.info.live == Some(LiveRegion::Polite))
            .count(),
        1
    );

    show_error.set(true);
    show_toast.set(true);
    window.frame();
    window.relayout();

    let shown = tree_of(&window);
    let labels = nodes_with(&shown, AccessRole::Label);

    assert_eq!(labels.len(), 2);
    assert!(
        labels
            .iter()
            .any(|node| node.info.label == "Connection lost"
                && node.info.live == Some(LiveRegion::Assertive))
    );
    assert!(
        labels
            .iter()
            .any(|node| node.info.label == "Draft saved"
                && node.info.live == Some(LiveRegion::Polite))
    );
    assert_eq!(shown.focus, field.id);
    assert_eq!(window.focus.focused(), focused_element);

    show_error.set(false);
    show_toast.set(false);
    window.frame();
    window.relayout();

    let hidden = tree_of(&window);

    assert!(nodes_with(&hidden, AccessRole::Label).is_empty());
    assert_eq!(hidden.focus, field.id);
    assert_eq!(window.focus.focused(), focused_element);
}
