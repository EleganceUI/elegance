//! Dynamic tab reconciliation and scrollable tab strip tests for `TabView`.

mod common;

use common::Window;
use elg_animation::set_frame_time;
use elg_geometry::{Point, Rect, Size};
use elg_platform::{Key, Modifiers, PointerButton, PointerSource};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    AccessRole, AccessTree, Component, DisplayList, ElementId, Environment, EnvironmentExt,
    EnvironmentKey, EnvironmentValues, ForEach, IntoView, KeyEvent, KeyKind, LayoutExt,
    LifecycleExt, PointerKind, Prop, Rectangle, ScrollEvent, ScrollPosition, ScrollView, ShapeExt,
    Tab, TabBar, TabBarConfiguration, TabConfiguration, TabItem, TabPlacement, TabStyle, TabView,
    Text, TextField, TextInputEvent, VStack, View, build_accessibility_tree,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn refresh(window: &mut Window) {
    window.frame();
    elg_reactive::run_lifecycle_actions();
    window.relayout();
}

fn updatable(
    version: State<u32>,
    width: f32,
    height: f32,
    make: impl Fn(u32) -> View + 'static,
) -> Window {
    let items = Prop::from_fn(move || vec![(1_u32, version.get())]);

    Window::sized(
        VStack::new().spacing(0.0).child(ForEach::new(
            items,
            |item| item.0,
            move |item| make(item.1),
        )),
        width,
        height,
    )
}

fn first_row(window: &Window) -> ElementId {
    let fragment = window.tree.children(window.root)[0];
    let slot = window.tree.children(fragment)[0];

    if window.tree.name(slot) == Some("Transition") {
        window.tree.children(slot)[0]
    } else {
        slot
    }
}

fn find_by_name(window: &Window, root: ElementId, target: &str) -> Option<ElementId> {
    if window.tree.name(root) == Some(target) {
        return Some(root);
    }

    for child in window.tree.children(root) {
        if let Some(found) = find_by_name(window, child, target) {
            return Some(found);
        }
    }

    None
}

fn access_of(window: &Window, width: f32, height: f32) -> AccessTree {
    build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        Size::new(width, height),
        window.focus.focused(),
    )
}

fn type_text(window: &mut Window, text: &str) {
    window
        .events
        .text_input(&TextInputEvent::Commit(text.to_owned()));
}

fn paint_window(window: &Window) -> DisplayList {
    window.tree.paint(window.root, 1.0)
}

fn key_down(window: &mut Window, key: Key) {
    window.events.key(KeyEvent::new(KeyKind::Down, key));
}

fn drawn_rect(window: &Window, id: ElementId) -> Rect {
    let frame = window.tree.frame(id).expect("element placed");
    let shift = window.tree.drawn_shift(id);

    frame.translated(shift.x, shift.y)
}

fn strip_and_scroll(window: &Window, root: ElementId) -> (ElementId, ElementId) {
    let strip = find_by_name(window, root, "TabStrip").expect("TabStrip mounted");
    let mut above = window.tree.parent(strip);

    while let Some(ancestor) = above {
        if window.tree.name(ancestor) == Some("ScrollView") {
            return (strip, ancestor);
        }

        above = window.tree.parent(ancestor);
    }

    panic!("TabStrip should be inside a ScrollView");
}

fn tab_button_at(window: &Window, strip: ElementId, index: usize) -> ElementId {
    window.tree.children(strip)[index]
}

fn is_rect_inside_horizontal(inner: Rect, outer: Rect) -> bool {
    inner.x >= outer.x - 1.0 && inner.max_x() <= outer.max_x() + 1.0
}

fn is_rect_inside_vertical(inner: Rect, outer: Rect) -> bool {
    inner.y >= outer.y - 1.0 && inner.max_y() <= outer.max_y() + 1.0
}

fn touch_drag(window: &mut Window, from: Point, to: Point, steps: usize, start_time: f64) {
    set_frame_time(start_time);
    window.events.pointer_button_with_source(
        PointerKind::Down,
        from,
        PointerButton::Left,
        1,
        Modifiers::default(),
        PointerSource::Touch,
    );

    for step in 1..=steps {
        let t = step as f32 / steps as f32;
        let p = Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        set_frame_time(start_time + 0.016 * step as f64);
        window
            .events
            .pointer_moved_with_source(p, Modifiers::default(), PointerSource::Touch);
    }

    set_frame_time(start_time + 0.016 * (steps as f64 + 1.0));
    window.events.pointer_button_with_source(
        PointerKind::Up,
        to,
        PointerButton::Left,
        1,
        Modifiers::default(),
        PointerSource::Touch,
    );
    window.frame();
    window.relayout();
}

