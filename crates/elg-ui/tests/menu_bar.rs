//! The menu bar: what the items of the app become, how they are found and chosen, and the bar.

mod common;

use common::Window;
use elg_platform::{Key, Modifiers, primary_modifier};
use elg_reactive::{State, flush_effects};
use elg_ui::{
    EnvironmentExt, EventExt, HStack, If, IntoView, KeyBinding, KeySequence, KeyboardShortcut,
    Keymap, LayoutExt, MenuBar, MenuBarConfiguration, MenuBarItem, MenuBarKey, MenuBarPlacement,
    MenuBarStyle, MenuBarTitleConfiguration, MenuBarView, MenuRequest, MenuRole, MenuSource, Prop,
    Rectangle, VStack, View, find_menu_item, match_shortcut, resolve_menus, shortcut_text,
    window_layer,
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
        if elg_platform::apple_keys() {
            "⇟"
        } else {
            "PgDn"
        }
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

#[test]
fn an_app_says_who_shows_its_menus_and_then_nobody_else_does() {
    let titles = |bar: &MenuBar| -> Vec<String> {
        bar.native_menus()
            .into_iter()
            .map(|menu| menu.title)
            .collect()
    };

    for (placement, for_the_system, beside_the_system, alone) in [
        (MenuBarPlacement::Automatic, true, false, true),
        (MenuBarPlacement::Native, true, false, false),
        (MenuBarPlacement::InWindow, false, true, true),
        (MenuBarPlacement::Hidden, false, false, false),
    ] {
        let bar = MenuBar::new();

        bar.set_standard(false);
        bar.set(vec![
            MenuBarItem::new("Tools").submenu([MenuBarItem::new("Run")]),
        ]);
        bar.set_placement(placement);

        assert_eq!(titles(&bar) == ["Tools"], for_the_system, "{placement:?}");
        assert_eq!(titles(&bar).is_empty(), !for_the_system, "{placement:?}");
        assert_eq!(bar.is_in_window(true), beside_the_system, "{placement:?}");
        assert_eq!(bar.is_in_window(false), alone, "{placement:?}");

        // The bar of the screen on macOS is there all the same, with what every app has.
        bar.set_standard(true);

        let has_screen = elg_core::Os::current() == elg_core::Os::MacOs;

        assert_eq!(
            titles(&bar).contains(&"Edit".to_owned()),
            has_screen,
            "{placement:?}"
        );
        assert_eq!(
            titles(&bar).contains(&"Tools".to_owned()),
            for_the_system,
            "{placement:?}"
        );
    }
}

/// Has room around the bar, and each title as wide as it is told, with a line under it while its menu is open.
struct Wide(f32);

impl MenuBarStyle for Wide {
    fn make_body(&self, bar: MenuBarConfiguration) -> View {
        assert!(bar.is_placed());

        bar.titles().padding(7.0)
    }

    fn make_title(&self, title: MenuBarTitleConfiguration) -> View {
        let state = title.clone();

        // Under the title, a line that is there while its menu is open.
        VStack::new()
            .spacing(0.0)
            .child(title.label().frame(self.0, 20.0))
            .child(If::new(
                Prop::from_fn(move || state.is_open()),
                Rectangle.frame(self.0, 2.0),
            ))
            .into_view()
    }
}

#[test]
fn an_app_places_the_bar_in_its_own_title_bar_and_draws_it_as_it_likes() {
    let ran = Rc::new(Cell::new(0));
    let counted = ran.clone();
    let bar = MenuBar::new();

    bar.set_standard(false);
    bar.set_placement(MenuBarPlacement::Hidden);
    bar.set_style(Wide(50.0));
    bar.set(vec![
        MenuBarItem::new("File")
            .submenu([MenuBarItem::new("Open").action(move || counted.set(counted.get() + 1))]),
        MenuBarItem::new("Edit").submenu([MenuBarItem::new("Copy")]),
    ]);

    let title_bar = HStack::new()
        .spacing(0.0)
        .child(Rectangle.frame(80.0, 34.0))
        .child(MenuBarView::new())
        .into_view()
        .environment::<MenuBarKey>(Some(bar));
    let mut window = Window::sized(window_layer(title_bar), 400.0, 200.0);
    let titles = |window: &Window| -> Vec<(f32, f32, f32)> {
        window
            .focus
            .order(window.root)
            .into_iter()
            .map(|id| window.tree.frame(id).unwrap())
            .map(|frame| (frame.x, frame.width, frame.height))
            .collect()
    };

    window.frame();
    window.relayout();
    // Beside what the app has there, inside the room that the style gives.
    assert_eq!(titles(&window), [(87.0, 50.0, 20.0), (137.0, 50.0, 20.0)]);

    window.click(100.0, 17.0);
    window.frame();
    window.relayout();

    let open = rows(&window);
    let item = window.tree.frame(open[0]).unwrap();

    assert_eq!(open.len(), 1);
    assert_eq!(titles(&window)[0], (87.0, 50.0, 22.0));

    window.click(item.x + 5.0, item.y + 5.0);
    window.frame();
    window.relayout();

    assert_eq!(ran.get(), 1);
    assert_eq!(titles(&window)[0], (87.0, 50.0, 20.0));
}

#[test]
fn an_item_for_the_settings_with_a_command_is_there_on_every_system() {
    let titles = |menus: Vec<MenuBarItem>| -> Vec<String> {
        resolve_menus(&source(menus), false)[0]
            .submenu
            .iter()
            .map(|item| item.title.clone())
            .collect()
    };

    assert_eq!(
        titles(vec![MenuBarItem::new("File").submenu([
            MenuBarItem::of_role(MenuRole::Settings).command("settings"),
            MenuBarItem::of_role(MenuRole::About).command("about"),
        ])])
        .len(),
        2
    );
    // One that does nothing is not.
    assert!(
        titles(vec![
            MenuBarItem::new("File").submenu([MenuBarItem::of_role(MenuRole::Settings)])
        ])
        .is_empty()
    );
}

#[test]
fn another_keymap_counts_as_a_change_however_often_it_was_changed_itself() {
    let bar = MenuBar::new();
    let (often, once) = (Keymap::new(), Keymap::new());

    for _ in 0..5 {
        often.set_own(Vec::new());
    }

    once.set_own(Vec::new());

    let mut last = bar.revision();

    for keymap in [&often, &once, &often, &once] {
        bar.set_keymap(keymap);

        assert!(bar.revision() > last);
        last = bar.revision();
        keymap.set_own(Vec::new());

        assert!(bar.revision() > last);
        last = bar.revision();
    }
}

#[test]
fn the_keys_of_the_screen_are_the_apps_first_where_its_menus_are_in_the_window() {
    if elg_core::Os::current() != elg_core::Os::MacOs {
        return;
    }

    let bar = MenuBar::new();
    let keymap = Keymap::new();
    let ran = Rc::new(Cell::new(0));
    let counted = ran.clone();
    let key = |letter| KeyboardShortcut::primary(Key::Letter(letter));

    bar.set_placement(MenuBarPlacement::InWindow);
    bar.set(vec![
        MenuBarItem::new("Tabs").submenu([MenuBarItem::new("Merge")
            .shortcut(key('M'))
            .action(move || counted.set(counted.get() + 1))]),
    ]);
    keymap.set_defaults(vec![
        KeyBinding::new(key('W'), "close-tab").context("tabs".parse().unwrap()),
    ]);
    bar.set_keymap(&keymap);

    fn first(menus: &[elg_platform::MenuEntry], letter: char) -> Vec<bool> {
        menus
            .iter()
            .flat_map(|entry| {
                let own = entry
                    .shortcut
                    .filter(|shortcut| {
                        shortcut.key == Key::Letter(letter)
                            && shortcut.modifiers == elg_platform::primary_modifier()
                    })
                    .map(|_| entry.app_has_keys_first);

                own.into_iter().chain(first(&entry.submenu, letter))
            })
            .collect()
    }

    let menus = bar.native_menus();

    assert_eq!(first(&menus, 'M'), [true]);
    assert_eq!(first(&menus, 'W'), [true]);
    assert_eq!(first(&menus, 'H'), [false]);

    // The menus in the window have a key before those of the screen, which have it where nothing else does.
    assert!(bar.choose_shortcut(&key('M')));
    assert_eq!(ran.get(), 1);
    assert_eq!(bar.take_requests(), []);
    assert!(bar.choose_shortcut(&key('W')));
    assert_eq!(bar.take_requests(), [MenuRequest::CloseWindow]);
}

#[test]
fn what_is_chosen_in_one_window_is_asked_of_that_and_not_of_another() {
    let bar = MenuBar::new();

    bar.set_standard(false);
    bar.set(vec![MenuBarItem::new("Window").submenu([
        MenuBarItem::of_role(MenuRole::Minimize),
        MenuBarItem::new("Save").command("save"),
    ])]);

    let (one, other) = (bar.for_window(), bar.for_window());

    one.choose(&one.current_source(), 2);
    other.choose(&other.current_source(), 3);

    assert_eq!(one.take_requests(), [MenuRequest::Minimize]);
    assert_eq!(other.take_requests(), [MenuRequest::Command("save".into())]);
    assert_eq!(bar.take_requests(), []);
}

#[test]
fn a_menu_in_the_window_opens_with_the_keys_that_a_command_was_given_since() {
    let bar = MenuBar::new();
    let keymap = Keymap::new();
    let bind = |keys: &str| KeyBinding::new(keys.parse::<KeySequence>().unwrap(), "save");

    bar.set_standard(false);
    bar.set(vec![
        MenuBarItem::new("File").submenu([MenuBarItem::new("Save").command("save")]),
    ]);
    keymap.set_defaults(vec![bind("f5")]);
    bar.set_keymap(&keymap);

    let view = MenuBarView::new()
        .into_view()
        .environment::<MenuBarKey>(Some(bar));
    let mut window = Window::sized(window_layer(view), 300.0, 200.0);
    // What is said of the item, or drawn in it.
    let shows = |window: &Window, keys: &str| {
        elg_ui::build_accessibility_tree(
            &window.tree,
            window.root,
            "Test",
            elg_geometry::Size::new(300.0, 200.0),
            window.focus.focused(),
        )
        .nodes
        .iter()
        .any(|node| format!("{:?}", node.info).contains(keys))
    };

    window.frame();
    window.relayout();

    let title = window.focus.order(window.root)[0];
    let title = window.tree.frame(title).unwrap();
    let click = |window: &mut Window| {
        window.click(title.x + 5.0, title.y + 5.0);
        window.frame();
        window.relayout();
    };

    click(&mut window);
    assert!(shows(&window, "F5"));

    click(&mut window);
    assert!(!shows(&window, "F5"));

    keymap.set_own(vec![bind("f6")]);
    window.frame();
    window.relayout();
    click(&mut window);

    assert!(shows(&window, "F6"));
}

#[test]
fn an_item_follows_a_state_and_the_menu_that_it_is_in_stays_open() {
    let (can_save, shows_grid) = (State::new(false), State::new(true));
    let saved = Rc::new(Cell::new(0));
    let counted = saved.clone();
    let bar = MenuBar::new();

    bar.set_standard(false);
    bar.set(vec![
        MenuBarItem::new("File").submenu([
            MenuBarItem::new("Save")
                .enabled(can_save)
                .shortcut(KeyboardShortcut::primary(Key::Letter('S')))
                .action(move || counted.set(counted.get() + 1)),
            MenuBarItem::new("Grid")
                .checked(shows_grid)
                .toggled(move |on| shows_grid.set(on)),
        ]),
    ]);

    let mut window = Window::sized(
        window_layer(bar.wrap(elg_ui::Text::new("Content").into_view())),
        300.0,
        200.0,
    );
    let press_save = |window: &mut Window| {
        let save = window.tree.frame(rows(window)[0]).unwrap();

        window.click(save.x + 5.0, save.y + 5.0);
        window.frame();
    };
    let save_with_keys = || {
        bar.choose_shortcut(&KeyboardShortcut::primary(Key::Letter('S')));
        saved.get()
    };
    let native = || {
        let items = &bar.native_menus()[0].submenu;

        (items[0].enabled, items[1].checked)
    };

    window.frame();
    window.relayout();
    window.click(10.0, 10.0);
    window.frame();
    window.relayout();
    press_save(&mut window);

    let open = rows(&window);

    assert_eq!((open.len(), save_with_keys()), (2, 0));

    if elg_platform::apple_keys() {
        assert_eq!(native(), (false, Some(true)));
    }

    let revision = bar.revision();

    can_save.set(true);
    window.frame();
    window.relayout();

    assert!(bar.revision() > revision, "the system is told");
    assert_eq!(rows(&window), open, "the same rows");

    // The app changes the mark, and choosing the item asks it to.
    let source = bar.current_source();

    bar.choose(&source, 3);
    flush_effects();

    assert!(!shows_grid.get());

    if elg_platform::apple_keys() {
        assert_eq!(native(), (true, Some(false)));
    }

    assert_eq!(save_with_keys(), 1);
    press_save(&mut window);
    assert_eq!(saved.get(), 2);
}

#[test]
fn a_mark_that_follows_a_state_is_not_turned_by_choosing_alone() {
    let bar = MenuBar::new();
    let shows_grid = State::new(false);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let told = asked.clone();

    bar.set_standard(false);
    bar.set(vec![
        MenuBarItem::new("View").submenu([MenuBarItem::new("Grid")
            .checked(shows_grid)
            .toggled(move |on| told.borrow_mut().push(on))]),
    ]);

    let source = bar.current_source();

    bar.choose(&source, 2);
    flush_effects();
    bar.choose(&source, 2);

    assert_eq!(
        *asked.borrow(),
        [true, true],
        "it is still off, as the state says"
    );
}

#[test]
fn an_item_of_menus_that_were_replaced_follows_nothing_more() {
    let bar = MenuBar::new();
    let can_save = State::new(false);
    let given = |title: &str| {
        vec![MenuBarItem::new("File").submenu([MenuBarItem::new(title).enabled(can_save)])]
    };

    bar.set_standard(false);
    bar.set(given("Save"));
    bar.set(vec![MenuBarItem::new("Edit")]);

    let revision = bar.revision();

    can_save.set(true);
    flush_effects();

    assert_eq!(bar.revision(), revision);
}
