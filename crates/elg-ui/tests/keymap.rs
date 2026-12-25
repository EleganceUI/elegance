//! The shortcuts of a keymap in a window: which of them a key is, what comes before it, and what does the command.

mod common;

use common::Window;
use elg_animation::{
    Animation, LayoutAnimationScope, Transition, take_flush_animation, with_animation,
};
use elg_platform::{Key, Modifiers};
use elg_reactive::State;
use elg_ui::{
    DecorationExt, EventExt, HStack, If, IntoView, KeyBinding, KeyEvent, KeyKind, KeySequence,
    KeyTaken, Keymap, MenuBar, MenuBarItem, Rectangle, SheetExt, TextField, TransitionExt, View,
    ViewExt, window_layer,
};
use std::cell::RefCell;
use std::rc::Rc;

type Heard = Rc<RefCell<Vec<String>>>;

fn binding(keys: &str, command: &str, context: &str) -> KeyBinding {
    let binding = KeyBinding::new(keys.parse::<KeySequence>().unwrap(), command);

    if context.is_empty() {
        binding
    } else {
        binding.context(context.parse().unwrap())
    }
}

fn window(view: impl IntoView, bindings: Vec<KeyBinding>) -> Window {
    let mut window = Window::sized(window_layer(view), 200.0, 100.0);
    let keymap = Keymap::new();

    keymap.set_defaults(bindings);
    window.events.set_keymap(Some(keymap));
    window.frame();
    window.relayout();

    window
}

fn event(keys: &str) -> KeyEvent {
    let keys: KeySequence = keys.parse().unwrap();
    let mut event = KeyEvent::new(KeyKind::Down, keys.keys()[0].key);

    event.modifiers = keys.keys()[0].modifiers;

    event
}

/// Presses a key, and says who took it: nobody is none.
fn press(window: &mut Window, keys: &str) -> Option<KeyTaken> {
    window.events.key(event(keys));

    window.events.consumed().then(|| window.events.key_taken())
}

fn heard(heard: &Heard) -> Vec<String> {
    heard.take()
}

/// Notes every command that comes by with the name of the view, and does those that `does` says.
fn notes(
    heard: &Heard,
    name: &'static str,
    does: impl Fn(&str) -> bool + 'static,
) -> impl FnMut(&str) -> bool + 'static {
    let heard = heard.clone();

    move |command| {
        heard.borrow_mut().push(format!("{name}: {command}"));

        does(command)
    }
}

fn nothing(keys: &str, context: &str) -> KeyBinding {
    let binding = KeyBinding::nothing(keys.parse::<KeySequence>().unwrap());

    if context.is_empty() {
        binding
    } else {
        binding.context(context.parse().unwrap())
    }
}

fn square() -> View {
    Rectangle.frame(40.0, 40.0).focusable(true)
}

#[test]
fn the_binding_of_the_innermost_view_wins_and_the_innermost_view_that_does_a_command_does_it() {
    let log = Heard::default();
    let view = square()
        .key_context("file")
        .on_commands(notes(&log, "file", |command| command == "close-file"))
        .key_context("Work")
        .on_commands(notes(&log, "work", |_| true));
    let mut window = window(
        view,
        vec![
            binding("ctrl-w", "close-file", "Work > file"),
            binding("ctrl-w", "close-pane", "Work"),
            binding("ctrl-w", "close-window", ""),
            binding("ctrl-n", "new", ""),
        ],
    );

    window.click(20.0, 20.0);

    assert_eq!(press(&mut window, "ctrl-w"), Some(KeyTaken::ByShortcut));
    assert_eq!(heard(&log), ["file: close-file"]);

    // What is for everywhere is done by a view if one does it.
    assert_eq!(press(&mut window, "ctrl-n"), Some(KeyTaken::ByApp));
    assert_eq!(heard(&log), ["file: new", "work: new"]);
}