struct StatefulPane {
    id: i32,
    placeholder: String,
    text: State<String>,
    scroll_pos: ScrollPosition,
    mounts: Rc<Cell<u32>>,
    disposals: Rc<Cell<u32>>,
}

impl Component for StatefulPane {
    fn body(&self) -> impl IntoView {
        let initialized = State::new(false);

        if !initialized.peek() {
            initialized.set(true);
            self.mounts.set(self.mounts.get() + 1);
        }

        let _ = self.id;
        let disposals = self.disposals.clone();

        VStack::new()
            .spacing(4.0)
            .child(TextField::new(self.placeholder.clone(), self.text))
            .child(
                ScrollView::new(Rectangle.fill(elg_paint::Color::WHITE).frame(180.0, 400.0))
                    .position(self.scroll_pos.clone())
                    .frame(180.0, 80.0),
            )
            .into_view()
            .on_disappear(move || disposals.set(disposals.get() + 1))
    }
}

#[test]
fn adding_closing_and_reordering_tabs_preserves_open_tab_state_scroll_and_focus() {
    let version = State::new(0_u32);
    let selected = State::new(2_i32);
    let text = State::new(String::new());
    let scroll_pos = ScrollPosition::new();
    let mounts = Rc::new(Cell::new(0_u32));
    let disposals = Rc::new(Cell::new(0_u32));
    let tab_lists: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(vec![1, 2, 3]));

    let lists_in = tab_lists.clone();
    let scroll_in = scroll_pos.clone();
    let mounts_in = mounts.clone();
    let disposals_in = disposals.clone();

    let mut window = updatable(version, 360.0, 220.0, move |v| {
        let mut tv = TabView::new(selected);

        for &id in lists_in.borrow().iter() {
            let content: View = if id == 2 {
                StatefulPane {
                    id,
                    placeholder: format!("Edit v{v}"),
                    text,
                    scroll_pos: scroll_in.clone(),
                    mounts: mounts_in.clone(),
                    disposals: disposals_in.clone(),
                }
                .into_view()
            } else {
                Text::new(format!("Body {id}")).into_view()
            };

            tv = tv.tab(id, format!("Tab {id}"), content);
        }

        tv.into_view()
    });

    let tabs_id = first_row(&window);
    let field_id = find_by_name(&window, window.root, "TextField").expect("active tab TextField");
    let field_frame = window.tree.frame(field_id).expect("field placed");

    window.click(
        field_frame.x + 10.0,
        field_frame.y + field_frame.height * 0.5,
    );
    refresh(&mut window);
    assert_eq!(window.focus.focused(), Some(field_id));

    type_text(&mut window, "abc");
    scroll_pos.scroll_to_offset(Point::new(0.0, 80.0), false);
    refresh(&mut window);
    assert_eq!(mounts.get(), 1);
    assert_eq!(disposals.get(), 0);
    assert!((scroll_pos.offset().y - 80.0).abs() < 1.0);

    // 1. Add tabs before and after the open tab (tab 2 moves from index 1 to index 3).
    *tab_lists.borrow_mut() = vec![10, 11, 1, 2, 3, 12];
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), tabs_id, "TabView kept in place");
    assert_eq!(
        find_by_name(&window, window.root, "TextField"),
        Some(field_id),
        "open tab TextField preserved when tabs added before/after"
    );
    assert_eq!(window.focus.focused(), Some(field_id), "focus preserved");
    assert_eq!(mounts.get(), 1, "open tab component not remounted");
    assert_eq!(disposals.get(), 0);
    assert!(
        (scroll_pos.offset().y - 80.0).abs() < 1.0,
        "scroll position preserved"
    );

    type_text(&mut window, "d");
    refresh(&mut window);
    assert_eq!(text.get(), "abcd");

    // 2. Close tabs before and after the open tab (tab 2 moves from index 3 to index 1).
    *tab_lists.borrow_mut() = vec![11, 2];
    version.set(2);
    refresh(&mut window);

    assert_eq!(first_row(&window), tabs_id);
    assert_eq!(
        find_by_name(&window, window.root, "TextField"),
        Some(field_id),
        "open tab TextField preserved when other tabs closed"
    );
    assert_eq!(window.focus.focused(), Some(field_id));
    assert_eq!(mounts.get(), 1);
    assert!((scroll_pos.offset().y - 80.0).abs() < 1.0);

    type_text(&mut window, "e");
    refresh(&mut window);
    assert_eq!(text.get(), "abcde");

    // 3. Reorder tabs (tab 2 moves from index 1 to index 0).
    *tab_lists.borrow_mut() = vec![2, 11];
    version.set(3);
    refresh(&mut window);

    assert_eq!(first_row(&window), tabs_id);
    assert_eq!(
        find_by_name(&window, window.root, "TextField"),
        Some(field_id),
        "open tab TextField preserved when tabs reordered"
    );
    assert_eq!(window.focus.focused(), Some(field_id));
    assert_eq!(mounts.get(), 1);
    assert!((scroll_pos.offset().y - 80.0).abs() < 1.0);

    type_text(&mut window, "f");
    refresh(&mut window);
    assert_eq!(text.get(), "abcdef");

    // 4. Click the reordered second tab (tab 11 at index 1) to verify button actions updated.
    let (strip, _) = strip_and_scroll(&window, window.root);
    let tab11_rect = drawn_rect(&window, tab_button_at(&window, strip, 1));
    window.click(
        tab11_rect.x + tab11_rect.width * 0.5,
        tab11_rect.y + tab11_rect.height * 0.5,
    );
    refresh(&mut window);

    assert_eq!(selected.get(), 11);
    assert_eq!(disposals.get(), 1, "previous tab scope disposed on switch");
    let access = access_of(&window, 360.0, 220.0);
    assert!(access.nodes.iter().any(|n| n.info.label == "Body 11"));

    // 5. Switch back to tab 2, then close tab 2 itself -> its scope disposes and content unmounts.
    selected.set(2);
    refresh(&mut window);
    assert_eq!(mounts.get(), 2);

    *tab_lists.borrow_mut() = vec![11];
    version.set(4);
    refresh(&mut window);

    assert_eq!(
        disposals.get(),
        2,
        "closing the open tab disposes its scope"
    );
    assert_eq!(find_by_name(&window, window.root, "TextField"), None);
}

