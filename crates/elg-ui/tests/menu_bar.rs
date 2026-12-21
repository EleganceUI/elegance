//! The menu bar: what the items of the app become, how they are found and chosen, and the bar.

mod common;

use common::Window;
use elg_platform::{Key, Modifiers, primary_modifier};
use elg_ui::{
    IntoView, KeyboardShortcut, MenuBar, MenuBarItem, MenuRequest, MenuRole, MenuSource,
    find_menu_item, match_shortcut, resolve_menus, shortcut_text, window_layer,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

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
