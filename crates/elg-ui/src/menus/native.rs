//! The menus as they are shown, for a system that shows them itself (`elg_platform::MenuEntry`): the marks that
//! choosing gave, the shortcuts as the app writes them, and which items the system does by itself because the app
//! has nothing of its own for them.

use super::menu_bar::{MenuItemShown, MenuRole, find_menu_item, shortcut_text};
use elg_platform::{MenuEntry, MenuShortcut, SystemMenuRole};
use std::collections::HashMap;

/// What the role is to the system, and whether the system can do it by itself.
fn system_role(role: MenuRole) -> (SystemMenuRole, bool) {
    match role {
        MenuRole::App => (SystemMenuRole::App, false),
        MenuRole::Services => (SystemMenuRole::Services, false),
        MenuRole::Window => (SystemMenuRole::Window, false),
        MenuRole::Help => (SystemMenuRole::Help, false),
        MenuRole::Quit => (SystemMenuRole::Quit, false),
        MenuRole::About => (SystemMenuRole::About, true),
        MenuRole::Hide => (SystemMenuRole::Hide, true),
        MenuRole::HideOthers => (SystemMenuRole::HideOthers, true),
        MenuRole::ShowAll => (SystemMenuRole::ShowAll, true),
        MenuRole::CloseWindow => (SystemMenuRole::CloseWindow, true),
        MenuRole::Minimize => (SystemMenuRole::Minimize, true),
        MenuRole::Zoom => (SystemMenuRole::Zoom, true),
        MenuRole::ToggleFullscreen => (SystemMenuRole::ToggleFullscreen, true),
        MenuRole::BringAllToFront => (SystemMenuRole::BringAllToFront, true),
        _ => (SystemMenuRole::None, false),
    }
}

/// The entries of `shown`, with the marks of `checks`; `source` is what they were shown from.
pub(super) fn entries(
    shown: &[MenuItemShown],
    checks: &HashMap<u32, bool>,
    source: &[super::menu_bar::MenuBarItem],
) -> Vec<MenuEntry> {
    shown
        .iter()
        .map(|item| {
            let (role, system_can) = system_role(item.role);
            let has_action =
                find_menu_item(source, item.id).is_some_and(|given| given.action.is_some());

            MenuEntry {
                id: item.id,
                title: item.title.clone(),
                separator: item.separator,
                enabled: item.enabled,
                checked: item
                    .checked
                    .map(|initial| checks.get(&item.id).copied().unwrap_or(initial)),
                shortcut: item.shortcut.map(|shortcut| MenuShortcut {
                    key: shortcut.key,
                    modifiers: shortcut.modifiers,
                }),
                shortcut_text: item
                    .shortcut
                    .as_ref()
                    .map(shortcut_text)
                    .unwrap_or_default(),
                role,
                by_system: system_can && !has_action,
                submenu: entries(&item.submenu, checks, source),
            }
        })
        .collect()
}