struct SimpleCustomTabStyle;

impl TabStyle for SimpleCustomTabStyle {
    fn make_body(&self, tab: TabConfiguration) -> View {
        tab.label()
    }

    fn make_bar(&self, bar: TabBarConfiguration) -> View {
        VStack::new()
            .spacing(4.0)
            .child(bar.tabs())
            .child(Rectangle.fill(elg_paint::Color::BLACK).frame(20.0, 4.0))
            .into_view()
    }
}

#[test]
fn a_custom_tab_style_preserves_open_tab_state_and_focus_across_dynamic_tab_changes() {
    let version = State::new(0_u32);
    let selected = State::new(2_i32);
    let text = State::new(String::new());
    let tab_lists: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(vec![1, 2]));
    let lists_in = tab_lists.clone();

    let mut window = updatable(version, 320.0, 200.0, move |_| {
        let mut tv = TabView::new(selected).style(SimpleCustomTabStyle);

        for &id in lists_in.borrow().iter() {
            let content: View = if id == 2 {
                TextField::new("Input", text).into_view()
            } else {
                Text::new(format!("Custom {id}")).into_view()
            };

            tv = tv.tab(id, format!("C{id}"), content);
        }

        tv.into_view()
    });

    let field_id = find_by_name(&window, window.root, "TextField").expect("TextField");
    let frame = window.tree.frame(field_id).expect("placed");
    window.click(frame.x + 10.0, frame.y + frame.height * 0.5);
    refresh(&mut window);
    type_text(&mut window, "hi");
    refresh(&mut window);

    // Prepend and append tabs with a custom style.
    *tab_lists.borrow_mut() = vec![0, 1, 2, 3];
    version.set(1);
    refresh(&mut window);

    assert_eq!(
        find_by_name(&window, window.root, "TextField"),
        Some(field_id),
        "custom style keeps active tab content mounted"
    );
    assert_eq!(window.focus.focused(), Some(field_id));

    type_text(&mut window, "!");
    refresh(&mut window);
    assert_eq!(text.get(), "hi!");

    let access = access_of(&window, 320.0, 200.0);
    assert!(access.nodes.iter().any(|n| n.info.label == "C0"));
    assert!(access.nodes.iter().any(|n| n.info.label == "C3"));
}

