//! The menu bar: what the items of the app become, how they are found and chosen, and the bar.

mod common;

use common::Window;
use elg_platform::{Key, Modifiers, primary_modifier};
use elg_ui::{
    EventExt, IntoView, KeyBinding, KeySequence, KeyboardShortcut, Keymap, MenuBar, MenuBarItem,
    MenuRequest, MenuRole, MenuSource, ViewExt, find_menu_item, match_shortcut, resolve_menus,
    shortcut_text, window_layer,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The items of the menus that are open.
fn rows(window: &Window) -> Vec<elg_ui::ElementId> {
    fn walk(window: &Window, id: elg_ui::ElementId, found: &mut Vec<elg_ui::ElementId>) {
        if window.tree.name(id) == Some("MenuItem") {
            found.push(id);
        }

        for child in window.tree.children(id) {
            walk(window, child, found);
        }
    }

    let mut found = Vec::new();

    walk(window, window.root, &mut found);

    found
}

fn source(items: Vec<MenuBarItem>) -> MenuSource {
    Rc::new(items)
}

fn file_menu() -> Vec<MenuBarItem> {
    vec![
        MenuBarItem::new("File").submenu([
            MenuBarItem::new("Open").action(|| {}),
            MenuBarItem::separator(),
            MenuBarItem::new("Close"),
        ]),
        MenuBarItem::new("Edit").submenu([MenuBarItem::of_role(MenuRole::Undo)]),
    ]
}

#[test]
fn ids_are_positions_in_the_walk_and_a_found_item_is_the_one_that_had_the_id() {
    let menus = source(file_menu());
    let shown = resolve_menus(&menus, false);

    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0].id, 1);
    assert_eq!(shown[0].submenu[0].id, 2);
    assert!(shown[0].submenu[1].separator && shown[0].submenu[1].id == 3);
    assert_eq!(shown[0].submenu[2].id, 4);
    assert_eq!(shown[1].id, 5);

    assert_eq!(find_menu_item(&menus, 2).unwrap().title, "Open");
    assert_eq!(find_menu_item(&menus, 5).unwrap().title, "Edit");
    assert!(find_menu_item(&menus, 99).is_none());

    // Each shown item knows the menus it came from; a later set has the same ids for other items.
    let open = &shown[0].submenu[0];
    let later = source(vec![
        MenuBarItem::new("Edit").submenu([MenuBarItem::new("Undo")]),
    ]);
    let later_shown = resolve_menus(&later, false);

    assert!(Rc::ptr_eq(open.source.as_ref().unwrap(), &menus));
    assert_eq!(later_shown[0].submenu[0].id, open.id);
    assert_eq!(
        find_menu_item(open.source.as_ref().unwrap(), open.id)
            .unwrap()
            .title,
        "Open"
    );
}

/// What the menu says for leaving the app: Windows says Exit, and the other systems say Quit.
fn quit_title() -> &'static str {
    if elg_core::Os::current() == elg_core::Os::Windows {
        "Exit"
    } else {
        "Quit"
    }
}

#[test]
fn roles_have_titles_and_shortcuts_and_what_is_for_macos_only_is_left_out_elsewhere() {
    let menus = source(vec![MenuBarItem::new("File").submenu([
        MenuBarItem::of_role(MenuRole::About),
        MenuBarItem::of_role(MenuRole::Hide),
        MenuBarItem::separator(),
        MenuBarItem::of_role(MenuRole::Settings).action(|| {}),
        MenuBarItem::of_role(MenuRole::Quit),
    ])]);
    let shown = resolve_menus(&menus, false);
    let items = &shown[0].submenu;

    // About has no action and Hide is for macOS: gone, and the separator in front of what is left
    // is no longer at the start.
    assert_eq!(
        items
            .iter()
            .map(|item| item.title.as_str())
            .collect::<Vec<_>>(),
        ["Settings", quit_title()]
    );
    // Windows has no shortcut for leaving; the other systems do.
    assert_eq!(
        items[1].shortcut.is_some(),
        elg_core::Os::current() != elg_core::Os::Windows
    );

    // The ids still count what was left out.
    assert_eq!(items[0].id, 5);
}

