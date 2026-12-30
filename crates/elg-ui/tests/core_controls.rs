//! Core interactive controls: `Link`, `Stepper`, `RadioPickerStyle`, `DisclosureGroup`, and
//! `TabView`.

mod common;

use common::Window;
use elg_geometry::Size;
use elg_platform::Key;
use elg_reactive::State;
use elg_ui::{
    AccessRole, AccessTree, DisclosureGroup, EnvironmentExt, IntoView, KeyEvent, KeyKind,
    LayoutExt, Link, Picker, RadioPickerStyle, Stepper, Tab, TabPlacement, TabView, Text,
    build_accessibility_tree,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn access_of(window: &Window, width: f32, height: f32) -> AccessTree {
    build_accessibility_tree(
        &window.tree,
        window.root,
        "test",
        Size::new(width, height),
        window.focus.focused(),
    )
}

fn press_tab(window: &mut Window) {
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Tab));
}

fn click_center(window: &mut Window, x: f32, y: f32) {
    window.button(
        elg_ui::PointerKind::Down,
        x,
        y,
        elg_platform::PointerButton::Left,
        1,
    );
    window.button(
        elg_ui::PointerKind::Up,
        x,
        y,
        elg_platform::PointerButton::Left,
        1,
    );
}

#[test]
fn link_runs_its_action_when_clicked_and_reports_the_link_accessibility_role() {
    let clicks = Rc::new(Cell::new(0u32));
    let count = clicks.clone();
    let link = Link::new("Open docs", move || count.set(count.get() + 1));

    let mut window = Window::sized(link, 200.0, 60.0);
    let frame = window.tree.frame(window.root).expect("placed");
    click_center(&mut window, frame.width * 0.5, frame.height * 0.5);

    assert_eq!(clicks.get(), 1);

    let access = access_of(&window, 200.0, 60.0);
    assert!(
        access
            .nodes
            .iter()
            .any(|node| node.info.role == AccessRole::Link),
        "expected Link accessibility role in {:?}",
        access.nodes
    );
}

#[test]
fn url_link_uses_environment_open_url_handler_and_destination_builder() {
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let record = opened.clone();
    let link = Link::url("Docs", "https://eleganceui.dev")
        .destination("https://eleganceui.dev/guide")
        .open_url_handler(move |url| record.borrow_mut().push(url.to_owned()));

    let mut window = Window::sized(link, 200.0, 60.0);
    let frame = window.tree.frame(window.root).expect("placed");
    click_center(&mut window, frame.width * 0.5, frame.height * 0.5);

    assert_eq!(*opened.borrow(), ["https://eleganceui.dev/guide"]);
}

#[test]
fn stepper_increments_decrements_clamps_wraps_and_responds_to_keys() {
    let value = State::new(2i32);
    let stepper = Stepper::new(value).min(1).max(3).step(1);

    let mut window = Window::sized(stepper, 120.0, 40.0);
    let access = access_of(&window, 120.0, 40.0);
    assert!(
        access
            .nodes
            .iter()
            .any(|node| node.info.role == AccessRole::Stepper),
        "expected Stepper accessibility role"
    );

    // Click right side (+) -> 3, then again -> stays clamped at 3.
    click_center(&mut window, 48.0, 13.0);
    assert_eq!(value.get(), 3);
    click_center(&mut window, 48.0, 13.0);
    assert_eq!(value.get(), 3);

    // Click left side (−) -> 2, -> 1, -> stays clamped at 1.
    click_center(&mut window, 16.0, 13.0);
    assert_eq!(value.get(), 2);
    click_center(&mut window, 16.0, 13.0);
    assert_eq!(value.get(), 1);
    click_center(&mut window, 16.0, 13.0);
    assert_eq!(value.get(), 1);

    // Keyboard Up/Down/End/Home when focused inside the stepper.
    press_tab(&mut window);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Up));
    assert_eq!(value.get(), 2);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::End));
    assert_eq!(value.get(), 3);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Home));
    assert_eq!(value.get(), 1);

    // Wrap-around mode steps from max back to min.
    let wrapped = State::new(3i32);
    let mut wrap_window =
        Window::sized(Stepper::new(wrapped).min(1).max(3).wrap(true), 120.0, 40.0);
    click_center(&mut wrap_window, 48.0, 13.0);
    assert_eq!(wrapped.get(), 1);
    click_center(&mut wrap_window, 16.0, 13.0);
    assert_eq!(wrapped.get(), 3);
}

#[test]
fn a_stepper_takes_any_number_and_one_without_negative_numbers_ends_at_0() {
    let value = State::new(1_usize);
    let mut window = Window::sized(Stepper::new(value), 120.0, 40.0);

    click_center(&mut window, 16.0, 13.0);
    assert_eq!(value.get(), 0);

    let access = access_of(&window, 120.0, 40.0);
    let stepper = access
        .nodes
        .iter()
        .find(|node| node.info.role == AccessRole::Stepper)
        .expect("a stepper");

    assert_eq!(stepper.info.minimum, Some(0.0));
    assert_eq!(stepper.info.maximum, None);
    click_center(&mut window, 16.0, 13.0);
    assert_eq!(value.get(), 0);

    // That end is one that it wraps to, and holds what is given for the other.
    let value = State::new(0_usize);
    let mut window = Window::sized(Stepper::new(value).max(5).wrap(true), 120.0, 40.0);

    click_center(&mut window, 16.0, 13.0);
    assert_eq!(value.get(), 5);
    click_center(&mut window, 48.0, 13.0);
    assert_eq!(value.get(), 0);

    let window = Window::sized(Stepper::new(value).max(-5), 120.0, 40.0);
    let access = access_of(&window, 120.0, 40.0);
    let ends = access.nodes.iter().find_map(|node| {
        (node.info.role == AccessRole::Stepper).then_some((node.info.minimum, node.info.maximum))
    });

    assert_eq!(ends, Some((Some(0.0), Some(0.0))));

    // A whole number goes in whole steps.
    let value = State::new(0_i32);
    let mut window = Window::sized(Stepper::new(value).step(0.4), 120.0, 40.0);

    click_center(&mut window, 48.0, 13.0);
    assert_eq!(value.get(), 1);

    // The step keeps the digits of `f64`.
    let value = State::new(0.0_f64);
    let mut window = Window::sized(Stepper::new(value).step(0.1).max(0.25), 120.0, 40.0);

    click_center(&mut window, 48.0, 13.0);
    assert_eq!(value.get(), 0.1);
    click_center(&mut window, 48.0, 13.0);
    click_center(&mut window, 48.0, 13.0);
    assert_eq!(value.get(), 0.25);
}