#[test]
fn fitting_tab_view_has_no_scrollbar_and_preserves_layout_for_all_placements() {
    for placement in [
        TabPlacement::Top,
        TabPlacement::Bottom,
        TabPlacement::Leading,
        TabPlacement::Trailing,
    ] {
        let selected = State::new(0_i32);
        let tabs = TabView::new(selected).placement(placement).tabs([
            Tab::new(0, "Alpha")
                .content(Text::new("Body A"))
                .into_view(),
            Tab::new(1, "Beta").content(Text::new("Body B")).into_view(),
            Tab::new(2, "Gamma")
                .content(Text::new("Body C"))
                .into_view(),
        ]);

        let mut window = Window::sized(tabs, 500.0, 300.0);
        let children = window.tree.children(window.root);
        assert_eq!(
            children.len(),
            3,
            "strip, divider, content for {placement:?}"
        );

        let (strip, scroll_id) = strip_and_scroll(&window, window.root);
        let scroll_frame = window.tree.frame(scroll_id).expect("scroll placed");
        let strip_frame = window.tree.frame(strip).expect("strip placed");

        if placement.is_horizontal() {
            assert!(
                (scroll_frame.width - 500.0).abs() < 1.0,
                "{placement:?} horizontal strip fills width: {scroll_frame:?}"
            );
            assert!(
                scroll_frame.height > 20.0 && scroll_frame.height < 60.0,
                "{placement:?} horizontal strip fits button height: {scroll_frame:?}"
            );
            assert!(
                strip_frame.width < scroll_frame.width,
                "{placement:?} tabs fit within viewport"
            );
        } else {
            assert!(
                scroll_frame.width > 40.0 && scroll_frame.width < 180.0,
                "{placement:?} vertical strip fits widest label: {scroll_frame:?}"
            );
            assert!(
                (scroll_frame.height - 300.0).abs() < 1.0,
                "{placement:?} vertical strip fills height: {scroll_frame:?}"
            );
            assert!(
                strip_frame.height < scroll_frame.height,
                "{placement:?} tabs fit within viewport"
            );
        }

        // Hover the strip and paint: no scrollbar rect should appear when tabs fit.
        window.move_to(
            scroll_frame.x + scroll_frame.width * 0.5,
            scroll_frame.y + scroll_frame.height * 0.5,
        );
        set_frame_time(0.5);
        let display = paint_window(&window);
        let has_thumb = display.commands.iter().any(|cmd| {
            matches!(
                cmd,
                Command::Rect(rect)
                    if (rect.rect.width - 6.0).abs() < 0.5 || (rect.rect.height - 6.0).abs() < 0.5
            )
        });
        assert!(
            !has_thumb,
            "{placement:?}: fitting TabView must not paint a scrollbar thumb"
        );

        // Clicking tab 2 switches selection cleanly.
        let btn2 = drawn_rect(&window, tab_button_at(&window, strip, 2));
        window.click(btn2.x + btn2.width * 0.5, btn2.y + btn2.height * 0.5);
        refresh(&mut window);
        assert_eq!(selected.get(), 2, "{placement:?} click selected tab 2");
    }

    set_frame_time(0.0);
}