#[test]
fn a_command_that_nothing_does_leaves_the_key_to_the_next_binding_and_then_to_the_views() {
    let log = Heard::default();
    let keys = log.clone();
    let view = square()
        .key_context("file")
        .on_commands(notes(&log, "view", |command| command == "other"))
        .on_key(move |event| {
            keys.borrow_mut().push(format!("key: {:?}", event.key));

            false
        });
    let mut window = window(
        view,
        vec![
            binding("f5", "other", ""),
            binding("f5", "run", "file"),
            binding("f6", "run", ""),
        ],
    );

    window.click(20.0, 20.0);

    assert_eq!(press(&mut window, "f5"), Some(KeyTaken::ByApp));
    assert_eq!(
        heard(&log),
        ["view: run", "key: Function(5)", "view: other"]
    );
    assert_eq!(press(&mut window, "f6"), None);
    assert_eq!(heard(&log), ["key: Function(6)", "view: run"]);
}

#[test]
fn a_view_has_a_key_before_the_bindings_for_it_unless_they_come_first() {
    let log = Heard::default();
    let suggesting = State::new(false);
    let keys = log.clone();
    let view = square()
        .on_key(move |event| {
            keys.borrow_mut().push("view".to_owned());

            event.key == Key::Down
        })
        .key_context(move || if suggesting.get() { "list" } else { "file" })
        .on_commands(notes(&log, "command", |_| true));
    let mut window = window(
        view,
        vec![
            binding("down", "next-line", "file"),
            binding("down", "next", "list").before_views(true),
        ],
    );

    window.click(20.0, 20.0);

    assert_eq!(press(&mut window, "down"), Some(KeyTaken::ByView));
    assert_eq!(heard(&log), ["view"]);

    suggesting.set(true);

    assert_eq!(press(&mut window, "down"), Some(KeyTaken::ByShortcut));
    assert_eq!(heard(&log), ["command: next"]);
}

#[test]
fn a_letter_is_a_shortcut_where_no_text_is_typed_and_in_a_field_only_if_the_view_says_so() {
    let log = Heard::default();
    let normal = State::new(false);
    let text = State::new(String::new());
    let view = HStack::new()
        .child(square())
        .child(
            TextField::new("Name", text)
                .frame(100.0, 40.0)
                .plain_shortcuts(normal),
        )
        .on_commands(notes(&log, "does", |_| true));
    let mut window = window(
        view,
        vec![
            binding("x", "reveal", ""),
            binding("ctrl-x x", "cut", ""),
            binding("f2", "rename", ""),
        ],
    );

    window.click(20.0, 20.0);
    press(&mut window, "x");
    assert_eq!(heard(&log), ["does: reveal"]);

    // In the field, which types it.
    window.click(100.0, 20.0);
    assert!(window.focus.accepts_text_input());
    assert_eq!(press(&mut window, "x"), Some(KeyTaken::ByView));
    press(&mut window, "f2");
    assert_eq!(heard(&log), ["does: rename"]);

    normal.set(true);
    press(&mut window, "x");
    assert_eq!(heard(&log), ["does: reveal"]);
}

#[test]
fn the_keys_of_a_sequence_come_one_after_the_other_and_the_next_one_is_not_typed() {
    let log = Heard::default();
    let text = State::new(String::new());
    let view = TextField::new("Name", text)
        .frame(100.0, 40.0)
        .on_commands(notes(&log, "does", |_| true));
    let mut window = window(
        view,
        vec![
            binding("ctrl-k s", "save-all", ""),
            binding("ctrl-k ctrl-c", "comment", ""),
            binding("ctrl-j", "join", ""),
        ],
    );

    window.click(20.0, 20.0);

    // A letter in a field is the next key of a sequence that has begun.
    assert_eq!(press(&mut window, "ctrl-k"), Some(KeyTaken::ByShortcut));
    assert_eq!(heard(&log), [""; 0]);
    assert_eq!(press(&mut window, "s"), Some(KeyTaken::ByApp));
    assert_eq!(heard(&log), ["does: save-all"]);
    assert_eq!(press(&mut window, "s"), Some(KeyTaken::ByView));

    // One that it does not go on with is a key by itself, and Escape is the end of it.
    press(&mut window, "ctrl-k");
    press(&mut window, "ctrl-j");
    assert_eq!(heard(&log), ["does: join"]);
    press(&mut window, "ctrl-k");
    assert_eq!(press(&mut window, "escape"), Some(KeyTaken::ByShortcut));
    assert_eq!(press(&mut window, "s"), Some(KeyTaken::ByView));
    assert_eq!(heard(&log), [""; 0]);

    // So is a press of the pointer.
    press(&mut window, "ctrl-k");
    window.click(20.0, 20.0);
    assert_eq!(press(&mut window, "s"), Some(KeyTaken::ByView));
}

