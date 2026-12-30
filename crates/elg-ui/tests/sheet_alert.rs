//! Window-modal overlays: `.sheet(...)` and `.alert(...)` scrim interception, card click
//! isolation, Escape dismissal, and alert action execution.

mod common;

use common::Window;
use elg_geometry::Alignment;
use elg_paint::Color;
use elg_platform::{Key, PointerButton};
use elg_reactive::State;
use elg_ui::{
    AlertAction, EventExt, KeyEvent, KeyKind, LayoutExt, OverlayExt, PointerKind, PopupMotion,
    Rectangle, ShapeExt, View, ZStack, window_layer,
};
use std::cell::Cell;
use std::rc::Rc;

fn layered(view: View) -> Window {
    Window::sized(
        window_layer(
            ZStack::new()
                .alignment(Alignment::TOP_LEADING)
                .child(Rectangle.fill(Color::WHITE))
                .child(view),
        ),
        400.0,
        300.0,
    )
}

fn click(window: &mut Window, x: f32, y: f32) {
    window.button(PointerKind::Down, x, y, PointerButton::Left, 1);
    window.button(PointerKind::Up, x, y, PointerButton::Left, 1);
}

fn press_escape(window: &mut Window) {
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Escape));
}

fn step(window: &mut Window) {
    window.frame();
    window.relayout();
    window.changed();
}

#[test]
fn a_sheet_blocks_clicks_behind_it_and_dismisses_on_scrim_click_and_escape() {
    let presented = State::new(true);
    let behind_clicks = Rc::new(Cell::new(0u32));
    let card_clicks = Rc::new(Cell::new(0u32));

    let behind = behind_clicks.clone();
    let card = card_clicks.clone();
    let content = Rectangle
        .fill(Color::rgb(0.9, 0.9, 0.9))
        .frame(400.0, 300.0)
        .on_click(move |_| behind.set(behind.get() + 1))
        .sheet_with(
            presented,
            move || {
                let card = card.clone();
                Rectangle
                    .fill(Color::WHITE)
                    .frame(120.0, 80.0)
                    .on_click(move |_| card.set(card.get() + 1))
            },
            |options| options.motion(PopupMotion::none()),
        );

    let mut window = layered(content);
    step(&mut window);

    // Clicking inside the centered sheet card (center of 400x300 is 200, 150) hits the card and
    // does NOT dismiss the sheet or click through to the background.
    click(&mut window, 200.0, 150.0);
    step(&mut window);
    assert!(presented.get());
    assert_eq!(card_clicks.get(), 1);
    assert_eq!(behind_clicks.get(), 0);

    // Clicking on the scrim at (10, 10) dismisses the sheet and still blocks the background.
    click(&mut window, 10.0, 10.0);
    step(&mut window);
    assert!(!presented.get());
    assert_eq!(behind_clicks.get(), 0);

    // Once closed, clicking (10, 10) reaches the background normally.
    click(&mut window, 10.0, 10.0);
    assert_eq!(behind_clicks.get(), 1);

    // Reopen and dismiss via Escape.
    presented.set(true);
    step(&mut window);
    assert!(presented.get());
    press_escape(&mut window);
    step(&mut window);
    assert!(!presented.get());
}

#[test]
fn a_sheet_with_scrim_dismiss_disabled_stays_open_when_scrim_is_clicked() {
    let presented = State::new(true);
    let behind_clicks = Rc::new(Cell::new(0u32));
    let behind = behind_clicks.clone();

    let content = Rectangle
        .fill(Color::WHITE)
        .frame(400.0, 300.0)
        .on_click(move |_| behind.set(behind.get() + 1))
        .sheet_with(
            presented,
            || Rectangle.fill(Color::WHITE).frame(100.0, 60.0),
            |options| options.dismiss_on_scrim(false).motion(PopupMotion::none()),
        );

    let mut window = layered(content);
    step(&mut window);

    click(&mut window, 10.0, 10.0);
    step(&mut window);
    assert!(presented.get(), "scrim click must not dismiss");
    assert_eq!(
        behind_clicks.get(),
        0,
        "scrim must still block clicks behind"
    );
}

#[test]
fn an_alert_ignores_scrim_clicks_and_dismisses_on_escape_and_action() {
    let presented = State::new(true);
    let confirmed = Rc::new(Cell::new(false));
    let flag = confirmed.clone();

    let content = Rectangle.fill(Color::WHITE).frame(400.0, 300.0).alert_with(
        presented,
        "Delete item?",
        move |options| {
            let flag = flag.clone();
            options
                .message("This cannot be undone.")
                .action(AlertAction::cancel("Cancel"))
                .action(AlertAction::destructive("Delete", move || flag.set(true)))
                .motion(PopupMotion::none())
        },
    );

    let mut window = layered(content);
    step(&mut window);

    // Scrim click must not dismiss an alert.
    click(&mut window, 10.0, 10.0);
    step(&mut window);
    assert!(presented.get());
    assert!(!confirmed.get());

    // Escape dismisses the alert without running the destructive action.
    press_escape(&mut window);
    step(&mut window);
    assert!(!presented.get());
    assert!(!confirmed.get());
}

#[test]
fn a_button_of_an_alert_can_show_any_view() {
    let presented = State::new(true);
    let confirmed = Rc::new(Cell::new(false));
    let flag = confirmed.clone();
    let content = Rectangle.fill(Color::WHITE).frame(400.0, 300.0).alert_with(
        presented,
        "Delete item?",
        move |options| {
            let flag = flag.clone();

            options
                .action(AlertAction::destructive(
                    Rectangle.fill(Color::BLACK).frame(17.0, 17.0),
                    move || flag.set(true),
                ))
                .motion(PopupMotion::none())
        },
    );
    let mut window = layered(content);

    step(&mut window);

    let icon = window
        .shape_of(17.0, 17.0)
        .expect("the view of the button is shown");

    click(&mut window, icon.x + 5.0, icon.y + 5.0);
    step(&mut window);

    assert!(confirmed.get());
    assert!(!presented.get());
}

#[test]
fn a_sheet_is_as_large_as_it_is_told() {
    let presented = State::new(true);
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let content = Rectangle.frame(400.0, 300.0).sheet_with(
        presented,
        move || {
            let clicks = counted.clone();

            Rectangle
                .fill(Color::WHITE)
                .on_click(move |_| clicks.set(clicks.get() + 1))
        },
        |options| {
            options
                .motion(PopupMotion::none())
                .padded(false)
                .width(200)
                .height(400)
                .max_height(100)
        },
    );
    let mut window = layered(content);

    step(&mut window);

    // In the middle of 400 by 300, 200 wide and 100 high: just inside each of its sides.
    for (x, y) in [
        (102.0, 150.0),
        (298.0, 150.0),
        (200.0, 102.0),
        (200.0, 198.0),
    ] {
        click(&mut window, x, y);
        step(&mut window);
    }

    assert_eq!(clicks.get(), 4);
    assert!(presented.get());

    click(&mut window, 200.0, 98.0);
    step(&mut window);
    assert!(!presented.get());
}