#[test]
fn overflowing_horizontal_tab_strip_scrolls_by_wheel_touch_pointer_and_keyboard() {
    for placement in [TabPlacement::Top, TabPlacement::Bottom] {
        set_frame_time(0.0);

        let selected = State::new(0_usize);
        let mut tv = TabView::new(selected).placement(placement);

        for i in 0..20_usize {
            tv = tv.tab(i, format!("Tab {i:02}"), Text::new(format!("Pane {i:02}")));
        }

        let mut window = Window::sized(tv, 300.0, 200.0);
        let (strip, scroll_id) = strip_and_scroll(&window, window.root);
        let viewport = window.tree.frame(scroll_id).expect("scroll frame");
        let content_frame = window.tree.frame(strip).expect("strip frame");

        assert!(
            (viewport.width - 300.0).abs() < 1.0,
            "{placement:?} viewport clamped to window width: {viewport:?}"
        );
        assert!(
            content_frame.width > 900.0,
            "{placement:?} 20 tabs overflow viewport: {content_frame:?}"
        );

        // Last tab starts offscreen to the right.
        let last_initial = drawn_rect(&window, tab_button_at(&window, strip, 19));
        assert!(
            last_initial.x > viewport.max_x(),
            "{placement:?} tab 19 starts offscreen: {last_initial:?} vs {viewport:?}"
        );

        // 1. Mouse wheel (vertical notches) scrolls the horizontal tab strip right.
        let strip_mid = Point::new(
            viewport.x + viewport.width * 0.5,
            viewport.y + viewport.height * 0.5,
        );
        let wheel = ScrollEvent::new(strip_mid, 0.0, 450.0);
        window.events.scroll(wheel);
        set_frame_time(0.5);
        window.frame();

        let shift_after_wheel = window.tree.drawn_shift(tab_button_at(&window, strip, 0)).x;
        assert!(
            shift_after_wheel < -200.0,
            "{placement:?} wheel scrolled strip horizontally: {shift_after_wheel}"
        );

        // Find a tab that is now inside the viewport and click it.
        let visible_mid = (0..20_usize)
            .find(|&i| {
                i > 0
                    && is_rect_inside_horizontal(
                        drawn_rect(&window, tab_button_at(&window, strip, i)),
                        viewport,
                    )
            })
            .expect("some middle tab visible after wheel scroll");
        let mid_rect = drawn_rect(&window, tab_button_at(&window, strip, visible_mid));
        window.click(
            mid_rect.x + mid_rect.width * 0.5,
            mid_rect.y + mid_rect.height * 0.5,
        );
        refresh(&mut window);
        assert_eq!(
            selected.get(),
            visible_mid,
            "{placement:?} wheel-revealed tab clickable"
        );

        // 2. Touch drag scrolls further right.
        let shift_before_touch = window.tree.drawn_shift(tab_button_at(&window, strip, 0)).x;
        touch_drag(
            &mut window,
            Point::new(viewport.max_x() - 30.0, viewport.y + viewport.height * 0.5),
            Point::new(viewport.x + 30.0, viewport.y + viewport.height * 0.5),
            6,
            1.0,
        );
        set_frame_time(3.0);
        paint_window(&window);
        let shift_after_touch = window.tree.drawn_shift(tab_button_at(&window, strip, 0)).x;
        assert!(
            shift_after_touch < shift_before_touch - 100.0,
            "{placement:?} touch drag scrolled right: {shift_before_touch} -> {shift_after_touch}"
        );

        // 3. Pointer scrollbar thumb drag reaches the final tab (tab 19).
        window.move_to(viewport.x + 50.0, viewport.y + viewport.height * 0.5);
        set_frame_time(3.5);
        paint_window(&window);

        let thumb_y = viewport.max_y() - 5.0;
        let display = paint_window(&window);
        let thumb_rect = display
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                Command::Rect(rect)
                    if (rect.rect.height - 6.0).abs() < 0.5
                        && rect.rect.y >= viewport.y
                        && rect.rect.max_y() <= viewport.max_y() =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .expect("horizontal scrollbar thumb drawn when overflowing and hovered");

        window.button(
            PointerKind::Down,
            thumb_rect.x + thumb_rect.width * 0.5,
            thumb_y,
            PointerButton::Left,
            1,
        );
        window.move_to(viewport.max_x() - 4.0, thumb_y);
        window.button(
            PointerKind::Up,
            viewport.max_x() - 4.0,
            thumb_y,
            PointerButton::Left,
            1,
        );
        set_frame_time(4.0);
        window.frame();

        let tab19_rect = drawn_rect(&window, tab_button_at(&window, strip, 19));
        assert!(
            is_rect_inside_horizontal(tab19_rect, viewport),
            "{placement:?} scrollbar drag reached tab 19: {tab19_rect:?} vs {viewport:?}"
        );
        window.click(
            tab19_rect.x + tab19_rect.width * 0.5,
            tab19_rect.y + tab19_rect.height * 0.5,
        );
        refresh(&mut window);
        assert_eq!(selected.get(), 19);

        // 4. Keyboard navigation wraps from tab 19 -> tab 0 and scrolls tab 0 back into sight,
        // then End jumps to tab 19 and scrolls it into sight.
        key_down(&mut window, Key::Tab);
        // Ensure focus is inside the tab strip before sending arrows.
        let tab19_btn = tab_button_at(&window, strip, 19);
        if let Some(focusable) = window.focus.first_focusable(tab19_btn) {
            window.focus.focus(Some(focusable), true, true);
        }

        key_down(&mut window, Key::Right);
        refresh(&mut window);
        set_frame_time(5.0);
        paint_window(&window);

        assert_eq!(selected.get(), 0, "{placement:?} Right wraps 19 -> 0");
        let tab0_rect = drawn_rect(&window, tab_button_at(&window, strip, 0));
        assert!(
            is_rect_inside_horizontal(tab0_rect, viewport),
            "{placement:?} keyboard wrap revealed tab 0: {tab0_rect:?} vs {viewport:?}"
        );

        // Walk forward with Right across multiple tabs into the overflow region.
        for expected in 1..=12_usize {
            key_down(&mut window, Key::Right);
            refresh(&mut window);
            assert_eq!(selected.get(), expected);
        }

        set_frame_time(6.0);
        paint_window(&window);
        let tab12_rect = drawn_rect(&window, tab_button_at(&window, strip, 12));
        assert!(
            is_rect_inside_horizontal(tab12_rect, viewport),
            "{placement:?} keyboard Right revealed tab 12: {tab12_rect:?} vs {viewport:?}"
        );
    }

    set_frame_time(0.0);
}