#[test]
fn a_shortcut_that_also_begins_a_longer_one_waits_for_a_moment() {
    let log = Heard::default();
    let view = square().on_commands(notes(&log, "does", |_| true));
    let mut window = window(
        view,
        vec![
            binding("g", "go", ""),
            binding("g g", "top", ""),
            binding("j", "down", ""),
        ],
    );

    window.click(20.0, 20.0);
    press(&mut window, "g");
    press(&mut window, "g");
    assert_eq!(heard(&log), ["does: top"]);

    // Another key says that the first one was meant by itself.
    press(&mut window, "g");
    press(&mut window, "j");
    assert_eq!(heard(&log), ["does: go", "does: down"]);

    // And so does time.
    press(&mut window, "g");
    window.events.tick();
    assert_eq!(heard(&log), [""; 0]);

    let until = window.events.next_deadline().expect("it waits");

    while elg_core::seconds_now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    window.events.tick();
    assert_eq!(heard(&log), ["does: go"]);
    assert_eq!(window.events.next_deadline(), None);
}

#[test]
fn a_key_that_is_held_down_runs_its_command_once_unless_that_goes_on() {
    let log = Heard::default();
    let view = square().on_commands(notes(&log, "does", |command| command != "never"));
    let mut window = window(
        view,
        vec![
            binding("ctrl-n", "new", ""),
            binding("alt-down", "move", "").repeats(true),
            binding("ctrl-u", "never", ""),
        ],
    );
    let hold = |window: &mut Window, keys: &str| {
        let repeated = KeyEvent {
            repeat: true,
            ..event(keys)
        };
        let first = press(window, keys).is_some();

        window.events.key(repeated);

        (first, window.events.consumed())
    };

    window.click(20.0, 20.0);

    assert_eq!(hold(&mut window, "ctrl-n"), (true, true));
    assert_eq!(heard(&log), ["does: new"]);
    assert_eq!(hold(&mut window, "alt-down"), (true, true));
    assert_eq!(heard(&log), ["does: move", "does: move"]);

    // One that was no shortcut as it went down is none later.
    assert_eq!(hold(&mut window, "ctrl-u"), (false, false));
}

#[test]
fn keys_that_were_taken_away_are_for_nothing_there_and_in_what_is_around() {
    let log = Heard::default();
    let view = square()
        .key_context("file")
        .on_commands(notes(&log, "does", |_| true));
    let mut window = window(
        view,
        vec![
            binding("ctrl-n", "new", ""),
            binding("ctrl-m", "minimize", ""),
            nothing("ctrl-n", "file"),
        ],
    );

    window.click(20.0, 20.0);

    assert_eq!(press(&mut window, "ctrl-n"), None);
    assert!(press(&mut window, "ctrl-m").is_some());
    assert_eq!(heard(&log), ["does: minimize"]);
}