#[test]
fn the_items_of_the_app_menu_join_the_first_menu_ahead_of_its_own() {
    let menus = source(vec![
        MenuBarItem::new("App")
            .role(MenuRole::App)
            .submenu([MenuBarItem::of_role(MenuRole::Quit)]),
        MenuBarItem::new("File").submenu([MenuBarItem::new("Open")]),
    ]);
    let shown = resolve_menus(&menus, false);

    assert_eq!(shown.len(), 1);
    assert_eq!(
        shown[0]
            .submenu
            .iter()
            .map(|item| (item.title.as_str(), item.separator))
            .collect::<Vec<_>>(),
        [(quit_title(), false), ("", true), ("Open", false)]
    );

    let only = source(vec![
        MenuBarItem::new("App")
            .role(MenuRole::App)
            .submenu([MenuBarItem::of_role(MenuRole::Quit)]),
    ]);

    assert_eq!(resolve_menus(&only, false)[0].title, "File");
}

#[test]
fn a_shortcut_is_the_first_enabled_item_that_has_it_and_is_written_with_its_modifiers() {
    let copy = KeyboardShortcut::primary(Key::Letter('C'));
    let menus = source(vec![
        MenuBarItem::new("Off")
            .enabled(false)
            .submenu([MenuBarItem::new("Hidden").shortcut(copy)]),
        MenuBarItem::new("Edit").submenu([
            MenuBarItem::new("Copy").shortcut(copy),
            MenuBarItem::new("Also").shortcut(copy),
        ]),
    ]);
    let shown = resolve_menus(&menus, false);

    assert_eq!(match_shortcut(&shown, &copy), 4);
    assert_eq!(
        match_shortcut(&shown, &KeyboardShortcut::primary(Key::Letter('X'))),
        0
    );

    let shift = KeyboardShortcut {
        key: Key::Letter('Z'),
        modifiers: Modifiers {
            shift: true,
            ..primary_modifier()
        },
    };

    assert!(match_shortcut(&shown, &shift) == 0);
    assert_eq!(
        shortcut_text(&KeyboardShortcut {
            key: Key::Function(5),
            modifiers: Modifiers {
                control: true,
                alt: true,
                shift: true,
                super_key: false
            }
        }),
        if elg_platform::apple_keys() {
            "⌃⌥⇧F5"
        } else {
            "Ctrl+Alt+Shift+F5"
        }
    );
    assert_eq!(
        shortcut_text(&KeyboardShortcut {
            key: Key::PageDown,
            modifiers: Modifiers::default()
        }),
        "PgDn"
    );
}

#[test]
fn choosing_an_item_runs_its_action_and_flips_its_mark_and_says_what_a_role_asks() {
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let (acted, toggled) = (log.clone(), log.clone());
    let bar = MenuBar::new();

    // Only the menus given, which the ids count over: not the system's standard ones as well.
    bar.set_standard(false);

    bar.set(vec![
        MenuBarItem::new("View").submenu([
            MenuBarItem::new("Grid")
                .checked(false)
                .toggled(move |now| toggled.borrow_mut().push(format!("grid {now}")))
                .action(move || acted.borrow_mut().push("grid action".to_owned())),
            MenuBarItem::of_role(MenuRole::Quit),
            MenuBarItem::of_role(MenuRole::Copy),
        ]),
    ]);

    let shown = bar.current_source();

    bar.choose(&shown, 2);
    bar.choose(&shown, 2);

    // The mark goes on and off, and the toggle comes before the action each time.
    assert_eq!(
        *log.borrow(),
        ["grid true", "grid action", "grid false", "grid action"]
    );

    bar.choose(&shown, 3);
    bar.choose(&shown, 4);

    assert_eq!(
        bar.take_requests(),
        [
            MenuRequest::Quit,
            MenuRequest::Key(KeyboardShortcut::primary(Key::Letter('C')))
        ]
    );

    // A disabled item is not chosen, and neither is one that is not there.
    bar.choose(&shown, 99);
    assert!(bar.take_requests().is_empty());
}