#[test]
fn overflowing_vertical_tab_strip_scrolls_by_wheel_touch_pointer_and_keyboard() {
    for placement in [TabPlacement::Leading, TabPlacement::Trailing] {
        set_frame_time(0.0);

        let selected = State::new(0_usize);
        let mut tv = TabView::new(selected).placement(placement);

        for i in 0..20_usize {
            tv = tv.tab(i, format!("Item {i:02}"), Text::new(format!("Pane {i:02}")));
        }

        let mut window = Window::sized(tv, 400.0, 140.0);
        let (strip, scroll_id) = strip_and_scroll(&window, window.root);
        let viewport = window.tree.frame(scroll_id).expect("scroll frame");
        let content_frame = window.tree.frame(strip).expect("strip frame");

        assert!(
            viewport.width > 40.0 && viewport.width < 180.0,
            "{placement:?} vertical strip stays narrow: {viewport:?}"
        );
        assert!(
            (viewport.height - 140.0).abs() < 1.0,
            "{placement:?} vertical strip clamped to window height: {viewport:?}"
        );
        assert!(
            content_frame.height > 500.0,
            "{placement:?} 20 tabs overflow vertical viewport: {content_frame:?}"
        );

        let last_initial = drawn_rect(&window, tab_button_at(&window, strip, 19));
        assert!(
            last_initial.y > viewport.max_y(),
            "{placement:?} tab 19 starts offscreen below: {last_initial:?} vs {viewport:?}"
        );

        // 1. Mouse wheel scrolls the vertical strip down.
        let strip_mid = Point::new(
            viewport.x + viewport.width * 0.5,
            viewport.y + viewport.height * 0.5,
        );
        window
            .events
            .scroll(ScrollEvent::new(strip_mid, 0.0, 260.0));
        set_frame_time(0.5);
        window.frame();

        let visible_mid = (0..20_usize)
            .find(|&i| {
                i > 0
                    && is_rect_inside_vertical(
                        drawn_rect(&window, tab_button_at(&window, strip, i)),
                        viewport,
                    )
            })
            .expect("some middle vertical tab visible after wheel scroll");
        let mid_rect = drawn_rect(&window, tab_button_at(&window, strip, visible_mid));
        window.click(
            mid_rect.x + mid_rect.width * 0.5,
            mid_rect.y + mid_rect.height * 0.5,
        );
        refresh(&mut window);
        assert_eq!(selected.get(), visible_mid);

        // 2. Touch drag scrolls further down.
        let shift_before = window.tree.drawn_shift(tab_button_at(&window, strip, 0)).y;
        touch_drag(
            &mut window,
            Point::new(viewport.x + viewport.width * 0.5, viewport.max_y() - 15.0),
            Point::new(viewport.x + viewport.width * 0.5, viewport.y + 15.0),
            6,
            1.0,
        );
        set_frame_time(3.0);
        paint_window(&window);
        let shift_after = window.tree.drawn_shift(tab_button_at(&window, strip, 0)).y;
        assert!(
            shift_after < shift_before - 50.0,
            "{placement:?} touch drag scrolled down: {shift_before} -> {shift_after}"
        );

        // 3. Pointer scrollbar thumb drag reaches the final tab (tab 19).
        window.move_to(viewport.x + viewport.width * 0.5, viewport.y + 30.0);
        set_frame_time(3.5);
        let display = paint_window(&window);
        let thumb_rect = display
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                Command::Rect(rect)
                    if (rect.rect.width - 6.0).abs() < 0.5
                        && rect.rect.x >= viewport.x
                        && rect.rect.max_x() <= viewport.max_x() =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .expect("vertical scrollbar thumb drawn when overflowing and hovered");

        let thumb_x = thumb_rect.x + thumb_rect.width * 0.5;
        window.button(
            PointerKind::Down,
            thumb_x,
            thumb_rect.y + thumb_rect.height * 0.5,
            PointerButton::Left,
            1,
        );
        window.move_to(thumb_x, viewport.max_y() - 4.0);
        window.button(
            PointerKind::Up,
            thumb_x,
            viewport.max_y() - 4.0,
            PointerButton::Left,
            1,
        );
        set_frame_time(4.0);
        window.frame();

        let tab19_rect = drawn_rect(&window, tab_button_at(&window, strip, 19));
        assert!(
            is_rect_inside_vertical(tab19_rect, viewport),
            "{placement:?} vertical scrollbar drag reached tab 19: {tab19_rect:?} vs {viewport:?}"
        );

        // 4. Keyboard Down wraps 19 -> 0 and reveals tab 0; Down repeatedly reveals tab 10.
        selected.set(19);
        refresh(&mut window);
        let tab19_btn = tab_button_at(&window, strip, 19);
        if let Some(focusable) = window.focus.first_focusable(tab19_btn) {
            window.focus.focus(Some(focusable), true, true);
        }

        key_down(&mut window, Key::Down);
        refresh(&mut window);
        set_frame_time(5.0);
        paint_window(&window);
        assert_eq!(selected.get(), 0);
        assert!(is_rect_inside_vertical(
            drawn_rect(&window, tab_button_at(&window, strip, 0)),
            viewport
        ));

        for expected in 1..=10_usize {
            key_down(&mut window, Key::Down);
            refresh(&mut window);
            assert_eq!(selected.get(), expected);
        }

        set_frame_time(6.0);
        paint_window(&window);
        let tab10_rect = drawn_rect(&window, tab_button_at(&window, strip, 10));
        assert!(
            is_rect_inside_vertical(tab10_rect, viewport),
            "{placement:?} keyboard Down revealed tab 10: {tab10_rect:?} vs {viewport:?}"
        );
    }

    set_frame_time(0.0);
}