#[test]
fn a_disabled_view_does_no_command() {
    let log = Heard::default();
    let view = square()
        .on_commands(notes(&log, "inner", |_| true))
        .disabled(true)
        .on_commands(notes(&log, "outer", |_| true));
    let mut window = window(view, vec![binding("ctrl-n", "new", "")]);

    assert_eq!(press(&mut window, "ctrl-n"), Some(KeyTaken::ByApp));
    assert_eq!(heard(&log), ["outer: new"]);
    assert_eq!(
        event("ctrl-n").modifiers,
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    );
}

#[test]
fn with_nothing_focused_the_shortcuts_are_those_of_what_is_around_the_whole_window() {
    let log = Heard::default();
    let keys = log.clone();
    let side = |name: &'static str| {
        square()
            .key_context(name)
            .on_commands(notes(&log, name, |_| true))
    };
    let view = HStack::new()
        .child(side("left"))
        .child(side("right"))
        .into_view()
        .frame(200.0, 100.0)
        .key_context("Window")
        .on_key(move |_| {
            keys.borrow_mut().push("key".to_owned());

            false
        })
        .key_context("App")
        .on_commands(notes(&log, "all", |_| true));
    let mut window = window(
        view,
        vec![
            binding("ctrl-n", "outside", "App"),
            binding("ctrl-n", "inside", "App > Window"),
            binding("ctrl-n", "one", "left"),
            binding("ctrl-m", "one", "left"),
        ],
    );

    // It is that of the innermost one that it is for. The views have no keys without focus.
    assert_eq!(press(&mut window, "ctrl-n"), Some(KeyTaken::ByShortcut));
    assert_eq!(heard(&log), ["all: inside"]);
    // What is only in a part of the window needs focus there.
    assert_eq!(press(&mut window, "ctrl-m"), None);
    assert_eq!(heard(&log), [""; 0]);

    window.click(70.0, 50.0);

    assert_eq!(press(&mut window, "ctrl-n"), Some(KeyTaken::ByShortcut));
    assert_eq!(heard(&log), ["left: one"]);
}

#[test]
fn a_sheet_in_front_of_the_window_keeps_its_shortcuts_from_it() {
    let log = Heard::default();
    let open = State::new(false);
    let view = square()
        .key_context("Window")
        .on_commands(notes(&log, "window", |_| true))
        .sheet(open.binding(), || Rectangle.frame(20.0, 20.0).into_view());
    let mut window = window(view, vec![binding("ctrl-n", "new", "Window")]);

    assert_eq!(press(&mut window, "ctrl-n"), Some(KeyTaken::ByShortcut));
    assert_eq!(heard(&log), ["window: new"]);

    open.set(true);
    window.frame();
    window.relayout();

    assert_eq!(press(&mut window, "ctrl-n"), None);
    assert_eq!(heard(&log), [""; 0]);
}

#[test]
fn keys_that_were_taken_away_can_be_given_again_there_and_are_still_for_what_is_inside() {
    let log = Heard::default();
    let view = square()
        .key_context("file")
        .key_context("Window")
        .on_commands(notes(&log, "does", |_| true));
    let mut window = window(
        view,
        vec![
            binding("ctrl-n", "new", "Window"),
            nothing("ctrl-n", "Window"),
            binding("ctrl-n", "mine", "Window"),
            binding("ctrl-w", "close-window", "Window"),
            nothing("ctrl-w", "Window"),
            binding("ctrl-w", "close-file", "file"),
            // What comes before the views is taken away with the rest.
            binding("ctrl-m", "first", "Window").before_views(true),
            nothing("ctrl-m", "file"),
        ],
    );

    window.click(20.0, 20.0);

    assert!(press(&mut window, "ctrl-n").is_some());
    assert_eq!(heard(&log), ["does: mine"]);
    assert!(press(&mut window, "ctrl-w").is_some());
    assert_eq!(heard(&log), ["does: close-file"]);
    assert_eq!(press(&mut window, "ctrl-m"), None);
    assert_eq!(heard(&log), [""; 0]);
}

