//! Default values: what an event, a pose and a tray entry are before anything is set.

use eleganceui::platform::TrayMenuItem;
use eleganceui::prelude::*;

#[test]
fn tray_menu_items_are_enabled_by_default() {
    assert!(TrayMenuItem::default().enabled);
    assert!(
        TrayMenuItem {
            title: "Quit".into(),
            ..Default::default()
        }
        .enabled
    );
    assert!(TrayMenuItem::separator().enabled);
    assert!(TrayMenuItem::new("Open", || {}).enabled);
    assert!(!TrayMenuItem::new("Open", || {}).enabled(false).enabled);
}

#[test]
fn a_default_pose_is_the_view_in_place() {
    let pose = Pose::default();

    assert_eq!(
        (pose.opacity, pose.scale_x, pose.x, pose.y),
        (1.0, 1.0, 0.0, 0.0)
    );
}

#[test]
fn events_default_to_a_single_click_of_the_left_button() {
    assert_eq!(PointerEvent::default().click_count, 1);
    assert_eq!(ClickEvent::default().click_count, 1);
    assert_eq!(PointerEvent::default().kind, PointerKind::Move);
    assert_eq!(PointerEvent::default().button, PointerButton::Left);
    assert_eq!(ClickEvent::default().button, PointerButton::Left);
}