#[test]
fn offscreen_initial_selection_external_writes_and_prepended_tabs_keep_selected_tab_in_sight() {
    set_frame_time(0.0);

    // 1. Initial offscreen selection is visible immediately after layout without animation lag.
    let selected = State::new(18_usize);
    let mut tv = TabView::new(selected).placement(TabPlacement::Top);
    for i in 0..20_usize {
        tv = tv.tab(i, format!("Tab {i:02}"), Text::new(format!("Body {i:02}")));
    }

    let mut window = Window::sized(tv, 300.0, 200.0);
    let (strip, scroll_id) = strip_and_scroll(&window, window.root);
    let viewport = window.tree.frame(scroll_id).expect("viewport");
    let tab18_rect = drawn_rect(&window, tab_button_at(&window, strip, 18));

    assert!(
        is_rect_inside_horizontal(tab18_rect, viewport),
        "initially selected offscreen tab 18 should start in sight: {tab18_rect:?} vs {viewport:?}"
    );

    // 2. External binding write scrolls tab 0 back into sight.
    selected.set(0);
    refresh(&mut window);
    set_frame_time(1.0);
    paint_window(&window);

    let tab0_rect = drawn_rect(&window, tab_button_at(&window, strip, 0));
    assert!(
        is_rect_inside_horizontal(tab0_rect, viewport),
        "external write to tab 0 scrolls it into sight: {tab0_rect:?} vs {viewport:?}"
    );

    // 3. External binding write to tab 15 scrolls tab 15 into sight.
    selected.set(15);
    refresh(&mut window);
    set_frame_time(2.0);
    paint_window(&window);

    let tab15_rect = drawn_rect(&window, tab_button_at(&window, strip, 15));
    assert!(
        is_rect_inside_horizontal(tab15_rect, viewport),
        "external write to tab 15 scrolls it into sight: {tab15_rect:?} vs {viewport:?}"
    );

    // 4. Prepending many tabs before the open tab keeps the open tab both mounted and in sight.
    let version = State::new(0_u32);
    let dyn_selected = State::new(99_i32);
    let dyn_tabs: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(vec![98, 99]));
    let dyn_tabs_in = dyn_tabs.clone();
    let text = State::new(String::new());

    let mut dyn_window = updatable(version, 300.0, 200.0, move |_| {
        let mut tv = TabView::new(dyn_selected).placement(TabPlacement::Top);
        for &id in dyn_tabs_in.borrow().iter() {
            let body: View = if id == 99 {
                TextField::new("Open", text).into_view()
            } else {
                Text::new(format!("P{id}")).into_view()
            };
            tv = tv.tab(id, format!("Doc {id:02}"), body);
        }
        tv.into_view()
    });

    let field_id = find_by_name(&dyn_window, dyn_window.root, "TextField").expect("TextField");
    let mut next_list: Vec<i32> = (0..15).collect();
    next_list.extend([98, 99]);
    *dyn_tabs.borrow_mut() = next_list;
    version.set(1);
    refresh(&mut dyn_window);
    set_frame_time(3.0);
    paint_window(&dyn_window);

    assert_eq!(
        find_by_name(&dyn_window, dyn_window.root, "TextField"),
        Some(field_id),
        "open tab stayed mounted when 15 tabs were prepended"
    );

    let (dyn_strip, dyn_scroll) = strip_and_scroll(&dyn_window, dyn_window.root);
    let dyn_viewport = dyn_window.tree.frame(dyn_scroll).expect("viewport");
    let open_btn_rect = drawn_rect(&dyn_window, tab_button_at(&dyn_window, dyn_strip, 16));
    assert!(
        is_rect_inside_horizontal(open_btn_rect, dyn_viewport),
        "open tab stayed in sight after 15 tabs were prepended before it: {open_btn_rect:?} vs {dyn_viewport:?}"
    );

    // 5. Revealing a tab in the tab strip does not yank an outer page ScrollView.
    let outer_pos = ScrollPosition::new();
    let outer_sel = State::new(0_usize);
    let mut inner_tv = TabView::new(outer_sel).placement(TabPlacement::Top);
    for i in 0..20_usize {
        inner_tv = inner_tv.tab(i, format!("T{i:02}"), Text::new(format!("B{i:02}")));
    }
    let page = ScrollView::new(
        VStack::new()
            .spacing(0.0)
            .child(Rectangle.fill(elg_paint::Color::WHITE).frame(300.0, 260.0))
            .child(inner_tv.into_view().frame(300.0, 160.0))
            .child(Rectangle.fill(elg_paint::Color::WHITE).frame(300.0, 260.0)),
    )
    .position(outer_pos.clone());

    let mut page_window = Window::sized(page, 300.0, 200.0);
    outer_pos.scroll_to_offset(Point::new(0.0, 10.0), false);
    refresh(&mut page_window);
    assert!((outer_pos.offset().y - 10.0).abs() < 1.0);

    outer_sel.set(16);
    refresh(&mut page_window);
    set_frame_time(4.0);
    paint_window(&page_window);

    assert!(
        (outer_pos.offset().y - 10.0).abs() < 1.0,
        "revealing a tab must not scroll an enclosing page ScrollView: {:?}",
        outer_pos.offset()
    );

    set_frame_time(0.0);
}

