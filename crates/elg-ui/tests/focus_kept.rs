//! Keyboard focus stays with the person: a sheet has it while it is open and gives it back, and Tab goes on from where
//! focus was when what had it goes.

mod common;

use common::Window;
use elg_animation::{Animation, Transition};
use elg_geometry::Alignment;
use elg_paint::Color;
use elg_platform::{Key, Modifiers, primary_modifier};
use elg_reactive::State;
use elg_ui::{
    AccessibilityAction, AccessibilityActionKind, Button, ElementId, EventExt, ForEach, If,
    IntoView, LayoutExt, Menu, MenuItem, NumberInput, OverlayExt, PopupMotion, Rectangle, ShapeExt,
    TextField, TextInputEvent, VStack, View, ZStack, when, window_layer,
};

/// `view` at the corner of a window that shows sheets and menus.
fn layered(view: impl IntoView) -> Window {
    let mut window = Window::sized(
        window_layer(
            ZStack::new()
                .alignment(Alignment::TOP_LEADING)
                .child(Rectangle.fill(Color::WHITE))
                .child(view),
        ),
        400.0,
        300.0,
    );

    step(&mut window);

    window
}

fn step(window: &mut Window) {
    for _ in 0..2 {
        window.frame();
        window.relayout();
        window.changed();
    }
}

fn key(window: &mut Window, key: Key) {
    window.press(key);
    step(window);
}