#[test]
fn an_item_for_a_command_shows_the_first_keys_that_the_keymap_has_for_it_now() {
    let bar = MenuBar::new();
    let keymap = Keymap::new();
    let bind = |keys: &str, command: &'static str| {
        KeyBinding::new(keys.parse::<KeySequence>().unwrap(), command)
    };
    let entries = || {
        bar.native_menus()[0]
            .submenu
            .iter()
            .map(|entry| (entry.shortcut_text.clone(), entry.shortcut.is_some()))
            .collect::<Vec<_>>()
    };
    let text = |keys: &str| keys.parse::<KeySequence>().unwrap().text();

    bar.set_standard(false);
    bar.set(vec![MenuBarItem::new("File").submenu([
        // It has the keys of its command, and not those of its role.
        MenuBarItem::of_role(MenuRole::Undo).command("undo"),
        MenuBarItem::new("Save All").command("save-all"),
        MenuBarItem::new("Export").command("export"),
    ])]);
    keymap.set_defaults(vec![
        bind("f7", "undo"),
        bind("f8", "undo"),
        bind("ctrl-k s", "save-all"),
    ]);
    bar.set_keymap(&keymap);

    // Several keys are shown as text, but no system has a shortcut of them.
    assert_eq!(
        entries(),
        [
            ("F7".to_owned(), true),
            (text("ctrl-k s"), false),
            (String::new(), false)
        ]
    );

    let before = bar.revision();

    keymap.set_own(vec![bind("ctrl-e", "export"), bind("f9", "undo")]);

    assert_ne!(bar.revision(), before);
    assert_eq!(entries()[0], ("F9".to_owned(), true));
    assert_eq!(entries()[2], (text("ctrl-e"), true));

    // The keymap does the command for its keys, and not the item as well.
    assert!(!bar.choose_shortcut(&KeyboardShortcut {
        key: Key::Function(9),
        modifiers: Modifiers::default()
    }));

    let shown = bar.current_source();

    bar.choose(&shown, 3);

    assert_eq!(
        bar.take_requests(),
        [MenuRequest::Command("save-all".into())]
    );
}

#[test]
fn the_app_has_the_keys_first_that_its_keymap_has_something_for() {
    let bar = MenuBar::new();
    let keymap = Keymap::new();
    let key = |letter| KeyboardShortcut::primary(Key::Letter(letter));

    bar.set_standard(false);
    bar.set(vec![MenuBarItem::new("File").submenu([
        MenuBarItem::new("New").command("new"),
        MenuBarItem::new("Open").shortcut(key('O')).action(|| {}),
        MenuBarItem::new("Print").shortcut(key('P')).action(|| {}),
        MenuBarItem::of_role(MenuRole::CloseWindow),
        MenuBarItem::of_role(MenuRole::Minimize).shortcut(key('M')),
    ])]);
    keymap.set_defaults(vec![
        KeyBinding::new(key('N'), "new"),
        KeyBinding::new([key('O'), key('F')], "open-folder"),
        KeyBinding::new(key('W'), "close-tab").context("tabs".parse().unwrap()),
    ]);
    bar.set_keymap(&keymap);

    let first: Vec<bool> = bar.native_menus()[0]
        .submenu
        .iter()
        .map(|entry| entry.app_has_keys_first)
        .collect();

    assert_eq!(first, [true, true, false, true, false]);
}