#[test]
fn tab_view_handles_empty_and_duplicate_tab_values_without_panicking() {
    let version = State::new(0_u32);
    let selected = State::new(1_i32);
    let lists: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(Vec::new()));
    let lists_in = lists.clone();

    let mut window = updatable(version, 300.0, 200.0, move |_| {
        let mut tv = TabView::new(selected);
        for (idx, &val) in lists_in.borrow().iter().enumerate() {
            tv = tv.tab(val, format!("Tab {idx}"), Text::new(format!("Body {idx}")));
        }
        tv.into_view()
    });

    // Empty tab strip handles arrow keys without panicking.
    key_down(&mut window, Key::Right);
    key_down(&mut window, Key::Home);
    key_down(&mut window, Key::End);
    refresh(&mut window);

    // Populate with duplicate values, then clear back to empty, then repopulate.
    *lists.borrow_mut() = vec![1, 1, 2];
    version.set(1);
    refresh(&mut window);
    let access = access_of(&window, 300.0, 200.0);
    assert_eq!(
        access
            .nodes
            .iter()
            .filter(|n| n.info.role == AccessRole::Tab)
            .count(),
        3
    );

    *lists.borrow_mut() = Vec::new();
    version.set(2);
    refresh(&mut window);
    let access = access_of(&window, 300.0, 200.0);
    assert_eq!(
        access
            .nodes
            .iter()
            .filter(|n| n.info.role == AccessRole::Tab)
            .count(),
        0
    );

    *lists.borrow_mut() = vec![1, 2];
    version.set(3);
    refresh(&mut window);
    let access = access_of(&window, 300.0, 200.0);
    assert_eq!(
        access
            .nodes
            .iter()
            .filter(|n| n.info.role == AccessRole::Tab)
            .count(),
        2
    );
    assert!(access.nodes.iter().any(|n| n.info.label == "Body 0"));
}

struct ToneKey;

impl EnvironmentKey for ToneKey {
    type Value = String;

    const NAME: &'static str = "test.tone";

    fn default_value(_: &EnvironmentValues) -> String {
        "none".to_owned()
    }
}

/// A label that says which tone it is in.
struct ToneLabel;

impl Component for ToneLabel {
    fn body(&self) -> impl IntoView {
        Text::new(Environment::<ToneKey>::new().get())
    }
}

struct TonedTabStyle;

impl TabStyle for TonedTabStyle {
    fn make_body(&self, tab: TabConfiguration) -> View {
        tab.label()
    }

    fn make_bar(&self, bar: TabBarConfiguration) -> View {
        bar.tabs().environment::<ToneKey>("bright".to_owned())
    }
}

#[test]
fn a_tab_that_comes_later_is_in_what_the_style_sets_around_the_tabs_too() {
    let version = State::new(0_u32);
    let selected = State::new(0_u32);
    let mut window = updatable(version, 320.0, 200.0, move |version| {
        (0..=version)
            .fold(TabBar::new(selected).style(TonedTabStyle), |bar, tab| {
                bar.item(TabItem::new(tab).label(ToneLabel))
            })
            .into_view()
    });
    let names = |window: &Window| -> Vec<String> {
        access_of(window, 320.0, 200.0)
            .nodes
            .iter()
            .filter(|node| node.info.role == AccessRole::Tab)
            .map(|node| node.info.label.clone())
            .collect()
    };

    assert_eq!(names(&window), ["bright"]);

    for tabs in 1..=2 {
        version.set(tabs);
        refresh(&mut window);
    }

    assert_eq!(names(&window), ["bright", "bright", "bright"]);
}