fn back(window: &mut Window) {
    window.press_with(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    step(window);
}

fn typed(window: &mut Window, text: &str) {
    window
        .events
        .text_input(&TextInputEvent::Commit(text.to_owned()));
    step(window);
}

fn text(content: &str) -> State<String> {
    State::new(content.to_owned())
}

/// Says what it is called when it is pressed.
fn button(label: &'static str, said: State<String>) -> View {
    Button::new(label, move || said.update(|said| said.push_str(label))).into_view()
}

/// What the button that has focus is called: none where nothing has it.
fn focused(window: &mut Window, said: State<String>) -> String {
    said.set(String::new());
    key(window, Key::Space);

    said.peek()
}

#[test]
fn a_sheet_has_the_keyboard_in_its_first_field_and_gives_it_back() {
    for motion in [
        PopupMotion::none(),
        PopupMotion::new(Transition::opacity(), Animation::smooth(0.2)),
    ] {
        let (outside, inside) = (text(""), text(""));
        let (said, open) = (text(""), State::new(false));
        let view = VStack::new()
            .child(button("before", said))
            .child(TextField::new("Outside", outside))
            .sheet_with(
                open,
                move || {
                    VStack::new()
                        .child(button("close", said))
                        .child(TextField::new("Inside", inside))
                },
                move |options| options.motion(motion.clone()),
            );
        let mut window = layered(view);

        key(&mut window, Key::Tab);
        key(&mut window, Key::Tab);
        typed(&mut window, "a");
        open.set(true);
        step(&mut window);
        typed(&mut window, "b");

        assert_eq!((outside.peek(), inside.peek()), ("a".into(), "b".into()));

        // Closed, it has nothing any more, also while it is still seen as it goes.
        open.set(false);
        step(&mut window);
        typed(&mut window, "c");

        assert_eq!((outside.peek(), inside.peek()), ("ac".into(), "b".into()));
    }
}

#[test]
fn what_asks_for_focus_in_a_sheet_gets_it() {
    let (first, second) = (text(""), text(""));
    let open = State::new(false);
    let wanted = State::new(true);
    let view = Rectangle
        .fill(Color::WHITE)
        .frame(20.0, 20.0)
        .sheet(open, move || {
            VStack::new()
                .child(TextField::new("First", first))
                .child(TextField::new("Second", second).focused(wanted.binding()))
        });
    let mut window = layered(view);

    open.set(true);
    step(&mut window);
    typed(&mut window, "a");

    assert_eq!((first.peek(), second.peek()), (String::new(), "a".into()));
}

#[test]
fn tab_stays_in_the_sheet_that_is_in_front() {
    let said = text("");
    let open = State::new(false);
    let view = button("behind", said).sheet(open, move || {
        VStack::new()
            .child(button("one", said))
            .child(button("two", said))
    });
    let mut window = layered(view);

    window.click(10.0, 10.0);
    open.set(true);
    step(&mut window);

    // Nobody uses the keyboard yet, and so no button has it that a key would press unseen.
    assert_eq!(focused(&mut window, said), "");

    for expected in ["one", "two", "one"] {
        key(&mut window, Key::Tab);

        assert_eq!(focused(&mut window, said), expected);
    }

    back(&mut window);

    assert_eq!(focused(&mut window, said), "two");
}

#[test]
fn a_sheet_that_is_opened_with_the_keyboard_shows_where_focus_is() {
    let said = text("");
    let open = State::new(false);
    let view = Button::new("Open", move || open.set(true))
        .into_view()
        .sheet(open, move || button("inside", said));
    let mut window = layered(view);

    key(&mut window, Key::Tab);
    key(&mut window, Key::Enter);

    assert!(window.focus.ring_visible());
    assert_eq!(focused(&mut window, said), "inside");

    key(&mut window, Key::Escape);

    assert!(!open.peek());
    assert!(window.focus.ring_visible(), "back on the button");

    key(&mut window, Key::Enter);

    assert!(open.peek());
}

#[test]
fn each_of_two_sheets_gives_focus_back_to_where_it_opened() {
    let (outside, first, second) = (text(""), text(""), text(""));
    let (one, two) = (State::new(false), State::new(false));
    let view = TextField::new("Outside", outside).sheet(one, move || {
        TextField::new("First", first).sheet(two, move || TextField::new("Second", second))
    });
    let mut window = layered(view);

    key(&mut window, Key::Tab);

    for (field, change) in [
        (first, Some((one, true))),
        (second, Some((two, true))),
        (first, Some((two, false))),
        (outside, Some((one, false))),
    ] {
        let (sheet, open) = change.expect("a change");
        let before = field.peek();

        sheet.set(open);
        step(&mut window);
        typed(&mut window, "x");

        assert_eq!(field.peek(), before + "x");
    }
}

#[test]
fn a_sheet_that_a_menu_item_opened_gives_focus_back_to_the_button_of_the_menu() {
    let name = text("");
    let open = State::new(false);
    let menu = move || {
        Menu::new()
            .child(MenuItem::new("Rename", move || open.set(true)))
            .into_view()
    };
    let view = common::menu_button("File", menu)
        .into_view()
        .sheet(open, move || TextField::new("Name", name));
    let mut window = layered(view);

    key(&mut window, Key::Tab);

    let button = window.focus.focused().expect("focus on the button");

    key(&mut window, Key::Enter);
    key(&mut window, Key::Down);
    key(&mut window, Key::Enter);

    assert!(open.peek());

    typed(&mut window, "new");

    assert_eq!(name.peek(), "new");

    key(&mut window, Key::Escape);

    assert_eq!(window.focus.focused(), Some(button));
}

#[test]
fn a_popover_that_closes_with_focus_in_it_gives_it_back_and_takes_it_from_nothing_else() {
    let (outside, inside) = (text(""), text(""));
    let open = State::new(false);
    let wanted = State::new(true);
    let view = VStack::new()
        .child(TextField::new("Outside", outside))
        .into_view()
        .popover(open, move || {
            TextField::new("Inside", inside)
                .frame(100.0, 30.0)
                .focused(wanted.binding())
        });
    let mut window = layered(view);

    key(&mut window, Key::Tab);
    open.set(true);
    step(&mut window);
    typed(&mut window, "a");
    open.set(false);
    step(&mut window);
    typed(&mut window, "b");

    assert_eq!((outside.peek(), inside.peek()), ("b".into(), "a".into()));

    // Nothing has focus, and so the popover does not give any.
    window.focus.focus(None, false, false);
    wanted.set(false);
    open.set(true);
    step(&mut window);
    open.set(false);
    step(&mut window);
    typed(&mut window, "c");

    assert_eq!(outside.peek(), "b");
}

/// Buttons in a column, with those in `names`.
fn list(names: State<Vec<&'static str>>, said: State<String>) -> View {
    VStack::new()
        .child(button("top", said))
        .child(ForEach::new(
            names,
            |name| *name,
            move |name| button(name, said),
        ))
        .child(button("bottom", said))
        .into_view()
}

#[test]
fn tab_goes_on_from_where_what_had_focus_was() {
    for (tab, expected) in [(true, "three"), (false, "one")] {
        let said = text("");
        let names = State::new(vec!["one", "two", "three"]);
        let mut window = layered(list(names, said));

        for _ in 0..3 {
            key(&mut window, Key::Tab);
        }

        assert_eq!(focused(&mut window, said), "two");

        // Others go and come at the same time.
        names.set(vec!["zero", "one", "three", "four"]);
        step(&mut window);

        assert_eq!(
            focused(&mut window, said),
            "",
            "it does not go to a neighbour"
        );

        if tab {
            key(&mut window, Key::Tab);
        } else {
            back(&mut window);
        }

        assert_eq!(focused(&mut window, said), expected);
    }
}

#[test]
fn a_view_that_is_made_again_keeps_focus() {
    /// Forces a remount on update so this test exercises focus transfer across replaced elements
    /// even though `Button` itself updates in place.
    struct Remount(View);

    impl elg_ui::ViewNode for Remount {
        fn lower(&self, context: &elg_ui::LowerContext) -> elg_ui::ElementId {
            self.0.lower(context)
        }
    }

    let said = text("");
    // The key stays, and the view is another one for each value.
    let rows = State::new(vec![(1, "one"), (2, "two"), (3, "three")]);
    let view = VStack::new().child(ForEach::new(
        rows,
        |row| row.0,
        move |row| {
            VStack::new()
                .child(Rectangle.fill(Color::WHITE).frame(20.0, 2.0))
                .child(View::new(Remount(button(row.1, said))))
        },
    ));
    let mut window = layered(view);

    key(&mut window, Key::Tab);
    key(&mut window, Key::Tab);

    let before = window.focus.focused();

    rows.set(vec![(1, "one"), (2, "changed"), (3, "three")]);
    step(&mut window);

    assert_ne!(window.focus.focused(), before, "it was made again");
    assert!(window.focus.ring_visible());
    assert_eq!(focused(&mut window, said), "changed");
}

#[test]
fn a_view_in_place_of_another_kind_does_not_get_its_focus() {
    let said = text("");
    let (name, editing) = (text(""), State::new(true));
    let view = If::new(editing, TextField::new("Name", name)).otherwise(button("edit", said));
    let mut window = layered(view);

    key(&mut window, Key::Tab);
    editing.set(false);
    step(&mut window);

    assert_eq!(focused(&mut window, said), "");
}

#[test]
fn a_press_beside_a_field_does_not_forget_it() {
    let said = text("");
    let blank = || Rectangle.fill(Color::WHITE).frame(100.0, 20.0);
    let part = move |names: [&'static str; 2]| {
        VStack::new()
            .spacing(0.0)
            .child(blank().on_pointer(|_| false))
            .child(button(names[0], said))
            .child(button(names[1], said))
    };
    let mut window = layered(
        VStack::new()
            .alignment(elg_geometry::HorizontalAlignment::Leading)
            .spacing(0.0)
            .child(part(["one", "two"]))
            .child(part(["three", "four"])),
    );

    key(&mut window, Key::Tab);

    let height = window.focus.order(window.root).last().map(|last| {
        let frame = window.tree.frame(*last).expect("placed");

        frame.max_y()
    });

    // In the part of the window where it is.
    window.click(50.0, 10.0);
    step(&mut window);

    assert_eq!(focused(&mut window, said), "");

    key(&mut window, Key::Tab);

    assert_eq!(focused(&mut window, said), "two");

    // And in another one, which it goes on from.
    back(&mut window);
    window.click(50.0, height.expect("a height") / 2.0 + 10.0);
    step(&mut window);
    key(&mut window, Key::Tab);

    assert_eq!(focused(&mut window, said), "three");
}

#[test]
fn tab_does_not_go_into_a_sheet_that_is_on_its_way_out() {
    let said = text("");
    let open = State::new(true);
    let motion = PopupMotion::new(Transition::opacity(), Animation::smooth(10.0));
    let view = VStack::new()
        .child(button("one", said))
        .child(button("two", said))
        .sheet_with(
            open,
            move || button("inside", said),
            move |options| options.motion(motion.clone()),
        );
    let mut window = layered(view);

    step(&mut window);
    open.set(false);
    step(&mut window);

    for expected in ["one", "two", "one"] {
        key(&mut window, Key::Tab);

        assert_eq!(focused(&mut window, said), expected);
    }
}

/// Presses the button of a menu in the way of a screen reader, which needs no pointer, and so closes nothing.
fn open_menu(window: &mut Window, button: ElementId) {
    let action = AccessibilityAction::new(AccessibilityActionKind::Click);

    assert!(window.tree.accessibility_action(button, &action));
    step(window);
}

#[test]
fn a_menu_that_another_one_takes_the_place_of_does_not_give_focus_back() {
    let menu = |name: &'static str| {
        common::menu_button(name, move || {
            Menu::new().child(MenuItem::new(name, || {})).into_view()
        })
    };
    let mut window = layered(
        VStack::new()
            .child(TextField::new("Name", text("")))
            .child(menu("One"))
            .child(menu("Two")),
    );
    let order = window.focus.order(window.root);

    key(&mut window, Key::Tab);
    open_menu(&mut window, order[1]);
    open_menu(&mut window, order[2]);

    // The keys are for the menu that is open now, and what is behind it gets them after that.
    let item = window.focus.focused().expect("the item of the menu");

    assert!(!order.contains(&item));

    key(&mut window, Key::Escape);

    assert_eq!(window.focus.focused(), Some(order[0]));
}

