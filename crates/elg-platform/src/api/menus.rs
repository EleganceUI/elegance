//! The menus of an app as the system shows them, where it has menus of its own (`Platform::shows_menus`): the menu
//! bar of the screen on macOS, the menu bar of each window on Windows. Elsewhere the app draws them in its windows.
//!
//! The platform is given the items as they are to be shown, titles, marks and shortcuts settled, and says which one
//! was chosen by its id (`Event::MenuChosen`); what an item does is the app's.

use crate::{Key, Modifiers};

/// A key and the modifiers held for it, as an item shows it and as the system takes it for the item where the
/// keyboard chooses items of its menus (macOS).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuShortcut {
    pub key: Key,
    pub modifiers: Modifiers,
}

/// What an item is to the system: a menu that it fills or treats as its own, or an item that it names after the app
/// or can do by itself (`MenuEntry::by_system`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SystemMenuRole {
    #[default]
    None,
    /// The menu of the app, which macOS titles with the app's name.
    App,
    /// The menu that the system fills with the services that take what is selected (macOS).
    Services,
    /// The menu that the system adds the app's windows to (macOS).
    Window,
    /// The menu that the system adds a search of the menus to (macOS).
    Help,
    About,
    Hide,
    HideOthers,
    ShowAll,
    CloseWindow,
    Minimize,
    Zoom,
    ToggleFullscreen,
    BringAllToFront,
    /// Always told to the app, which ends as it does.
    Quit,
}

/// An item of the menus: a menu, with items in it, an item that is chosen, or a separator.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MenuEntry {
    /// What `Event::MenuChosen` says when the item is chosen; 0 for one that is never told.
    pub id: u32,
    /// Empty, for an item of the app menu that the system names after the app (`About`, `Hide`, `Quit`), and for
    /// the app menu itself.
    pub title: String,
    pub separator: bool,
    pub enabled: bool,
    pub checked: Option<bool>,
    pub shortcut: Option<MenuShortcut>,
    /// The shortcut as the app writes it, for a system that shows it as text (Windows).
    pub shortcut_text: String,
    /// The keys of the shortcut come to the app as keys, though the item shows them: what they are for depends on where the
    /// focus is, and the app does what the item is for if nothing else takes them.
    pub app_has_keys_first: bool,
    pub role: SystemMenuRole,
    /// The system does what the role says by itself where it has that (macOS), and the item is not told: the app
    /// has nothing of its own to do for it.
    pub by_system: bool,
    pub submenu: Vec<MenuEntry>,
}

/// The name that the system gives an item of the app menu whose title is empty, after the app: what macOS's own
/// apps call them.
pub fn app_item_title(role: SystemMenuRole, app: &str) -> Option<String> {
    match role {
        SystemMenuRole::About => Some(format!("About {app}")),
        SystemMenuRole::Hide => Some(format!("Hide {app}")),
        SystemMenuRole::Quit => Some(format!("Quit {app}")),
        SystemMenuRole::App => Some(app.to_owned()),
        _ => None,
    }
}