#[test]
fn radio_picker_style_selects_on_click_and_navigates_with_arrow_keys() {
    let choice = State::new(0i32);
    let picker = Picker::new(choice, [(0, "Low"), (1, "Medium"), (2, "High")])
        .style(RadioPickerStyle::new());

    let mut window = Window::sized(picker, 200.0, 120.0);
    let access = access_of(&window, 200.0, 120.0);
    assert!(
        access
            .nodes
            .iter()
            .any(|node| node.info.role == AccessRole::ListBox),
        "expected ListBox role on radio picker"
    );
    assert_eq!(
        access
            .nodes
            .iter()
            .filter(|node| node.info.role == AccessRole::ListBoxOption)
            .count(),
        3
    );

    // Focus the first radio option and press Down/Up to cycle selection.
    press_tab(&mut window);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Down));
    assert_eq!(choice.get(), 1);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Down));
    assert_eq!(choice.get(), 2);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Down));
    assert_eq!(choice.get(), 0, "arrow navigation wraps around");
}

#[test]
fn disclosure_group_toggles_visibility_and_only_mounts_content_while_expanded() {
    let expanded = State::new(false);
    let group =
        DisclosureGroup::new("Advanced", expanded).content(Text::new("Secret").frame(80.0, 40.0));

    let mut window = Window::sized(group, 200.0, 160.0);
    let collapsed_height = window.tree.frame(window.root).expect("placed").height;

    // Click the header to expand.
    click_center(&mut window, 40.0, 12.0);
    window.frame();
    window.relayout();
    assert!(expanded.get());
    let expanded_height = window.tree.frame(window.root).expect("placed").height;
    assert!(
        expanded_height >= collapsed_height + 35.0,
        "expanded {expanded_height} should include 40pt content over collapsed {collapsed_height}"
    );

    // Click the header again to collapse.
    click_center(&mut window, 40.0, 12.0);
    window.frame();
    window.relayout();
    assert!(!expanded.get());
    let after_collapse = window.tree.frame(window.root).expect("placed").height;
    assert!((after_collapse - collapsed_height).abs() < 1.0);
}

#[test]
fn tab_view_mounts_only_the_active_tab_switches_on_click_and_keys_and_sets_tab_role() {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Pane {
        First,
        Second,
    }

    let selected = State::new(Pane::First);
    let tabs = TabView::new(selected).placement(TabPlacement::Top).tabs([
        Tab::new(Pane::First, "First")
            .content(Text::new("Pane One"))
            .into_view(),
        Tab::new(Pane::Second, "Second")
            .content(Text::new("Pane Two"))
            .into_view(),
    ]);

    let mut window = Window::sized(tabs, 300.0, 200.0);
    let access = access_of(&window, 300.0, 200.0);
    assert_eq!(
        access
            .nodes
            .iter()
            .filter(|node| node.info.role == AccessRole::Tab)
            .count(),
        2
    );
    assert!(
        access
            .nodes
            .iter()
            .any(|node| node.info.label == "Pane One")
    );
    assert!(
        !access
            .nodes
            .iter()
            .any(|node| node.info.label == "Pane Two")
    );

    // Focus tab strip and press Right to switch to Second tab.
    press_tab(&mut window);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Right));
    window.frame();
    window.relayout();
    assert_eq!(selected.get(), Pane::Second);

    let access_after = access_of(&window, 300.0, 200.0);
    assert!(
        access_after
            .nodes
            .iter()
            .any(|node| node.info.label == "Pane Two")
    );
    assert!(
        !access_after
            .nodes
            .iter()
            .any(|node| node.info.label == "Pane One")
    );
}

#[test]
fn leading_tab_view_clamps_its_sidebar_to_tab_content_width() {
    let selected = State::new(0i32);
    let tabs = TabView::new(selected)
        .placement(TabPlacement::Leading)
        .tabs([
            Tab::new(0, "Short").content(Text::new("Body")).into_view(),
            Tab::new(1, "Longer Tab")
                .content(Text::new("Other"))
                .into_view(),
        ]);

    let window = Window::sized(tabs, 600.0, 300.0);
    let children = window.tree.children(window.root);
    assert_eq!(children.len(), 3, "strip, divider, content");

    let strip_frame = window.tree.frame(children[0]).expect("strip frame");
    let content_frame = window.tree.frame(children[2]).expect("content frame");

    assert!(
        strip_frame.width > 40.0 && strip_frame.width < 180.0,
        "vertical tab strip should fit its labels, not split 50/50: {strip_frame:?}"
    );
    assert!(
        content_frame.width > 400.0,
        "tab content should get the remaining width: {content_frame:?}"
    );
}