#[test]
fn a_menu_whose_item_opens_a_sheet_without_a_field_does_not_give_focus_back_behind_it() {
    let said = text("");
    let open = State::new(false);
    // The sheet is there before the menu goes.
    let field = TextField::new("Name", text("")).sheet(open, move || button("sure", said));
    let mut window = layered(VStack::new().child(field).child(common::menu_button(
        "File",
        move || {
            Menu::new()
                .child(MenuItem::new("Delete", move || open.set(true)))
                .into_view()
        },
    )));
    let order = window.focus.order(window.root);

    window.focus.focus(Some(order[0]), false, false);
    open_menu(&mut window, order[1]);

    let item = window
        .tree
        .inspect_rows(window.root)
        .into_iter()
        .rfind(|row| row.info.name == "MenuItem")
        .and_then(|row| row.frame)
        .expect("the item");

    window.click(item.x + 10.0, item.y + 5.0);
    step(&mut window);

    assert!(open.peek());
    // Nobody uses the keyboard in the sheet yet.
    assert_eq!(window.focus.focused(), None);

    open.set(false);
    step(&mut window);

    assert_eq!(window.focus.focused(), Some(order[0]));
}

#[test]
fn focus_does_not_go_back_to_what_is_not_seen_any_more() {
    let (outside, said) = (text(""), text(""));
    let (open, seen) = (State::new(false), State::new(true));
    let part = VStack::new().child(TextField::new("Outside", outside));
    let view = VStack::new()
        .child(when(seen, part))
        .child(button("other", said))
        .sheet(open, move || button("inside", said));
    let mut window = layered(view);

    key(&mut window, Key::Tab);
    typed(&mut window, "a");
    open.set(true);
    step(&mut window);
    seen.set(false);
    step(&mut window);
    open.set(false);
    step(&mut window);

    assert_eq!(window.focus.focused(), None);

    // And it leaves what is hidden while it has it.
    seen.set(true);
    step(&mut window);

    let first = window.focus.order(window.root)[0];

    window.focus.focus(Some(first), false, false);
    seen.set(false);
    step(&mut window);

    assert_eq!(window.focus.focused(), None);
}

