//! Keyboard focus stays with the person: Tab goes on from where focus was when what had it goes.

mod common;

use common::Window;
use elg_geometry::Alignment;
use elg_paint::Color;
use elg_platform::{Key, Modifiers};
use elg_reactive::State;
use elg_ui::{
    Button, EventExt, ForEach, If, IntoView, Rectangle, ShapeExt, TextField, VStack, View, ViewExt,
    ZStack, window_layer,
};

/// `view` at the corner of a window.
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
    let said = text("");
    // The key stays, and the view is another one for each value.
    let rows = State::new(vec![(1, "one"), (2, "two"), (3, "three")]);
    let view = VStack::new().child(ForEach::new(
        rows,
        |row| row.0,
        move |row| {
            VStack::new()
                .child(Rectangle.fill(Color::WHITE).frame(20.0, 2.0))
                .child(button(row.1, said))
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
