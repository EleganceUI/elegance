//! The menus that an app has on a system whose apps all have them, before it gives any: on macOS the app menu,
//! File, Edit, View, Window and Help, as the menu bar of every Mac app has them. Other systems have none.
//!
//! The menus that an app gives are added to them: a menu of the app's that is one of them (by its role, or its
//! title) puts its items in that menu, where the system's guidelines put an app's, and an item of a role that the
//! menu already has takes the place of the standard one; the app's other menus go between View and Window. They are
//! all left out only when the app says so (`MenuBar::set_standard`).

use super::menu_bar::{MenuBarItem, MenuRole};

/// One of the standard menus, and where the app's items go in it.
struct Standard {
    menu: MenuBarItem,
    /// The index among the menu's items that the app's are put at.
    slot: usize,
}

fn item(role: MenuRole) -> MenuBarItem {
    MenuBarItem::of_role(role)
}

fn separator() -> MenuBarItem {
    MenuBarItem::separator()
}

fn menu(title: &str, role: MenuRole, items: Vec<MenuBarItem>) -> MenuBarItem {
    MenuBarItem::new(title).role(role).submenu(items)
}

/// The standard menus of macOS, in their order, with the app's other menus to go after the third.
fn standard_menus() -> Vec<Standard> {
    vec![
        Standard {
            menu: menu(
                "",
                MenuRole::App,
                vec![
                    item(MenuRole::About),
                    separator(),
                    separator(),
                    menu("Services", MenuRole::Services, Vec::new()),
                    separator(),
                    item(MenuRole::Hide),
                    item(MenuRole::HideOthers),
                    item(MenuRole::ShowAll),
                    separator(),
                    item(MenuRole::Quit),
                ],
            ),
            slot: 2,
        },
        Standard {
            menu: menu(
                "File",
                MenuRole::None,
                vec![separator(), item(MenuRole::CloseWindow)],
            ),
            slot: 0,
        },
        Standard {
            menu: menu(
                "Edit",
                MenuRole::None,
                vec![
                    item(MenuRole::Undo),
                    item(MenuRole::Redo),
                    separator(),
                    item(MenuRole::Cut),
                    item(MenuRole::Copy),
                    item(MenuRole::Paste),
                    item(MenuRole::SelectAll),
                    separator(),
                ],
            ),
            slot: 8,
        },
        Standard {
            menu: menu(
                "View",
                MenuRole::None,
                vec![separator(), item(MenuRole::ToggleFullscreen)],
            ),
            slot: 0,
        },
        Standard {
            menu: menu(
                "Window",
                MenuRole::Window,
                vec![
                    item(MenuRole::Minimize),
                    item(MenuRole::Zoom),
                    separator(),
                    separator(),
                    item(MenuRole::BringAllToFront),
                ],
            ),
            slot: 3,
        },
        Standard {
            menu: menu("Help", MenuRole::Help, Vec::new()),
            slot: 0,
        },
    ]
}

/// The number of standard menus that the app's own menus go after.
const BEFORE_THE_APPS: usize = 4;

/// Whether `given`, a menu of the app's, is the standard `menu`.
fn is_standard(given: &MenuBarItem, menu: &MenuBarItem) -> bool {
    if menu.role != MenuRole::None {
        return given.role == menu.role;
    }

    given.role == MenuRole::None && given.title == menu.title
}

/// The standard menu with the items of the app's `given` in it.
fn merge(standard: Standard, given: &MenuBarItem) -> MenuBarItem {
    let Standard { mut menu, slot } = standard;
    let mut own = Vec::new();

    for item in &given.submenu {
        let taken = item.role != MenuRole::None
            && menu
                .submenu
                .iter_mut()
                .find(|standard| standard.role == item.role)
                .map(|standard| *standard = item.clone())
                .is_some();

        if !taken {
            own.push(item.clone());
        }
    }

    let slot = slot.min(menu.submenu.len());

    menu.submenu.splice(slot..slot, own);

    if !given.title.is_empty() {
        menu.title = given.title.clone();
    }

    menu
}

