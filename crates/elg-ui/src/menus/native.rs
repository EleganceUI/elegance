//! The menus as they are shown, for a system that shows them itself (`elg_platform::MenuEntry`): the marks that
//! choosing gave, the shortcuts as the app writes them, and which items the system does by itself because the app
//! has nothing of its own for them.

use super::menu_bar::{MenuItemShown, MenuRole, find_menu_item, match_shortcut};
use crate::keymap::Keymap;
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

/// Whether the app can do itself what the role is for that the system can do.
fn app_can(role: MenuRole) -> bool {
    matches!(
        role,
        MenuRole::CloseWindow | MenuRole::Minimize | MenuRole::Zoom
    )
}

/// What the app has keys for, which come to it before the menus of the system take them.
pub(super) struct KeysOfTheApp<'a> {
    pub keymap: Option<&'a Keymap>,
    /// The menus of the app that are not the system's.
    pub beside: &'a [MenuItemShown],
}

/// The entries of `shown`, with the marks of `checks`; `source` is what they were shown from.
pub(super) fn entries(
    shown: &[MenuItemShown],
    checks: &HashMap<u32, bool>,
    source: &[super::menu_bar::MenuBarItem],
    app: &KeysOfTheApp<'_>,
) -> Vec<MenuEntry> {
    shown
        .iter()
        .map(|item| {
            let (role, system_can) = system_role(item.role);
            let has_action = find_menu_item(source, item.id)
                .is_some_and(|given| given.action.is_some() || given.command.is_some());
            let by_system = system_can && !has_action;
            let only = item.keys.as_ref().and_then(|keys| match keys.keys() {
                [only] => Some(*only),
                _ => None,
            });
            // The keymap can have nothing for the key where one is, and then it comes to what the app can do of these.
            let is_bound =
                only.is_some_and(|key| app.keymap.is_some_and(|keymap| keymap.has(&key)));
            let is_beside = only.is_some_and(|key| match_shortcut(app.beside, &key) != 0);

            MenuEntry {
                id: item.id,
                title: item.title.clone(),
                separator: item.separator,
                enabled: item.enabled,
                checked: item
                    .checked
                    .map(|initial| checks.get(&item.id).copied().unwrap_or(initial)),
                shortcut: only.map(|shortcut| MenuShortcut {
                    key: shortcut.key,
                    modifiers: shortcut.modifiers,
                }),
                shortcut_text: item
                    .keys
                    .as_ref()
                    .map(|keys| keys.text())
                    .unwrap_or_default(),
                app_has_keys_first: item.command.is_some()
                    || is_beside
                    || is_bound && (!by_system || app_can(item.role)),
                role,
                by_system,
                submenu: entries(&item.submenu, checks, source, app),
            }
        })
        .collect()
}
