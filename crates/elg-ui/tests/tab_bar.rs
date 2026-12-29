//! A bar of tabs: what can be in it, what takes a press on it, and how it shares the room.

mod common;

use common::Window;
use elg_animation::set_frame_time;
use elg_geometry::{Rect, Size};
use elg_platform::{Key, PointerButton};
use elg_reactive::State;
use elg_ui::{
    AccessRole, AccessTree, Button, CardTabStyle, ElementId, EventExt, ForEach, HStack, IntoView,
    LayoutExt, Length, LifecycleExt, PointerKind, Prop, Rectangle, ScrollFit, ScrollPosition,
    Spacer, Tab, TabBar, TabConfiguration, TabItem, TabPlacement, TabStyle, TabView, Text,
    TextField, VStack, View, build_accessibility_tree,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 120.0;

fn refresh(window: &mut Window) {
    window.frame();
    elg_reactive::run_lifecycle_actions();
    window.relayout();
}

fn collect(window: &Window, root: ElementId, name: &str, found: &mut Vec<ElementId>) {
    if window.tree.name(root) == Some(name) {
        found.push(root);
    }

    for child in window.tree.children(root) {
        collect(window, child, name, found);
    }
}

/// Where the elements called `name` are drawn, in the order of the tree.
fn drawn(window: &Window, name: &str) -> Vec<Rect> {
    let mut found = Vec::new();

    collect(window, window.root, name, &mut found);

    found
        .into_iter()
        .map(|id| {
            let shift = window.tree.drawn_shift(id);

            window
                .tree
                .frame(id)
                .expect("placed")
                .translated(shift.x, shift.y)
        })
        .collect()
}

fn centre(rect: Rect) -> (f32, f32) {
    (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

fn click(window: &mut Window, rect: Rect) {
    let (x, y) = centre(rect);

    window.click(x, y);
    refresh(window);
}

fn access_of(window: &Window) -> AccessTree {
    build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        Size::new(WIDTH, HEIGHT),
        window.focus.focused(),
    )
}

/// The names of the tabs, and whether each is selected.
fn tabs_of(window: &Window) -> Vec<(String, bool)> {
    access_of(window)
        .nodes
        .iter()
        .filter(|node| node.info.role == AccessRole::Tab)
        .map(|node| (node.info.label.clone(), node.info.selected))
        .collect()
}

fn item(value: i32) -> TabItem {
    TabItem::new(value).label(format!("Tab {value}"))
}

/// A bar over documents, each of which can be closed, and what the bar is made of.
fn documents(docs: State<Vec<i32>>, selected: State<i32>) -> View {
    TabBar::new(selected)
        .item(ForEach::new(
            docs,
            |doc| *doc,
            move |doc| {
                let doc = *doc;

                item(doc).on_close(move || docs.update(|docs| docs.retain(|other| *other != doc)))
            },
        ))
        .into_view()
}

#[test]
fn a_button_in_a_tab_takes_its_presses_and_the_rest_of_the_tab_selects_it() {
    let selected = State::new(0);
    let closed = Rc::new(Cell::new(0));
    let closing = closed.clone();
    let tab = TabItem::new(1).label(
        HStack::new()
            .child(Text::new("Notes"))
            .child(Button::new("x", move || closing.set(closing.get() + 1))),
    );
    let bar = TabBar::new(selected).item(item(0)).item(tab);
    let mut window = Window::sized(bar, WIDTH, HEIGHT);

    let button = drawn(&window, "Button")[0];

    click(&mut window, button);

    assert_eq!(closed.get(), 1);
    assert_eq!(
        selected.get(),
        0,
        "the press on the button is not the tab's"
    );

    let tab = drawn(&window, "Tab")[1];

    window.click(tab.x + 4.0, tab.y + 4.0);
    refresh(&mut window);

    assert_eq!(selected.get(), 1);
    assert_eq!(closed.get(), 1);
}

#[test]
fn a_screen_reader_is_told_of_the_controls_in_a_tab_beside_its_name() {
    let selected = State::new(1);
    let tab = TabItem::new(1).label(
        HStack::new()
            .child(Text::new("Notes"))
            .child(Button::new("x", || {})),
    );
    let window = Window::sized(TabBar::new(selected).item(tab), WIDTH, HEIGHT);

    let access = access_of(&window);
    let tab = access
        .nodes
        .iter()
        .find(|node| node.info.role == AccessRole::Tab)
        .expect("the tab");
    let inside: Vec<&str> = access
        .nodes
        .iter()
        .filter(|node| tab.children.contains(&node.id))
        .map(|node| node.info.label.as_str())
        .collect();

    assert_eq!(tab.info.label, "Notes");
    assert!(tab.info.selected);
    assert_eq!(inside, ["x"]);
}

#[test]
fn tabs_from_a_list_and_views_among_them_are_in_one_bar_and_the_arrows_go_from_tab_to_tab() {
    let selected = State::new(1);
    let pressed = Rc::new(Cell::new(0));
    let pressing = pressed.clone();
    let bar = TabBar::new(selected)
        .item(ForEach::new(
            vec![1, 2],
            |value| *value,
            |value| item(*value),
        ))
        .item(Button::new("+", move || pressing.set(pressing.get() + 1)))
        .item(item(3).disabled(true))
        .item(item(4));
    let mut window = Window::sized(bar, WIDTH, HEIGHT);

    let first = drawn(&window, "Tab")[0];

    click(&mut window, first);
    window.press(Key::Right);
    refresh(&mut window);
    assert_eq!(selected.get(), 2);

    // Neither the button nor the disabled tab is one to go to.
    window.press(Key::Right);
    refresh(&mut window);
    assert_eq!(selected.get(), 4);

    window.press(Key::Right);
    refresh(&mut window);
    assert_eq!(selected.get(), 1, "from the last to the first");

    window.press(Key::End);
    refresh(&mut window);
    assert_eq!(selected.get(), 4);

    let button = drawn(&window, "Button")[0];

    click(&mut window, button);
    window.press(Key::Right);
    refresh(&mut window);
    assert_eq!(pressed.get(), 1);
    assert_eq!(selected.get(), 4, "the keys of the button are its own");
}

#[test]
fn a_bar_is_as_long_as_its_tabs_until_it_is_out_of_room_and_scrolls_then() {
    set_frame_time(0.0);

    let docs = State::new(vec![1, 2]);
    let selected = State::new(1);
    let row = HStack::new()
        .spacing(0.0)
        .child(documents(docs, selected))
        .child(Button::new("+", || {}))
        .child(Spacer::new());
    let mut window = Window::sized(VStack::new().child(row).child(Spacer::new()), WIDTH, HEIGHT);

    let last = drawn(&window, "Tab")[1];
    let add = drawn(&window, "Button")[0];

    assert!(
        (add.x - last.max_x()).abs() < 1.0,
        "the button is right after the last tab: {last:?} {add:?}"
    );

    docs.set((1..30).collect());
    refresh(&mut window);

    let bar = drawn(&window, "ScrollView")[0];
    let add = drawn(&window, "Button")[0];

    assert!((add.x - bar.max_x()).abs() < 1.0, "{bar:?} {add:?}");
    assert!(add.max_x() <= WIDTH + 0.5, "the button stays: {add:?}");

    selected.set(29);
    refresh(&mut window);
    set_frame_time(2.0);
    window.tree.paint(window.root, 1.0);

    let last = drawn(&window, "Tab")[28];

    assert!(
        last.x >= bar.x - 1.0 && last.max_x() <= bar.max_x() + 1.0,
        "the selected tab is scrolled into sight: {last:?} {bar:?}"
    );

    set_frame_time(0.0);
}

#[test]
fn a_spacer_in_a_bar_pushes_what_is_after_it_to_the_end() {
    for placement in [TabPlacement::Top, TabPlacement::Leading] {
        let bar = TabBar::new(State::new(1))
            .placement(placement)
            .item(item(1))
            .item(Spacer::new())
            .item(Button::new("+", || {}));
        let window = Window::sized(bar, WIDTH, HEIGHT);
        let button = drawn(&window, "Button")[0];

        if placement.is_horizontal() {
            assert!((button.max_x() - WIDTH).abs() < 1.0, "{button:?}");
        } else {
            assert!((button.max_y() - HEIGHT).abs() < 1.0, "{button:?}");
        }
    }
}

/// How long the bar is along its tabs, and where the last of them ends.
fn length_and_last(window: &Window, placement: TabPlacement) -> (f32, f32) {
    let bar = drawn(window, "ScrollView")[0];
    let last = *drawn(window, "Tab").last().expect("a tab");

    if placement.is_horizontal() {
        (bar.width, last.max_x() - bar.x)
    } else {
        (bar.height, last.max_y() - bar.y)
    }
}

#[test]
fn a_bar_and_the_one_of_a_tab_view_are_as_long_as_their_fit_says() {
    for (placement, room) in [(TabPlacement::Top, WIDTH), (TabPlacement::Leading, HEIGHT)] {
        let bar = |fit: Option<ScrollFit>| {
            let bar = TabBar::new(State::new(1))
                .placement(placement)
                .item(item(1))
                .item(item(2));
            let bar = match fit {
                Some(fit) => bar.fit(fit),
                None => bar,
            };
            // Beside something that takes the rest.
            let rest = Spacer::new().min_length(0);
            let row = if placement.is_horizontal() {
                HStack::new()
                    .spacing(0.0)
                    .child(bar)
                    .child(rest)
                    .into_view()
            } else {
                VStack::new()
                    .spacing(0.0)
                    .child(bar)
                    .child(rest)
                    .into_view()
            };

            length_and_last(&Window::sized(row, WIDTH, HEIGHT), placement)
        };
        let view = |fit: Option<ScrollFit>| {
            let view = TabView::new(State::new(1))
                .placement(placement)
                .tab(1, "One", Text::new("First"))
                .tab(2, "Two", Text::new("Second"));
            let view = match fit {
                Some(fit) => view.fit(fit),
                None => view,
            };

            length_and_last(&Window::sized(view, WIDTH, HEIGHT), placement)
        };

        for (length, last) in [
            bar(None),
            bar(Some(ScrollFit::Hug)),
            view(Some(ScrollFit::Hug)),
        ] {
            assert!(
                (length - last).abs() < 1.0,
                "{placement:?}: {length} {last}"
            );
            assert!(length < room - 10.0, "{placement:?}: {length}");
        }

        for (length, last) in [
            bar(Some(ScrollFit::Fill)),
            view(None),
            view(Some(ScrollFit::Fill)),
        ] {
            assert!((length - room).abs() < 1.0, "{placement:?}: {length}");
            assert!(last < room - 10.0, "{placement:?}: {last}");
        }
    }
}

#[test]
fn a_bar_and_a_tab_view_that_are_updated_take_their_new_fit() {
    let fit = State::new(ScrollFit::Hug);
    let made = |view: fn(ScrollFit) -> View| {
        let one = Prop::from_fn(move || vec![(1, fit.get())]);

        Window::sized(
            VStack::new().child(ForEach::new(one, |one| one.0, move |one| view(one.1))),
            WIDTH,
            HEIGHT,
        )
    };
    let mut windows = [
        made(|fit| {
            TabBar::new(State::new(1))
                .item(item(1))
                .fit(fit)
                .into_view()
        }),
        made(|fit| {
            TabView::new(State::new(1))
                .tab(1, "One", Text::new("First"))
                .fit(fit)
                .into_view()
        }),
    ];
    let lengths = |windows: &[Window]| -> Vec<f32> {
        windows
            .iter()
            .map(|window| drawn(window, "ScrollView")[0].width)
            .collect()
    };

    assert!(lengths(&windows).iter().all(|length| *length < WIDTH / 2.0));

    fit.set(ScrollFit::Fill);
    windows.iter_mut().for_each(refresh);

    assert_eq!(lengths(&windows), [WIDTH, WIDTH]);
}

/// The widths of the tabs of `bar`, which are "1" and "A long title", and of their labels.
fn widths(bar: TabBar<i32>, room: f32) -> [Vec<f32>; 2] {
    let window = Window::sized(
        bar.item(TabItem::new(1).label("1"))
            .item(TabItem::new(2).label("A long title")),
        room,
        HEIGHT,
    );

    ["Tab", "Text"].map(|name| {
        drawn(&window, name)
            .into_iter()
            .map(|rect| rect.width.round())
            .collect()
    })
}

#[test]
fn tabs_are_within_the_limits_that_their_bar_gives_them() {
    let bar = || TabBar::new(State::new(1));
    let [own, _] = widths(bar(), WIDTH);

    assert!(own[0] < 60.0 && own[1] > 80.0, "{own:?}");

    for placement in [TabPlacement::Top, TabPlacement::Leading] {
        // Out of room they scroll, and are no less wide for it.
        for room in [WIDTH, 100.0] {
            let bar = bar()
                .placement(placement)
                .min_tab_width(60)
                .max_tab_width(80)
                .style(CardTabStyle);
            let [tabs, labels] = widths(bar, room);

            match placement.is_horizontal() {
                true => assert_eq!(tabs, [60.0, 80.0], "in {room}"),
                // One below the other they are as wide as the widest.
                false => assert_eq!(tabs, [80.0, 80.0], "in {room}"),
            }

            assert!(labels[1] <= 80.0 - 24.0, "it is cut off: {labels:?}");
        }
    }
}

#[test]
fn a_style_fills_the_width_that_a_tab_has() {
    struct Filled;

    impl TabStyle for Filled {
        fn make_body(&self, tab: TabConfiguration) -> View {
            assert!(tab.is_limited());

            Rectangle.frame_with(|o| o.width(Length::Fill).ideal_width(10.0).height(20.0))
        }
    }

    let bar = TabBar::new(State::new(1))
        .min_tab_width(70)
        .style(Filled)
        .item(item(1));
    let window = Window::sized(bar, WIDTH, HEIGHT);

    assert_eq!(drawn(&window, "Shape")[0].width, 70.0);
}

#[test]
fn the_limits_of_tabs_follow_state_and_a_new_view_and_keep_the_open_page() {
    let (least, update) = (State::new(90.0), State::new(0));
    let made = Rc::new(Cell::new(0));
    let pages = made.clone();
    let one = Prop::from_fn(move || vec![(1, update.get())]);
    let mut window = Window::sized(
        VStack::new().child(ForEach::new(
            one,
            |one| one.0,
            move |one| {
                let pages = pages.clone();
                let extra = one.1 as f32;

                TabView::new(State::new(1))
                    .min_tab_width(move || least.get() + extra)
                    .tab(
                        1,
                        "1",
                        Text::new("Page").on_appear(move || pages.set(pages.get() + 1)),
                    )
            },
        )),
        WIDTH,
        HEIGHT,
    );
    let width = |window: &Window| drawn(window, "Tab")[0].width;

    refresh(&mut window);
    assert_eq!(width(&window), 90.0);

    least.set(120.0);
    refresh(&mut window);
    assert_eq!(width(&window), 120.0);

    update.set(5);
    refresh(&mut window);
    assert_eq!(width(&window), 125.0);
    assert_eq!(made.get(), 1);
}

#[test]
fn the_spacing_of_a_bar_is_between_all_that_is_in_it() {
    let bar = TabBar::new(State::new(1))
        .spacing(20)
        .item(item(1))
        .item(item(2))
        .item(Button::new("+", || {}));
    let window = Window::sized(bar, WIDTH, HEIGHT);
    let tabs = drawn(&window, "Tab");
    let button = drawn(&window, "Button")[0];

    assert!((tabs[1].x - tabs[0].max_x() - 20.0).abs() < 1.0);
    assert!((button.x - tabs[1].max_x() - 20.0).abs() < 1.0);
}

#[test]
fn a_middle_click_and_delete_close_a_tab_and_focus_goes_to_the_one_beside_it() {
    let docs = State::new(vec![1, 2, 3, 4]);
    let selected = State::new(1);
    let mut window = Window::sized(documents(docs, selected), WIDTH, HEIGHT);

    let (x, y) = centre(drawn(&window, "Tab")[1]);

    window.move_to(x, y);
    window.button(PointerKind::Down, x, y, PointerButton::Middle, 1);
    window.button(PointerKind::Up, x, y, PointerButton::Middle, 1);
    refresh(&mut window);

    assert_eq!(docs.get(), [1, 3, 4]);
    assert_eq!(selected.get(), 1, "a middle click does not select");

    let second = drawn(&window, "Tab")[1];

    click(&mut window, second);
    assert_eq!(selected.get(), 3);
    window.press(Key::Delete);
    refresh(&mut window);
    assert_eq!(docs.get(), [1, 4]);

    let mut controls = Vec::new();

    collect(&window, window.root, "Tab", &mut controls);
    assert_eq!(window.focus.focused(), Some(controls[1]));

    // The last one goes to the one before it.
    window.press(Key::Delete);
    refresh(&mut window);
    assert_eq!(docs.get(), [1]);
    assert_eq!(window.focus.focused(), Some(controls[0]));
}

#[test]
fn the_keys_of_a_control_in_a_tab_neither_close_nor_select_the_tab() {
    let selected = State::new(0);
    let name = State::new(String::new());
    let closed = Rc::new(Cell::new(0));
    let closing = closed.clone();
    let tab = TabItem::new(1)
        .label(
            HStack::new()
                .child(TextField::new("Name", name).frame(80.0, 24.0))
                .child(Button::new("x", || {})),
        )
        .on_close(move || closing.set(closing.get() + 1));
    let bar = TabBar::new(selected).item(item(0)).item(tab);
    let mut window = Window::sized(bar, WIDTH, HEIGHT);

    for control in ["TextField", "Button"] {
        let mut found = Vec::new();

        collect(&window, window.root, control, &mut found);
        window.focus.focus(Some(found[0]), true, true);
        refresh(&mut window);

        for key in [Key::Delete, Key::Backspace, Key::Enter, Key::Space] {
            window.press(key);
            refresh(&mut window);
        }

        assert_eq!(closed.get(), 0, "a key in the {control} closed the tab");
        assert_eq!(selected.get(), 0, "a key in the {control} selected the tab");
    }

    // They are the tab's while it has focus itself.
    let mut tabs = Vec::new();

    collect(&window, window.root, "Tab", &mut tabs);
    window.focus.focus(Some(tabs[1]), true, true);
    window.press(Key::Enter);
    window.press(Key::Delete);
    refresh(&mut window);

    assert_eq!(selected.get(), 1);
    assert_eq!(closed.get(), 1);
}

#[test]
fn a_card_that_can_be_closed_has_a_button_for_it() {
    let open = State::new(true);
    let selected = State::new(1);
    let bar = TabBar::new(selected)
        .style(CardTabStyle)
        .item(item(1))
        .item(item(2).on_close(move || open.set(false)));
    let mut window = Window::sized(bar, WIDTH, HEIGHT);
    let buttons = drawn(&window, "Button");

    assert_eq!(buttons.len(), 1, "only the tab that can be closed has one");

    click(&mut window, buttons[0]);

    assert!(!open.get());
    assert_eq!(selected.get(), 1);
    assert_eq!(
        tabs_of(&window),
        [("Tab 1".to_owned(), true), ("Tab 2".to_owned(), false)],
        "the button is not part of the name"
    );
}

#[test]
fn a_tab_view_takes_a_list_of_tabs_and_views_among_them_and_keeps_the_open_one_as_they_change() {
    let docs = State::new(vec![1, 2, 3]);
    let selected = State::new(2);
    let text = State::new(String::new());
    let made = Rc::new(RefCell::new(Vec::new()));
    let making = made.clone();
    let tabs = TabView::new(selected).tabs([
        ForEach::new(
            docs,
            |doc| *doc,
            move |doc| {
                making.borrow_mut().push(*doc);

                Tab::new(*doc, format!("Doc {doc}")).content(TextField::new("Write", text))
            },
        )
        .into_view(),
        Button::new("+", || {}).into_view(),
    ]);
    let mut window = Window::sized(tabs, WIDTH, HEIGHT);
    let mut fields = Vec::new();

    collect(&window, window.root, "TextField", &mut fields);
    assert_eq!(fields.len(), 1, "only the selected tab's content is there");
    assert_eq!(drawn(&window, "Button").len(), 1);

    docs.set(vec![3, 5, 2, 1]);
    refresh(&mut window);

    let mut after = Vec::new();

    collect(&window, window.root, "TextField", &mut after);
    assert_eq!(after, fields, "the open tab moved, and is the same");
    assert_eq!(
        tabs_of(&window),
        [
            ("Doc 3".to_owned(), false),
            ("Doc 5".to_owned(), false),
            ("Doc 2".to_owned(), true),
            ("Doc 1".to_owned(), false),
        ]
    );

    docs.set(vec![3, 5]);
    refresh(&mut window);
    after.clear();
    collect(&window, window.root, "TextField", &mut after);
    assert!(after.is_empty(), "no tab stands for the selection");
}

#[test]
fn a_tab_that_is_wrapped_in_modifiers_is_still_one_of_the_bar() {
    let selected = State::new(1);
    let bar = TabBar::new(selected)
        .item(item(1).padding(4.0))
        .item(item(2).on_key(|_| false).padding(4.0));
    let mut window = Window::sized(bar, WIDTH, HEIGHT);

    let first = drawn(&window, "Tab")[0];

    click(&mut window, first);
    window.press(Key::Right);
    refresh(&mut window);

    assert_eq!(selected.get(), 2);
}

#[test]
fn tabs_out_of_place_are_a_mistake_that_is_named() {
    let message = |view: View| {
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Window::sized(view, WIDTH, HEIGHT);
        }));

        caught
            .err()
            .and_then(|panic| panic.downcast::<elg_core::Error>().ok())
            .map(|error| error.to_string())
    };
    let selected = State::new(1);
    let alone = message(item(1).into_view());
    let other_type = message(TabBar::new(selected).item(TabItem::new("one")).into_view());
    let content = message(TabBar::new(selected).item(Tab::new(1, "One")).into_view());

    assert!(alone.is_some_and(|text| text.contains("inside a TabBar")));
    assert!(other_type.is_some_and(|text| text.contains("type of the selection")));
    assert!(content.is_some_and(|text| text.contains("use a TabItem")));
}

#[test]
fn a_bar_does_not_scroll_what_it_is_in() {
    let position = ScrollPosition::new();
    let selected = State::new(0);
    let bar = TabBar::new(selected).items((0..30).map(|value| item(value).into_view()));
    let page = elg_ui::ScrollView::new(
        VStack::new()
            .spacing(0.0)
            .child(Spacer::new().frame(10.0, 300.0))
            .child(bar)
            .child(Spacer::new().frame(10.0, 300.0)),
    )
    .position(position.clone());
    let mut window = Window::sized(page, WIDTH, HEIGHT);

    selected.set(25);
    refresh(&mut window);

    assert_eq!(position.offset().y, 0.0);
}