#[test]
fn tab_goes_on_from_what_was_pressed_though_it_hears_of_no_events() {
    let said = text("");
    let part = move |names: [&'static str; 2]| {
        VStack::new()
            .spacing(0.0)
            .child(Rectangle.fill(Color::WHITE).frame(100.0, 20.0))
            .child(button(names[0], said))
            .child(button(names[1], said))
    };
    let mut window = layered(
        VStack::new()
            .alignment(elg_geometry::HorizontalAlignment::Leading)
            .spacing(0.0)
            .child(part(["one", "two"]))
            .child(part(["three", "four"])),
    );
    let last = window.focus.order(window.root).last().copied();
    let height = last
        .and_then(|last| window.tree.frame(last))
        .expect("placed")
        .max_y();

    key(&mut window, Key::Tab);
    window.click(50.0, height / 2.0 + 10.0);
    step(&mut window);
    key(&mut window, Key::Tab);

    assert_eq!(focused(&mut window, said), "three");
}

#[test]
fn a_press_outside_a_popover_that_has_focus_gives_it_back() {
    let (outside, inside) = (text(""), text(""));
    let open = State::new(false);
    let wanted = State::new(true);
    let view = VStack::new()
        .child(TextField::new("Outside", outside))
        .into_view()
        .popover(open, move || {
            TextField::new("Inside", inside)
                .frame(100.0, 30.0)
                .focused(wanted.binding())
        });
    let mut window = layered(view);

    key(&mut window, Key::Tab);
    open.set(true);
    step(&mut window);
    typed(&mut window, "a");
    window.click(390.0, 290.0);
    step(&mut window);

    assert!(!open.peek());

    typed(&mut window, "b");

    assert_eq!((outside.peek(), inside.peek()), ("b".into(), "a".into()));

    // One that had none gives none.
    window.focus.focus(None, false, false);
    wanted.set(false);
    open.set(true);
    step(&mut window);
    window.click(390.0, 290.0);
    step(&mut window);

    assert!(!open.peek());
    assert_eq!(window.focus.focused(), None);
}