/// The standard menus with `given`, the app's, added to them.
pub(crate) fn with_standard(given: &[MenuBarItem]) -> Vec<MenuBarItem> {
    let mut result = Vec::new();
    let mut own: Vec<MenuBarItem> = given.to_vec();
    let mut after = Vec::new();

    for (index, standard) in standard_menus().into_iter().enumerate() {
        let found = own
            .iter()
            .position(|menu| is_standard(menu, &standard.menu));
        let merged = match found {
            Some(at) => merge(standard, &own.remove(at)),
            None => standard.menu,
        };

        if index < BEFORE_THE_APPS {
            result.push(merged);
        } else {
            after.push(merged);
        }
    }

    result.extend(own);
    result.extend(after);

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(menus: &[MenuBarItem]) -> Vec<&str> {
        menus.iter().map(|menu| menu.title.as_str()).collect()
    }

    fn roles(menu: &MenuBarItem) -> Vec<MenuRole> {
        menu.submenu.iter().map(|item| item.role).collect()
    }

    #[test]
    fn with_no_menus_of_its_own_an_app_has_the_standard_ones_in_their_order() {
        let menus = with_standard(&[]);

        assert_eq!(
            titles(&menus),
            ["", "File", "Edit", "View", "Window", "Help"]
        );
        assert_eq!(menus[0].role, MenuRole::App);
        assert_eq!(roles(&menus[0]).last(), Some(&MenuRole::Quit));
        assert!(roles(&menus[2]).contains(&MenuRole::Paste));
    }

    #[test]
    fn a_menu_of_the_apps_that_is_a_standard_one_puts_its_items_where_an_apps_go() {
        let menus = with_standard(&[
            MenuBarItem::new("File").submenu([MenuBarItem::new("New"), MenuBarItem::new("Open")]),
            MenuBarItem::new("Edit").submenu([MenuBarItem::new("Find")]),
        ]);
        let file = &menus[1];
        let edit = &menus[2];

        assert_eq!(
            titles(&menus),
            ["", "File", "Edit", "View", "Window", "Help"]
        );
        assert_eq!(titles(&file.submenu)[..2], ["New", "Open"]);
        assert_eq!(roles(file).last(), Some(&MenuRole::CloseWindow));
        assert_eq!(
            edit.submenu.last().map(|item| item.title.as_str()),
            Some("Find")
        );
        assert_eq!(roles(edit)[0], MenuRole::Undo);
    }

    #[test]
    fn an_item_of_a_role_that_the_menu_has_takes_the_place_of_the_standard_one() {
        let about = MenuBarItem::of_role(MenuRole::About).action(|| {});
        let settings = MenuBarItem::of_role(MenuRole::Settings).action(|| {});
        let menus = with_standard(&[MenuBarItem::new("")
            .role(MenuRole::App)
            .submenu([about, settings])]);
        let app = &menus[0];
        let abouts = app
            .submenu
            .iter()
            .filter(|item| item.role == MenuRole::About)
            .count();

        assert_eq!(abouts, 1);
        assert!(
            app.submenu[0].action.is_some(),
            "the app's About, in the standard's place"
        );
        assert_eq!(app.submenu[2].role, MenuRole::Settings);
    }

    #[test]
    fn the_apps_other_menus_go_between_view_and_window() {
        let menus = with_standard(&[
            MenuBarItem::new("Tools").submenu([MenuBarItem::new("Run")]),
            MenuBarItem::new("Help")
                .role(MenuRole::Help)
                .submenu([MenuBarItem::new("Guide")]),
        ]);

        assert_eq!(
            titles(&menus),
            ["", "File", "Edit", "View", "Tools", "Window", "Help"]
        );
        assert_eq!(titles(&menus[6].submenu), ["Guide"]);
    }
}
