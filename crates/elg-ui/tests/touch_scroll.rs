//! Touch-drag scrolling, momentum coasting, rubber-band overscroll, nested scroll disambiguation,
//! and coexistence with buttons, sliders, list rows, text fields, and selectable text.

mod common;

use common::Window;
use elg_animation::set_frame_time;
use elg_geometry::{Axis, Point, Size};
use elg_paint::Color;
use elg_platform::{Modifiers, PointerButton, PointerSource};
use elg_reactive::{Scope, State, computed, flush_effects};
use elg_render::display::{Command, Scene};
use elg_ui::{
    Button, EventExt, ForEach, HSplitView, HStack, LayoutExt, LazyVStack, NumberInput, Placement,
    PointerKind, RangeSlider, Rectangle, ScrollAxes, ScrollPosition, ScrollView, ShapeExt, Slider,
    Text, TextArea, TextField, VStack, build_frame,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const BLUE: Color = Color::new(0.0, 0.48, 1.0, 1.0);
const GRAY: Color = Color::new(0.5, 0.5, 0.5, 1.0);
const RED: Color = Color::new(1.0, 0.23, 0.19, 1.0);
const GREEN: Color = Color::new(0.2, 0.78, 0.35, 1.0);

fn touch_down(window: &mut Window, x: f32, y: f32) -> bool {
    window.events.pointer_button_with_source(
        PointerKind::Down,
        Point::new(x, y),
        PointerButton::Left,
        1,
        Modifiers::default(),
        PointerSource::Touch,
    )
}

fn touch_move(window: &mut Window, x: f32, y: f32) -> bool {
    window.events.pointer_moved_with_source(
        Point::new(x, y),
        Modifiers::default(),
        PointerSource::Touch,
    )
}

fn touch_up(window: &mut Window, x: f32, y: f32) -> bool {
    window.events.pointer_button_with_source(
        PointerKind::Up,
        Point::new(x, y),
        PointerButton::Left,
        1,
        Modifiers::default(),
        PointerSource::Touch,
    )
}

fn touch_cancel(window: &mut Window, x: f32, y: f32) -> bool {
    window
        .events
        .pointer_cancel(Point::new(x, y), PointerButton::Left, PointerSource::Touch)
}

fn scroll_offset_in(scene: &Scene) -> Option<Point> {
    fn find(commands: &[Command]) -> Option<Point> {
        for cmd in commands {
            match cmd {
                Command::Scroll(s) => return Some(s.offset),
                Command::Clip(c) => {
                    if let Some(o) = find(&c.children) {
                        return Some(o);
                    }
                }
                Command::Layer(l) => {
                    if let Some(o) = find(&l.children) {
                        return Some(o);
                    }
                }
                _ => {}
            }
        }

        None
    }

    find(&scene.commands)
}

fn paint_offset(window: &Window) -> (Point, bool) {
    let frame = build_frame(
        &window.tree,
        window.root,
        Size::new(200.0, 200.0),
        1.0,
        Color::WHITE,
    );
    let offset = scroll_offset_in(&frame.scene).unwrap_or_default();

    (offset, frame.animating)
}

#[test]
fn finger_drag_scrolls_vertically_while_mouse_and_pen_drags_do_not() {
    set_frame_time(0.0);

    let pos = ScrollPosition::new();
    let view = ScrollView::new(Rectangle.fill(BLUE).frame(200.0, 800.0))
        .position(pos.clone())
        .frame(200.0, 200.0);
    let mut window = Window::sized(view, 200.0, 200.0);

    // Mouse drag does not scroll ScrollView.
    window.events.pointer_button_with_source(
        PointerKind::Down,
        Point::new(100.0, 150.0),
        PointerButton::Left,
        1,
        Modifiers::default(),
        PointerSource::Mouse,
    );
    window.events.pointer_moved_with_source(
        Point::new(100.0, 50.0),
        Modifiers::default(),
        PointerSource::Mouse,
    );
    window.events.pointer_button_with_source(
        PointerKind::Up,
        Point::new(100.0, 50.0),
        PointerButton::Left,
        1,
        Modifiers::default(),
        PointerSource::Mouse,
    );
    flush_effects();
    assert_eq!(pos.offset().y, 0.0);

    // Pen drag also stays mouse-like (does not drag-scroll).
    window.events.pointer_button_with_source(
        PointerKind::Down,
        Point::new(100.0, 150.0),
        PointerButton::Left,
        1,
        Modifiers::default(),
        PointerSource::Pen,
    );
    window.events.pointer_moved_with_source(
        Point::new(100.0, 50.0),
        Modifiers::default(),
        PointerSource::Pen,
    );
    window.events.pointer_button_with_source(
        PointerKind::Up,
        Point::new(100.0, 50.0),
        PointerButton::Left,
        1,
        Modifiers::default(),
        PointerSource::Pen,
    );
    flush_effects();
    assert_eq!(pos.offset().y, 0.0);

    // Finger drag past slop scrolls 1:1.
    set_frame_time(1.0);
    touch_down(&mut window, 100.0, 150.0);
    set_frame_time(1.02);
    touch_move(&mut window, 100.0, 140.0);
    set_frame_time(1.04);
    touch_move(&mut window, 100.0, 90.0);
    set_frame_time(1.20);
    touch_up(&mut window, 100.0, 90.0);
    flush_effects();

    assert!(
        (pos.offset().y - 50.0).abs() < 1.0,
        "expected ~50pt scroll, got {}",
        pos.offset().y
    );

    set_frame_time(0.0);
}

#[test]
fn finger_tap_activates_button_and_finger_drag_cancels_button_and_scrolls() {
    set_frame_time(0.0);

    let clicks = Rc::new(Cell::new(0usize));
    let c = clicks.clone();
    let pos = ScrollPosition::new();
    let content = VStack::new()
        .spacing(0.0)
        .child(Button::new("Tap me", move || c.set(c.get() + 1)).frame(180.0, 60.0))
        .child(Rectangle.fill(GRAY).frame(180.0, 600.0));
    let mut window = Window::sized(
        ScrollView::new(content)
            .position(pos.clone())
            .frame(200.0, 200.0),
        200.0,
        200.0,
    );

    // Small finger jitter (< 8pt slop) still clicks the button.
    set_frame_time(1.0);
    touch_down(&mut window, 100.0, 30.0);
    set_frame_time(1.02);
    touch_move(&mut window, 102.0, 33.0);
    set_frame_time(1.04);
    touch_up(&mut window, 102.0, 33.0);
    flush_effects();
    assert_eq!(clicks.get(), 1);
    assert_eq!(pos.offset().y, 0.0);

    // Dragging past slop cancels the button press (no click) and scrolls.
    set_frame_time(2.0);
    touch_down(&mut window, 100.0, 30.0);
    set_frame_time(2.02);
    touch_move(&mut window, 100.0, 15.0);
    set_frame_time(2.04);
    touch_move(&mut window, 100.0, 0.0);
    set_frame_time(2.20);
    touch_up(&mut window, 100.0, 0.0);
    flush_effects();
    assert_eq!(clicks.get(), 1, "scroll drag must cancel button press");
    assert!(pos.offset().y > 10.0);

    set_frame_time(0.0);
}

#[test]
fn finger_flick_coasts_with_momentum_and_touchdown_catches_without_clicking_button() {
    set_frame_time(0.0);

    let clicks = Rc::new(Cell::new(0usize));
    let c = clicks.clone();
    let pos = ScrollPosition::new();
    let content = VStack::new()
        .spacing(0.0)
        .child(Button::new("Top", move || c.set(c.get() + 1)).frame(180.0, 200.0))
        .child(Rectangle.fill(GRAY).frame(180.0, 1800.0));
    let mut window = Window::sized(
        ScrollView::new(content)
            .position(pos.clone())
            .frame(200.0, 200.0),
        200.0,
        200.0,
    );

    // Fast upward flick.
    set_frame_time(1.00);
    touch_down(&mut window, 100.0, 180.0);
    set_frame_time(1.01);
    touch_move(&mut window, 100.0, 165.0);
    set_frame_time(1.03);
    touch_move(&mut window, 100.0, 115.0);
    set_frame_time(1.04);
    touch_up(&mut window, 100.0, 115.0);
    flush_effects();

    let at_release = pos.offset().y;

    // Advance clock: momentum should coast further and ask for frames.
    set_frame_time(1.14);
    let (coasted, animating) = paint_offset(&window);
    assert!(animating, "coasting should keep requesting frames");
    assert!(
        coasted.y > at_release + 80.0,
        "expected momentum coast beyond {at_release}, got {}",
        coasted.y
    );

    // Touch down while coasting fast catches the list without clicking the button underneath.
    touch_down(&mut window, 100.0, 50.0);
    touch_up(&mut window, 100.0, 50.0);
    flush_effects();
    assert_eq!(
        clicks.get(),
        0,
        "catching fast scroll must not click button"
    );

    let caught_at = pos.offset().y;
    set_frame_time(1.50);
    let (after_catch, _) = paint_offset(&window);
    assert!(
        (after_catch.y - caught_at).abs() < 1.0,
        "caught scroll should stay stopped"
    );

    set_frame_time(0.0);
}

#[test]
fn pulling_past_edge_rubber_bands_and_snaps_back_on_release() {
    set_frame_time(0.0);

    let pos = ScrollPosition::new();
    let mut window = Window::sized(
        ScrollView::new(Rectangle.fill(BLUE).frame(200.0, 600.0))
            .position(pos.clone())
            .frame(200.0, 200.0),
        200.0,
        200.0,
    );

    // Pull down while already at y = 0.0 -> rubber-bands into negative visual offset.
    set_frame_time(1.00);
    touch_down(&mut window, 100.0, 50.0);
    set_frame_time(1.02);
    touch_move(&mut window, 100.0, 62.0);
    set_frame_time(1.04);
    touch_move(&mut window, 100.0, 162.0);

    let (pulled, _) = paint_offset(&window);
    assert!(
        pulled.y < -20.0 && pulled.y > -100.0,
        "expected rubber-band negative visual offset, got {}",
        pulled.y
    );

    // Release -> spring snaps back smoothly to 0.0.
    set_frame_time(1.15);
    touch_up(&mut window, 100.0, 162.0);

    let mut t = 1.15;
    for _ in 0..120 {
        t += 1.0 / 60.0;
        set_frame_time(t);
        let (_, anim) = paint_offset(&window);
        if !anim {
            break;
        }
    }

    let (settled, _) = paint_offset(&window);
    assert!(
        settled.y.abs() < 0.5,
        "expected spring snap-back to 0.0, got {}",
        settled.y
    );

    set_frame_time(0.0);
}

#[test]
fn nested_scroll_views_disambiguate_orthogonal_axes_and_hand_off_at_edge() {
    set_frame_time(0.0);

    // 1. Horizontal ScrollView nested inside Vertical ScrollView.
    let outer_pos = ScrollPosition::new();
    let inner_pos = ScrollPosition::new();
    let carousel = ScrollView::new(Rectangle.fill(RED).frame(600.0, 100.0))
        .axes(ScrollAxes::Horizontal)
        .position(inner_pos.clone())
        .frame(200.0, 100.0);
    let page = VStack::new()
        .spacing(0.0)
        .child(carousel)
        .child(Rectangle.fill(BLUE).frame(200.0, 600.0));
    let mut window = Window::sized(
        ScrollView::new(page)
            .position(outer_pos.clone())
            .frame(200.0, 200.0),
        200.0,
        200.0,
    );

    // Horizontal finger drag over carousel scrolls inner horizontal ScrollView only.
    set_frame_time(1.0);
    touch_down(&mut window, 150.0, 50.0);
    set_frame_time(1.02);
    touch_move(&mut window, 138.0, 50.0);
    set_frame_time(1.04);
    touch_move(&mut window, 98.0, 50.0);
    set_frame_time(1.20);
    touch_up(&mut window, 98.0, 50.0);
    flush_effects();
    assert!(inner_pos.offset().x > 30.0);
    assert_eq!(outer_pos.offset().y, 0.0);

    // Vertical finger drag starting over the horizontal carousel scrolls outer vertical ScrollView.
    set_frame_time(2.0);
    touch_down(&mut window, 100.0, 80.0);
    set_frame_time(2.02);
    touch_move(&mut window, 100.0, 68.0);
    set_frame_time(2.04);
    touch_move(&mut window, 100.0, 28.0);
    set_frame_time(2.20);
    touch_up(&mut window, 100.0, 28.0);
    flush_effects();
    assert!(outer_pos.offset().y > 30.0);

    // 2. Vertical ScrollView nested inside Vertical ScrollView: hands off at top edge.
    let outer_v = ScrollPosition::new();
    let inner_v = ScrollPosition::new();
    let inner_list = ScrollView::new(Rectangle.fill(GREEN).frame(200.0, 400.0))
        .position(inner_v.clone())
        .frame(200.0, 100.0);
    let outer_content = VStack::new()
        .spacing(0.0)
        .child(Rectangle.fill(GRAY).frame(200.0, 100.0))
        .child(inner_list)
        .child(Rectangle.fill(GRAY).frame(200.0, 400.0));
    let mut window2 = Window::sized(
        ScrollView::new(outer_content)
            .position(outer_v.clone())
            .frame(200.0, 200.0),
        200.0,
        200.0,
    );
    outer_v.scroll_to_offset(Point::new(0.0, 100.0));
    window2.relayout();
    flush_effects();

    // Inner list is at y = 0..100 in viewport, and inner_v is at its top edge (0.0).
    // Pulling down hands off to outer_v (scrolling outer_v back toward 0).
    set_frame_time(3.0);
    touch_down(&mut window2, 100.0, 30.0);
    set_frame_time(3.02);
    touch_move(&mut window2, 100.0, 42.0);
    set_frame_time(3.04);
    touch_move(&mut window2, 100.0, 92.0);
    set_frame_time(3.20);
    touch_up(&mut window2, 100.0, 92.0);
    flush_effects();
    assert_eq!(inner_v.offset().y, 0.0);
    assert!(
        outer_v.offset().y < 60.0,
        "expected outer scroll view to take over, got {}",
        outer_v.offset().y
    );

    set_frame_time(0.0);
}

#[test]
fn vertical_touch_scroll_over_slider_and_range_slider_does_not_mutate_values() {
    set_frame_time(0.0);

    let scope = Scope::new();
    let (mut window, pos, slider_val, range_val) = scope.run(|| {
        let slider_val = State::new(0.5f32);
        let range_val = State::new(0.2f32..=0.8f32);
        let pos = ScrollPosition::new();
        let content = VStack::new()
            .spacing(8.0)
            .child(Slider::new(slider_val).frame(180.0, 32.0))
            .child(RangeSlider::new(range_val).frame(180.0, 32.0))
            .child(Rectangle.fill(GRAY).frame(180.0, 600.0));
        let window = Window::sized(
            ScrollView::new(content)
                .position(pos.clone())
                .frame(200.0, 200.0),
            200.0,
            200.0,
        );

        (window, pos, slider_val, range_val)
    });

    // Vertical finger drag starting right on the Slider scrolls without changing slider_val.
    set_frame_time(1.0);
    touch_down(&mut window, 150.0, 16.0);
    set_frame_time(1.02);
    touch_move(&mut window, 150.0, 4.0);
    set_frame_time(1.04);
    touch_move(&mut window, 150.0, -30.0);
    set_frame_time(1.20);
    touch_up(&mut window, 150.0, -30.0);
    flush_effects();

    assert_eq!(
        slider_val.get(),
        0.5,
        "vertical scroll must not mutate slider"
    );
    assert!(pos.offset().y > 20.0);

    // Scroll back to top and drag horizontally on the Slider -> slider adjusts without scrolling.
    pos.scroll_to_top();
    window.relayout();
    flush_effects();

    set_frame_time(2.0);
    touch_down(&mut window, 90.0, 16.0);
    set_frame_time(2.02);
    touch_move(&mut window, 140.0, 16.0);
    set_frame_time(2.04);
    touch_up(&mut window, 140.0, 16.0);
    flush_effects();

    assert!(
        slider_val.get() > 0.65,
        "horizontal touch drag should move slider"
    );
    assert_eq!(pos.offset().y, 0.0);

    // Vertical finger drag starting over RangeSlider scrolls without mutating range_val.
    set_frame_time(3.0);
    touch_down(&mut window, 90.0, 56.0);
    set_frame_time(3.02);
    touch_move(&mut window, 90.0, 44.0);
    set_frame_time(3.04);
    touch_move(&mut window, 90.0, 10.0);
    set_frame_time(3.20);
    touch_up(&mut window, 90.0, 10.0);
    flush_effects();

    assert_eq!(range_val.get(), 0.2..=0.8);
    assert!(pos.offset().y > 20.0);

    drop(window);
    drop(scope);
    set_frame_time(0.0);
}

#[test]
fn touch_scroll_over_text_field_selectable_text_disabled_button_and_list_row() {
    set_frame_time(0.0);

    let scope = Scope::new();
    let (mut window, pos, selected, hovered_count) = scope.run(|| {
        let draft = State::new(String::from("hello"));
        let items = State::new(vec!["Row 1", "Row 2", "Row 3"]);
        let selected = State::new(None::<usize>);
        let hovered_count = Rc::new(Cell::new(0usize));
        let hc = hovered_count.clone();
        let pos = ScrollPosition::new();
        let content = VStack::new()
            .spacing(0.0)
            .child(TextField::new("Name", draft).frame(180.0, 36.0))
            .child(
                Text::new("Selectable paragraph")
                    .selectable(true)
                    .frame(180.0, 36.0),
            )
            .child(
                Button::new("Disabled", || {})
                    .disabled(true)
                    .frame(180.0, 36.0),
            )
            .child(
                VStack::new()
                    .spacing(0.0)
                    .child(ForEach::new(
                        items,
                        |s| s.len(),
                        move |s| {
                            let hc = hc.clone();
                            Text::new(*s)
                                .frame(180.0, 36.0)
                                .on_hover_change(move |_| hc.set(hc.get() + 1))
                        },
                    ))
                    .selection(selected),
            )
            .child(Rectangle.fill(GRAY).frame(180.0, 600.0));
        let window = Window::sized(
            ScrollView::new(content)
                .position(pos.clone())
                .frame(200.0, 200.0),
            200.0,
            200.0,
        );

        (window, pos, selected, hovered_count)
    });

    // 1. Touch scroll starting on TextField scrolls without focusing the field.
    set_frame_time(1.0);
    touch_down(&mut window, 50.0, 18.0);
    set_frame_time(1.02);
    touch_move(&mut window, 50.0, 6.0);
    set_frame_time(1.04);
    touch_move(&mut window, 50.0, -24.0);
    set_frame_time(1.20);
    touch_up(&mut window, 50.0, -24.0);
    flush_effects();
    assert!(pos.offset().y > 20.0);
    assert!(
        window.focus.focused().is_none(),
        "touch scroll must not focus TextField"
    );

    // Touch tap on TextField focuses it.
    pos.scroll_to_top();
    window.relayout();
    flush_effects();
    set_frame_time(2.0);
    touch_down(&mut window, 50.0, 18.0);
    set_frame_time(2.02);
    touch_up(&mut window, 50.0, 18.0);
    flush_effects();
    assert!(
        window.focus.focused().is_some(),
        "touch tap should focus TextField"
    );

    // 2. Touch scroll starting on selectable Text scrolls.
    set_frame_time(3.0);
    touch_down(&mut window, 50.0, 54.0);
    set_frame_time(3.02);
    touch_move(&mut window, 50.0, 42.0);
    set_frame_time(3.04);
    touch_move(&mut window, 50.0, 12.0);
    set_frame_time(3.20);
    touch_up(&mut window, 50.0, 12.0);
    flush_effects();
    assert!(pos.offset().y > 20.0);

    // 3. Touch scroll starting on disabled Button still scrolls.
    pos.scroll_to_top();
    window.relayout();
    flush_effects();
    set_frame_time(4.0);
    touch_down(&mut window, 50.0, 90.0);
    set_frame_time(4.02);
    touch_move(&mut window, 50.0, 78.0);
    set_frame_time(4.04);
    touch_move(&mut window, 50.0, 48.0);
    set_frame_time(4.20);
    touch_up(&mut window, 50.0, 48.0);
    flush_effects();
    assert!(pos.offset().y > 20.0);

    // 4. Touch scroll starting on a List row does not select it, and triggers no hover.
    pos.scroll_to_top();
    window.relayout();
    flush_effects();
    set_frame_time(5.0);
    touch_down(&mut window, 50.0, 126.0);
    set_frame_time(5.02);
    touch_move(&mut window, 50.0, 114.0);
    set_frame_time(5.04);
    touch_move(&mut window, 50.0, 84.0);
    set_frame_time(5.20);
    touch_up(&mut window, 50.0, 84.0);
    flush_effects();
    assert!(pos.offset().y > 20.0);
    assert_eq!(selected.get(), None, "touch scroll must not select row");
    assert_eq!(hovered_count.get(), 0, "touch must not trigger hover");

    // Touch tap selects the row.
    pos.scroll_to_top();
    window.relayout();
    flush_effects();
    set_frame_time(6.0);
    touch_down(&mut window, 50.0, 126.0);
    set_frame_time(6.02);
    touch_up(&mut window, 50.0, 126.0);
    flush_effects();
    assert!(selected.get().is_some(), "touch tap should select row");

    drop(window);
    drop(scope);
    set_frame_time(0.0);
}

#[test]
fn pointer_cancel_aborts_button_press_and_scroll_momentum() {
    set_frame_time(0.0);

    let clicks = Rc::new(Cell::new(0usize));
    let c = clicks.clone();
    let pos = ScrollPosition::new();
    let content = VStack::new()
        .spacing(0.0)
        .child(Button::new("Press", move || c.set(c.get() + 1)).frame(180.0, 60.0))
        .child(Rectangle.fill(GRAY).frame(180.0, 800.0));
    let mut window = Window::sized(
        ScrollView::new(content)
            .position(pos.clone())
            .frame(200.0, 200.0),
        200.0,
        200.0,
    );

    // Cancel during button press does not click.
    set_frame_time(1.0);
    touch_down(&mut window, 50.0, 30.0);
    touch_cancel(&mut window, 50.0, 30.0);
    flush_effects();
    assert_eq!(clicks.get(), 0);

    // Cancel mid-flick stops without launching momentum.
    set_frame_time(2.0);
    touch_down(&mut window, 100.0, 160.0);
    set_frame_time(2.01);
    touch_move(&mut window, 100.0, 145.0);
    set_frame_time(2.02);
    touch_move(&mut window, 100.0, 105.0);
    set_frame_time(2.03);
    touch_cancel(&mut window, 100.0, 105.0);
    flush_effects();

    let at_cancel = pos.offset().y;
    set_frame_time(2.50);
    let (later, _) = paint_offset(&window);
    assert!(
        (later.y - at_cancel).abs() < 1.0,
        "cancelled drag must not coast with momentum"
    );

    set_frame_time(0.0);
}

#[test]
fn lazy_vstack_materializes_rows_during_touch_momentum_coasting() {
    set_frame_time(0.0);

    let built = Rc::new(RefCell::new(Vec::<usize>::new()));
    let b = built.clone();
    let scope = Scope::new();
    let (mut window, pos) = scope.run(|| {
        let items = State::new((0usize..100).collect::<Vec<_>>());
        let pos = ScrollPosition::new();
        let list = LazyVStack::new(ForEach::new(
            items,
            |i| *i,
            move |i| {
                b.borrow_mut().push(*i);
                Rectangle.fill(BLUE).frame(180.0, 40.0)
            },
        ));
        let window = Window::sized(
            ScrollView::new(list)
                .position(pos.clone())
                .frame(200.0, 200.0),
            200.0,
            200.0,
        );

        (window, pos)
    });

    let max_initial = *built.borrow().iter().max().unwrap_or(&0);
    assert!(max_initial < 20, "only initial rows should be materialized");

    // Fast upward flick -> coast across frames -> later rows materialize.
    set_frame_time(1.00);
    touch_down(&mut window, 100.0, 180.0);
    set_frame_time(1.01);
    touch_move(&mut window, 100.0, 165.0);
    set_frame_time(1.03);
    touch_move(&mut window, 100.0, 105.0);
    set_frame_time(1.04);
    touch_up(&mut window, 100.0, 105.0);
    flush_effects();

    let mut t = 1.04;
    for _ in 0..40 {
        t += 1.0 / 60.0;
        set_frame_time(t);
        paint_offset(&window);
        flush_effects();
    }

    let max_after = *built.borrow().iter().max().unwrap_or(&0);
    assert!(
        max_after > max_initial + 5 && pos.offset().y > 200.0,
        "expected lazy rows to materialize during coasting (max_initial={max_initial}, max_after={max_after}, y={})",
        pos.offset().y
    );

    drop(window);
    drop(scope);
    set_frame_time(0.0);
}

#[test]
fn multiline_text_area_scrolls_internally_with_touch_drag() {
    set_frame_time(0.0);

    let scope = Scope::new();
    let mut window = scope.run(|| {
        let lines = (0..30)
            .map(|i| format!("Line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let text = State::new(lines);

        Window::sized(
            TextArea::new("Notes", text).frame(180.0, 80.0),
            200.0,
            200.0,
        )
    });

    // Caret starts at end of text (scrolled to bottom), so dragging down scrolls up.
    set_frame_time(1.0);
    touch_down(&mut window, 50.0, 20.0);
    set_frame_time(1.02);
    let redraw = touch_move(&mut window, 50.0, 60.0);
    set_frame_time(1.04);
    touch_up(&mut window, 50.0, 60.0);
    flush_effects();

    assert!(
        redraw,
        "vertical finger drag in overflowing TextArea should scroll and redraw"
    );

    // 2D ScrollView with horizontal + vertical content scrolls on both axes simultaneously.
    let pos_2d = ScrollPosition::new();
    let mut win_2d = Window::sized(
        ScrollView::new(
            HStack::new()
                .spacing(0.0)
                .child(Rectangle.fill(RED).frame(600.0, 600.0)),
        )
        .axes(ScrollAxes::Both)
        .position(pos_2d.clone())
        .frame(200.0, 200.0),
        200.0,
        200.0,
    );

    set_frame_time(2.0);
    touch_down(&mut win_2d, 150.0, 150.0);
    set_frame_time(2.02);
    touch_move(&mut win_2d, 140.0, 140.0);
    set_frame_time(2.04);
    touch_move(&mut win_2d, 100.0, 90.0);
    set_frame_time(2.20);
    touch_up(&mut win_2d, 100.0, 90.0);
    flush_effects();

    assert!(pos_2d.offset().x > 30.0 && pos_2d.offset().y > 40.0);

    drop(window);
    drop(scope);
    set_frame_time(0.0);
}

#[test]
fn revalidate_after_touch_does_not_trigger_hover_and_clears_prior_mouse_hover() {
    set_frame_time(0.0);

    let hover_state = Rc::new(Cell::new(false));
    let hs = hover_state.clone();
    let mut window = Window::sized(
        Rectangle
            .fill(BLUE)
            .frame(200.0, 200.0)
            .on_hover_change(move |inside| hs.set(inside)),
        200.0,
        200.0,
    );

    // Mouse enters -> hovered becomes true.
    window.events.pointer_moved(Point::new(100.0, 100.0));
    flush_effects();
    assert!(hover_state.get());

    // Touch arrives -> clears hover and marks pointer_inside = false so revalidate() stays unhovered.
    set_frame_time(1.0);
    touch_down(&mut window, 100.0, 100.0);
    touch_up(&mut window, 100.0, 100.0);
    flush_effects();
    assert!(!hover_state.get(), "touch should clear stale mouse hover");

    window.events.revalidate();
    flush_effects();
    assert!(
        !hover_state.get(),
        "revalidate after touch must not re-trigger hover"
    );

    set_frame_time(0.0);
}

#[test]
fn vertical_touch_scroll_over_hsplit_divider_and_number_input_disambiguates_axes() {
    set_frame_time(0.0);

    let scope = Scope::new();
    let (mut window, pos, left_width, number) = scope.run(|| {
        let left_width = State::new(Some(100.0f32));
        let number = State::new(50.0f64);
        let pos = ScrollPosition::new();
        let split = HSplitView::new()
            .pane(Rectangle.fill(BLUE).pane_size(left_width))
            .pane(Rectangle.fill(RED))
            .frame(200.0, 80.0);
        let content = VStack::new()
            .spacing(8.0)
            .child(split)
            .child(NumberInput::new(number).frame(180.0, 32.0))
            .child(Rectangle.fill(GRAY).frame(180.0, 600.0));
        let window = Window::sized(
            ScrollView::new(content)
                .position(pos.clone())
                .frame(200.0, 200.0),
            200.0,
            200.0,
        );

        (window, pos, left_width, number)
    });

    // Vertical touch drag starting right on the HSplitView divider (x = 100) scrolls vertically
    // without moving the divider.
    set_frame_time(1.0);
    touch_down(&mut window, 100.0, 40.0);
    set_frame_time(1.02);
    touch_move(&mut window, 100.0, 28.0);
    set_frame_time(1.04);
    touch_move(&mut window, 100.0, 0.0);
    set_frame_time(1.20);
    touch_up(&mut window, 100.0, 0.0);
    flush_effects();
    assert_eq!(
        left_width.get(),
        Some(100.0),
        "vertical touch scroll must not drag horizontal split divider"
    );
    assert!(pos.offset().y > 20.0);

    // Scroll back to top and drag horizontally on the divider -> divider moves, scroll stays 0.
    pos.scroll_to_top();
    window.relayout();
    flush_effects();

    set_frame_time(2.0);
    touch_down(&mut window, 100.0, 40.0);
    set_frame_time(2.02);
    touch_move(&mut window, 130.0, 40.0);
    set_frame_time(2.04);
    touch_up(&mut window, 130.0, 40.0);
    flush_effects();
    assert!(
        left_width.get().unwrap_or(0.0) > 120.0,
        "horizontal touch drag should move horizontal split divider"
    );
    assert_eq!(pos.offset().y, 0.0);

    // Vertical touch drag over NumberInput (y = 88..120) scrolls without scrubbing number.
    set_frame_time(3.0);
    touch_down(&mut window, 90.0, 104.0);
    set_frame_time(3.02);
    touch_move(&mut window, 90.0, 92.0);
    set_frame_time(3.04);
    touch_move(&mut window, 90.0, 50.0);
    set_frame_time(3.20);
    touch_up(&mut window, 90.0, 50.0);
    flush_effects();
    assert_eq!(
        number.get(),
        50.0,
        "vertical touch scroll must not scrub NumberInput"
    );
    assert!(pos.offset().y > 30.0);

    // Scroll back to top and drag horizontally on NumberInput -> scrubs value without scrolling.
    pos.scroll_to_top();
    window.relayout();
    flush_effects();

    set_frame_time(4.0);
    touch_down(&mut window, 90.0, 104.0);
    set_frame_time(4.02);
    touch_move(&mut window, 130.0, 104.0);
    set_frame_time(4.04);
    touch_up(&mut window, 130.0, 104.0);
    flush_effects();
    assert!(
        number.get() > 50.0,
        "horizontal touch drag should scrub NumberInput"
    );
    assert_eq!(pos.offset().y, 0.0);

    drop(window);
    drop(scope);
    set_frame_time(0.0);
}

#[test]
fn slightly_diagonal_drag_in_overflowing_textarea_scrolls_internally_without_focusing() {
    set_frame_time(0.0);

    let scope = Scope::new();
    let (mut window, outer_pos) = scope.run(|| {
        let lines = (0..30)
            .map(|i| format!("Line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let text = State::new(lines);
        let outer_pos = ScrollPosition::new();
        let content = VStack::new()
            .spacing(0.0)
            .child(TextArea::new("Notes", text).frame(180.0, 80.0))
            .child(Rectangle.fill(GRAY).frame(180.0, 600.0));
        let window = Window::sized(
            ScrollView::new(content)
                .position(outer_pos.clone())
                .frame(200.0, 200.0),
            200.0,
            200.0,
        );

        (window, outer_pos)
    });

    // Slightly diagonal downward drag: dx=4, dy=7.5 -> hypot=8.5 >= 8.0, |dy| >= |dx|.
    // TextArea starts at bottom and can scroll up, so it must claim internal scroll before the
    // outer ScrollView and must not focus TextArea on lift.
    set_frame_time(1.0);
    touch_down(&mut window, 50.0, 20.0);
    set_frame_time(1.02);
    let redraw = touch_move(&mut window, 54.0, 27.5);
    set_frame_time(1.04);
    touch_move(&mut window, 54.0, 55.0);
    set_frame_time(1.06);
    touch_up(&mut window, 54.0, 55.0);
    flush_effects();

    assert!(redraw, "TextArea should lock internal touch scroll");
    assert_eq!(
        outer_pos.offset().y,
        0.0,
        "outer ScrollView should not steal internal TextArea scroll"
    );
    assert!(
        window.focus.focused().is_none(),
        "internal TextArea scroll must not focus TextArea on release"
    );

    drop(window);
    drop(scope);
    set_frame_time(0.0);
}

#[test]
fn touch_drag_off_text_field_in_non_scrollable_container_does_not_focus() {
    set_frame_time(0.0);

    let scope = Scope::new();
    let mut window = scope.run(|| {
        let draft = State::new(String::from("hello"));
        let view = VStack::new()
            .spacing(0.0)
            .child(TextField::new("Name", draft).frame(180.0, 36.0))
            .child(Rectangle.fill(GRAY).frame(180.0, 164.0));

        Window::sized(view, 200.0, 200.0)
    });

    set_frame_time(1.0);
    touch_down(&mut window, 50.0, 18.0);
    set_frame_time(1.02);
    touch_move(&mut window, 50.0, 120.0);
    set_frame_time(1.04);
    touch_up(&mut window, 50.0, 120.0);
    flush_effects();

    assert!(
        window.focus.focused().is_none(),
        "dragging finger off TextField and lifting outside must not focus it"
    );

    drop(window);
    drop(scope);
    set_frame_time(0.0);
}

/// A list of 600 rows of 47 that a finger drags to near its end and holds, or lets go of there. Then the four rows above
/// what shows are gone from it: they become 0 high. Where the first row that shows is on the screen before and after,
/// and where the last row ends once nothing moves any more.
fn rows_above_shrink_under_a_finger(let_go: bool) -> (f32, f32, f32) {
    fn on_screen(window: &Window) -> Vec<(i32, f32)> {
        let commands = window.tree.paint(window.root, 1.0).commands;
        let Command::Scroll(scroll) = &commands[0] else {
            panic!("{:?}", commands[0]);
        };

        (scroll.children.iter())
            .filter_map(|command| match command {
                Command::Rect(row) => Some((row.rect.width as i32, row.rect.y - scroll.offset.y)),
                _ => None,
            })
            .filter(|(_, y)| *y > -47.0)
            .collect()
    }

    fn refresh(window: &mut Window) {
        window.frame();
        window.relayout();
    }

    set_frame_time(0.0);

    let gone = State::new(0..0);
    let rows = ForEach::new(
        (1..=600).collect::<Vec<i32>>(),
        |row| *row,
        move |row| {
            let row = *row;
            let height = computed(move || match gone.get().contains(&row) {
                true => 0.0,
                false => 47.0,
            });

            // Rows are told apart by their width.
            Rectangle.fill(BLUE).frame(row as f32, height)
        },
    );
    let mut window = Window::sized(
        ScrollView::new(LazyVStack::new(rows).spacing(0.0)),
        600.0,
        600.0,
    );
    let mut scroll = elg_ui::ScrollEvent::new(Point::new(5.0, 5.0), 0.0, 27300.0);

    scroll.precise = true;
    refresh(&mut window);
    window.events.scroll(scroll);
    refresh(&mut window);

    // 300 points are left: 280 of them are dragged, and it coasts through the rest if it is let go of.
    set_frame_time(1.0);
    touch_down(&mut window, 300.0, 500.0);
    set_frame_time(1.01);
    touch_move(&mut window, 300.0, 480.0);
    set_frame_time(1.03);
    touch_move(&mut window, 300.0, 200.0);

    if let_go {
        set_frame_time(1.05);
        touch_up(&mut window, 300.0, 200.0);
        set_frame_time(1.06);
    }

    refresh(&mut window);

    let (first, before) = on_screen(&window)[0];

    gone.set(first - 4..first);
    refresh(&mut window);

    let (_, after) = (on_screen(&window).into_iter())
        .find(|(row, _)| *row == first)
        .unwrap_or((first, f32::NAN));

    if !let_go {
        set_frame_time(1.07);
        touch_up(&mut window, 300.0, 200.0);
    }

    for frame in 0..120 {
        set_frame_time(1.1 + f64::from(frame) / 60.0);
        refresh(&mut window);
        on_screen(&window);
    }

    let end = (on_screen(&window).into_iter())
        .find(|(row, _)| *row == 600)
        .map_or(f32::NAN, |(_, y)| y + 47.0);

    set_frame_time(0.0);

    (before, after, end)
}

#[test]
fn a_finger_keeps_its_row_as_rows_above_shrink_at_the_end_of_a_list() {
    let (before, after, end) = rows_above_shrink_under_a_finger(false);

    // What is drawn is at whole pixels.
    assert!((before - after).abs() <= 0.5, "{before} -> {after}");
    assert!((end - 600.0).abs() <= 0.5, "the end is at {end}");
}

#[test]
fn a_list_that_coasts_comes_to_its_end_as_rows_above_shrink() {
    let (before, after, end) = rows_above_shrink_under_a_finger(true);

    assert!((before - after).abs() <= 0.5, "{before} -> {after}");
    assert!((end - 600.0).abs() <= 0.5, "the end is at {end}");
}

#[test]
fn a_vertical_slider_takes_a_touch_along_it_and_leaves_one_across_it() {
    let value = State::new(0.5_f32);
    let mut window = Window::sized(Slider::new(value).axis(Axis::Vertical), 40.0, 220.0);

    touch_down(&mut window, 10.0, 110.0);
    touch_move(&mut window, 35.0, 100.0);
    touch_move(&mut window, 39.0, 98.0);
    assert_eq!(value.get(), 0.5);
    touch_up(&mut window, 60.0, 98.0);
    assert_eq!(value.get(), 0.5);

    touch_down(&mut window, 10.0, 110.0);
    touch_move(&mut window, 12.0, 60.0);
    assert!((value.get() - 0.75).abs() < 0.01, "{}", value.get());
    touch_up(&mut window, 12.0, 60.0);
}