/// A press outside leaves the field. What the app closes goes as it is, and is there a little longer with a motion.
#[test]
fn what_is_typed_in_a_popover_is_set_as_a_press_outside_closes_it_and_not_as_the_app_does() {
    for motion in [
        PopupMotion::none(),
        PopupMotion::new(Transition::opacity(), Animation::smooth(0.2)),
    ] {
        let (name, number) = (text("one"), State::new(1.0_f64));
        let (open, has_number) = (State::new(false), State::new(false));
        let view = TextField::new("Outside", text(""))
            .into_view()
            .popover_with(
                open,
                move || {
                    let field = match has_number.peek() {
                        true => NumberInput::new(number).into_view(),
                        false => TextField::new("Name", name).live(false).into_view(),
                    };

                    field.frame(100.0, 30.0).focused(State::new(true).binding())
                },
                move |options| options.motion(motion.clone()),
            );
        let mut window = layered(view);

        for (is_number, letters, by_the_app) in [
            (false, "two", false),
            (true, "2", false),
            (false, "three", true),
            (true, "3", true),
        ] {
            has_number.set(is_number);
            open.set(true);
            step(&mut window);
            window.press_with(Key::Letter('A'), primary_modifier());
            typed(&mut window, letters);

            match by_the_app {
                true => open.set(false),
                false => window.click(390.0, 290.0),
            }

            step(&mut window);
            assert!(!open.peek());
        }

        assert_eq!((name.peek().as_str(), number.peek()), ("two", 2.0));
    }
}

#[test]
fn tab_knows_what_was_around_a_view_that_goes_after_others_did() {
    let said = text("");
    let names = State::new(vec!["one", "two", "three"]);
    let mut window = layered(list(names, said));

    for _ in 0..3 {
        key(&mut window, Key::Tab);
    }

    // No key comes between the two changes.
    names.set(vec!["two", "four", "five"]);
    step(&mut window);
    names.set(vec!["four", "five"]);
    step(&mut window);
    key(&mut window, Key::Tab);

    assert_eq!(focused(&mut window, said), "four");
}