#[test]
fn a_letter_that_is_a_shortcut_where_one_types_asks_for_its_command_once() {
    let log = Heard::default();
    let view = Rectangle
        .frame(40.0, 40.0)
        .on_text_input(|_| true)
        .plain_shortcuts(true)
        .on_commands(notes(&log, "asked", |_| false));
    let mut window = window(view, vec![binding("x", "cut", "")]);

    window.click(20.0, 20.0);

    assert_eq!(press(&mut window, "x"), None);
    assert_eq!(heard(&log), ["asked: cut"]);
}

#[test]
fn a_key_that_ends_a_sequence_is_a_shortcut_by_itself_where_one_types() {
    let log = Heard::default();
    let text = State::new(String::new());
    let view = TextField::new("Name", text)
        .frame(100.0, 40.0)
        .plain_shortcuts(true)
        .on_commands(notes(&log, "does", |_| true));
    let mut window = window(
        view,
        vec![
            binding("g", "go", ""),
            binding("g g", "top", ""),
            binding("j", "down", ""),
        ],
    );

    window.click(20.0, 20.0);
    press(&mut window, "g");

    assert_eq!(press(&mut window, "j"), Some(KeyTaken::ByApp));
    assert_eq!(heard(&log), ["does: go", "does: down"]);
}

#[test]
fn a_key_that_was_let_go_is_no_shortcut_that_is_held_down() {
    let log = Heard::default();
    let does = State::new(true);
    let view = square().on_commands(notes(&log, "does", move |_| does.get()));
    let mut window = window(view, vec![binding("alt-down", "move", "").repeats(true)]);

    window.click(20.0, 20.0);
    assert!(press(&mut window, "alt-down").is_some());
    window.events.key(KeyEvent {
        kind: KeyKind::Up,
        ..event("alt-down")
    });

    // Now it is not one, and holding it down makes it none.
    does.set(false);
    assert_eq!(press(&mut window, "alt-down"), None);
    does.set(true);
    heard(&log);
    window.events.key(KeyEvent {
        repeat: true,
        ..event("alt-down")
    });

    assert!(!window.events.consumed());
    assert_eq!(heard(&log), [""; 0]);
}

#[test]
fn what_is_beside_the_content_of_the_window_does_not_keep_its_shortcuts_from_it() {
    let log = Heard::default();
    let content = || {
        HStack::new()
            .child(square())
            .child(square())
            .into_view()
            .key_context("Window")
            .on_commands(notes(&log, "does", |_| true))
    };
    let bar = MenuBar::new();
    let first = State::new(true);
    let leaves = || {
        If::new(first, square().transition(Transition::opacity()))
            .otherwise(content().transition(Transition::opacity()))
            .into_view()
    };

    bar.set(vec![
        MenuBarItem::new("File").submenu([MenuBarItem::new("Open").action(|| {})]),
    ]);

    for (what, view) in [
        ("under a menu bar", bar.wrap(content())),
        ("before a background", content().background_view(square())),
        ("behind an overlay", content().overlay(square())),
        ("while what was there goes", leaves()),
    ] {
        let mut window = window(view, vec![binding("ctrl-n", "new", "Window")]);

        with_animation(Animation::linear(1.0), || first.set(false));
        window.frame();

        let scope = LayoutAnimationScope::new(take_flush_animation());

        window.relayout();
        drop(scope);

        assert_eq!(
            press(&mut window, "ctrl-n"),
            Some(KeyTaken::ByShortcut),
            "{what}"
        );
        assert_eq!(heard(&log), ["does: new"], "{what}");
    }
}

#[test]
fn a_keymap_that_nobody_has_any_more_leaves_nothing_behind() {
    let before = elg_reactive::live_handles();
    let keymap = Keymap::new();
    let other = keymap.clone();

    keymap.set_own(vec![binding("ctrl-n", "new", "")]);
    drop(keymap);

    assert_eq!(other.keys_of("new").len(), 1);

    drop(other);

    assert_eq!(elg_reactive::live_handles(), before);
}