#[test]
fn a_command_that_is_chosen_in_the_bar_is_for_the_view_that_had_focus() {
    let done: Rc<RefCell<Vec<&str>>> = Rc::default();
    let (field, around) = (done.clone(), done.clone());
    let bar = MenuBar::new();
    let content = elg_ui::TextField::new("Name", elg_reactive::State::new(String::new()))
        .frame(200.0, 24.0)
        .on_command("clear", move || field.borrow_mut().push("the field"))
        .on_command("save", move || around.borrow_mut().push("around it"));

    bar.set_standard(false);
    bar.set(vec![
        MenuBarItem::new("File").submenu([MenuBarItem::new("Clear").command("clear")]),
    ]);

    let mut window = Window::sized(window_layer(bar.wrap(content)), 300.0, 200.0);

    window.frame();
    window.relayout();
    // The field is in the middle of what the bar leaves.
    window.click(150.0, 115.0);
    assert!(window.focus.accepts_text_input());

    window.click(10.0, 10.0);
    window.frame();
    window.relayout();

    let item = window.tree.frame(rows(&window)[0]).unwrap();

    window.click(item.x + 5.0, item.y + 5.0);
    window.frame();

    let asked = bar.take_requests();

    assert_eq!(asked, [MenuRequest::Command("clear".into())]);
    window.events.command("clear");
    assert_eq!(*done.borrow(), ["the field"]);
}

#[test]
fn the_bar_has_a_button_for_each_menu_and_choosing_in_one_runs_the_item() {
    let ran = Rc::new(Cell::new(0));
    let counted = ran.clone();
    let bar = MenuBar::new();

    // Only the menus given, which the ids count over: not the system's standard ones as well.
    bar.set_standard(false);

    bar.set(vec![
        MenuBarItem::new("File").submenu([MenuBarItem::new("Open")
            .action(move || counted.set(counted.get() + 1))
            .shortcut(KeyboardShortcut::primary(Key::Letter('O')))]),
        MenuBarItem::new("Edit").enabled(false),
    ]);

    let mut window = Window::sized(
        window_layer(bar.wrap(elg_ui::Text::new("Content").into_view())),
        300.0,
        200.0,
    );

    window.frame();
    window.relayout();

    // Two buttons, and the one of a menu that is off does not take focus.
    assert_eq!(window.focus.order(window.root).len(), 1);

    window.click(10.0, 10.0);
    window.frame();
    window.relayout();

    let open = rows(&window);

    assert_eq!(open.len(), 1);

    let frame = window.tree.frame(open[0]).unwrap();

    window.click(frame.x + 5.0, frame.y + 5.0);
    window.frame();

    assert_eq!(ran.get(), 1);

    // The shortcut does the same, from the keyboard.
    assert!(bar.choose_shortcut(&KeyboardShortcut::primary(Key::Letter('O'))));
    assert_eq!(ran.get(), 2);
    assert!(!bar.choose_shortcut(&KeyboardShortcut::primary(Key::Letter('P'))));
}

#[test]
fn with_the_standard_menus_off_an_app_that_gives_none_has_none() {
    let bar = MenuBar::new();

    bar.set_standard(false);
    bar.set(Vec::new());

    assert!(bar.native_menus().is_empty());

    bar.set(vec![
        MenuBarItem::new("Tools").submenu([MenuBarItem::new("Run")]),
    ]);

    let menus = bar.native_menus();

    assert_eq!(menus.len(), 1);
    assert_eq!(menus[0].title, "Tools");
}

#[test]
fn an_item_that_the_system_can_do_is_left_to_it_only_where_the_app_has_no_action_for_it() {
    let bar = MenuBar::new();

    bar.set_standard(false);
    bar.set(vec![MenuBarItem::new("Window").submenu([
        MenuBarItem::of_role(MenuRole::Minimize),
        MenuBarItem::of_role(MenuRole::Zoom).action(|| {}),
    ])]);

    let window = &bar.native_menus()[0];

    assert!(window.submenu[0].by_system);
    assert!(!window.submenu[1].by_system);
}
