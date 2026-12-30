//! The menu bar of an app: the menus it gives, as items with titles, shortcuts and actions; what
//! the platform shows of them; and the bar that is drawn in a window where the system has none.

use crate::controls::button::{Button, ButtonConfiguration, ButtonStyle};
use crate::controls::separator::Separator;
use crate::environment::prop::{IntoProp, Prop};
use crate::environment::{Environment, EnvironmentKey, EnvironmentValues};
use crate::events::callback;
use crate::events::handlers::keeps_focus_on_press;
use crate::ext::BasicView;
use crate::ext::{EventExt, LayoutExt, OverlayExt, Placement};
use crate::keymap::{KeySequence, Keymap};
use crate::layout::frame::Length;
use crate::menus::menu::{Menu, MenuItem, Submenu};
use crate::menus::menu_bar_style::{
    DefaultMenuBarStyle, MenuBarConfiguration, MenuBarStyle, MenuBarTitleConfiguration,
    SharedMenuBarStyle,
};
use crate::menus::native::KeysOfTheApp;
use crate::stacks::{HStack, VStack};
use crate::tree::WindowContentKey;
use crate::view::branch::If;
use crate::view::foreach::ForEach;
use crate::view::{IntoView, View};
use elg_core::Os;
use elg_platform::{Key, Modifiers, primary_modifier};
use elg_reactive::{Scope, State, effect, untrack};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// A key with the modifiers held for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyboardShortcut {
    pub key: Key,
    pub modifiers: Modifiers,
}

impl KeyboardShortcut {
    /// The key with the modifier that shortcuts are made with: Command on macOS, Control elsewhere.
    pub fn primary(key: Key) -> Self {
        Self {
            key,
            modifiers: primary_modifier(),
        }
    }

    /// What is on each of the keys, for a view that draws them one by one: `⇧`, `⌘` and `Z` with Apple's keys, and
    /// `Ctrl`, `Shift` and `Z` with the others. [`shortcut_text`] has them as one text.
    pub fn key_labels(&self) -> Vec<String> {
        key_labels_for(self, elg_platform::apple_keys())
    }

    fn with(key: Key, extra: impl FnOnce(&mut Modifiers)) -> Self {
        let mut modifiers = primary_modifier();

        extra(&mut modifiers);

        Self { key, modifiers }
    }
}

/// What a menu item is for, which gives it a title, a shortcut and something to do where it has
/// none of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuRole {
    #[default]
    None,
    App,
    Window,
    Help,
    About,
    Settings,
    Quit,
    Hide,
    HideOthers,
    ShowAll,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Minimize,
    Zoom,
    ToggleFullscreen,
    /// The menu that the system fills with the services that take what is selected (macOS).
    Services,
    CloseWindow,
    BringAllToFront,
}

/// An item of the menu bar: a menu, with items in it, or one of those, or a separator.
#[derive(Clone)]
pub struct MenuBarItem {
    /// Empty, with no role and no items: a separator. With a role, the title of the role.
    pub title: String,
    pub action: Option<Rc<dyn Fn()>>,
    /// An item with a check mark. Choosing turns a mark that is given as a plain value on or off; one that follows a state
    /// is as that says.
    pub checked: Option<Prop<bool>>,
    /// Told the mark that choosing gave the item.
    pub toggled: Option<Rc<dyn Fn(bool)>>,
    pub enabled: Prop<bool>,
    pub shortcut: Option<KeyboardShortcut>,
    /// The command of the keymap that choosing the item asks for.
    pub command: Option<Rc<str>>,
    pub role: MenuRole,
    pub submenu: Vec<MenuBarItem>,
}

impl Default for MenuBarItem {
    fn default() -> Self {
        Self {
            title: String::new(),
            action: None,
            checked: None,
            toggled: None,
            enabled: true.into_prop(),
            shortcut: None,
            command: None,
            role: MenuRole::None,
            submenu: Vec::new(),
        }
    }
}

#[crate::dot_helpers]
impl MenuBarItem {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    pub fn separator() -> Self {
        Self::default()
    }

    /// An item for a role, with its title and shortcut.
    pub fn of_role(role: MenuRole) -> Self {
        Self {
            role,
            ..Self::default()
        }
    }

    pub fn action(mut self, action: impl FnMut() + 'static) -> Self {
        self.action = Some(callback::action(action));

        self
    }

    /// Gives the item a check mark, which is there while `checked` is true. Choosing the item turns a mark that is given
    /// as a plain value on or off. One that is given as a state or a closure follows that, and `toggled` or the action of
    /// the item changes it.
    pub fn checked(mut self, checked: impl IntoProp<bool>) -> Self {
        self.checked = Some(checked.into_prop());

        self
    }

    pub fn toggled(mut self, toggled: impl FnMut(bool) + 'static) -> Self {
        self.toggled = Some(callback::action_of(toggled));

        self
    }

    /// Whether the item can be chosen: `.enabled(can_save)`. The menus follow a state or a closure while they are shown, and
    /// one that is open stays open.
    pub fn enabled(mut self, enabled: impl IntoProp<bool>) -> Self {
        self.enabled = enabled.into_prop();

        self
    }

    /// Whether what is shown of the item changes by itself.
    fn follows_state(&self) -> bool {
        self.enabled.is_reactive() || self.checked.as_ref().is_some_and(Prop::is_reactive)
    }

    /// What of the item changes while it is shown, with the mark that choosing gave it, if it did. A tracked read.
    fn state(&self, chosen: Option<bool>) -> ItemState {
        let environment = EnvironmentValues::default();

        ItemState {
            enabled: self.enabled.get(&environment),
            checked: self.checked.as_ref().map(|checked| {
                let mark = checked.get(&environment);

                chosen.filter(|_| !checked.is_reactive()).unwrap_or(mark)
            }),
        }
    }

    pub fn shortcut(mut self, shortcut: KeyboardShortcut) -> Self {
        self.shortcut = Some(shortcut);

        self
    }

    /// Asks for `command` as the keys do that the app's [`Keymap`] has for it: the views around the one with focus have it
    /// first, and then the app. The item shows the first of those keys, and no shortcut of its own.
    pub fn command(mut self, command: impl Into<Rc<str>>) -> Self {
        self.command = Some(command.into());

        self
    }

    pub fn role(mut self, role: MenuRole) -> Self {
        self.role = role;

        self
    }

    pub fn submenu(mut self, items: impl IntoIterator<Item = MenuBarItem>) -> Self {
        self.submenu = items.into_iter().collect();

        self
    }
}

/// What of an item changes while it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ItemState {
    enabled: bool,
    checked: Option<bool>,
}

/// What choosing an item does: it is given the menus the item was shown from, and its id.
pub type MenuCommand = Rc<dyn Fn(&MenuSource, u32)>;

/// The menus an app gave, shared by the items that came from them.
pub type MenuSource = Rc<Vec<MenuBarItem>>;

/// An item as it is shown, with what the platform makes of it.
#[derive(Clone)]
pub struct MenuItemShown {
    /// Where it is in the menus the app gave, counting from 1 in a walk that goes down into each
    /// item before the next; 0 for separators and for menus that were added.
    pub id: u32,
    pub title: String,
    pub separator: bool,
    pub enabled: bool,
    pub checked: Option<bool>,
    /// The shortcut that chooses the item. One that is for a command has none: its keys are the keymap's.
    pub shortcut: Option<KeyboardShortcut>,
    /// The keys that are shown with the item.
    pub keys: Option<KeySequence>,
    pub command: Option<Rc<str>>,
    pub role: MenuRole,
    pub submenu: Vec<MenuItemShown>,
    /// The menus it was shown from, in which its id is that of its item.
    pub source: Option<MenuSource>,
}

impl PartialEq for MenuItemShown {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.title == other.title
            && self.separator == other.separator
            && self.enabled == other.enabled
            && self.checked == other.checked
            && self.shortcut == other.shortcut
            && self.keys == other.keys
            && self.command == other.command
            && self.role == other.role
            && self.submenu == other.submenu
            && match (&self.source, &other.source) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

fn macos_only(role: MenuRole) -> bool {
    matches!(
        role,
        MenuRole::Hide
            | MenuRole::HideOthers
            | MenuRole::ShowAll
            | MenuRole::ToggleFullscreen
            | MenuRole::Services
            | MenuRole::BringAllToFront
    )
}

fn standard_title(role: MenuRole, macos: bool) -> &'static str {
    match role {
        MenuRole::About => {
            if macos {
                ""
            } else {
                "About"
            }
        }
        MenuRole::Settings => {
            if macos {
                "Settings…"
            } else {
                "Settings"
            }
        }
        MenuRole::Quit => {
            if macos {
                ""
            } else if Os::current() == Os::Windows {
                "Exit"
            } else {
                "Quit"
            }
        }
        MenuRole::HideOthers => "Hide Others",
        MenuRole::ShowAll => "Show All",
        MenuRole::Undo => "Undo",
        MenuRole::Redo => "Redo",
        MenuRole::Cut => "Cut",
        MenuRole::Copy => "Copy",
        MenuRole::Paste => "Paste",
        MenuRole::SelectAll => "Select All",
        MenuRole::Minimize => "Minimize",
        MenuRole::Zoom => {
            if macos {
                "Zoom"
            } else {
                "Maximize"
            }
        }
        MenuRole::ToggleFullscreen => "Enter Full Screen",
        MenuRole::Services => "Services",
        MenuRole::CloseWindow => {
            if macos {
                "Close Window"
            } else {
                "Close"
            }
        }
        MenuRole::BringAllToFront => "Bring All to Front",
        MenuRole::Window => "Window",
        MenuRole::Help => "Help",
        _ => "",
    }
}

/// The shortcut that a role has where the item has none of its own.
pub fn standard_shortcut(role: MenuRole) -> Option<KeyboardShortcut> {
    let letter = |c: char| Key::Letter(c);

    match role {
        MenuRole::Quit if Os::current() == Os::Windows => None,
        MenuRole::Quit => Some(KeyboardShortcut::primary(letter('Q'))),
        MenuRole::Hide => Some(KeyboardShortcut::primary(letter('H'))),
        MenuRole::HideOthers => Some(KeyboardShortcut::with(letter('H'), |m| m.alt = true)),
        MenuRole::Undo => Some(KeyboardShortcut::primary(letter('Z'))),
        MenuRole::Redo if Os::current() == Os::Windows => {
            Some(KeyboardShortcut::primary(letter('Y')))
        }
        MenuRole::Redo => Some(KeyboardShortcut::with(letter('Z'), |m| m.shift = true)),
        MenuRole::Cut => Some(KeyboardShortcut::primary(letter('X'))),
        MenuRole::Copy => Some(KeyboardShortcut::primary(letter('C'))),
        MenuRole::Paste => Some(KeyboardShortcut::primary(letter('V'))),
        MenuRole::SelectAll => Some(KeyboardShortcut::primary(letter('A'))),
        MenuRole::CloseWindow => Some(KeyboardShortcut::primary(letter('W'))),
        MenuRole::Minimize if (Os::current() == Os::MacOs) => {
            Some(KeyboardShortcut::primary(letter('M')))
        }
        MenuRole::ToggleFullscreen => {
            Some(KeyboardShortcut::with(letter('F'), |m| m.control = true))
        }
        _ => None,
    }
}

/// The key that an item of a role gives the view with focus: what editing is done with.
pub fn edit_key(role: MenuRole) -> Option<KeyboardShortcut> {
    let letter = |c: char| Key::Letter(c);

    match role {
        MenuRole::Undo => Some(KeyboardShortcut::primary(letter('Z'))),
        MenuRole::Redo => Some(KeyboardShortcut::with(letter('Z'), |m| m.shift = true)),
        MenuRole::Cut => Some(KeyboardShortcut::primary(letter('X'))),
        MenuRole::Copy => Some(KeyboardShortcut::primary(letter('C'))),
        MenuRole::Paste => Some(KeyboardShortcut::primary(letter('V'))),
        MenuRole::SelectAll => Some(KeyboardShortcut::primary(letter('A'))),
        _ => None,
    }
}

/// The sign that Apple's menus have for a key that types nothing.
fn apple_sign(key: Key) -> Option<&'static str> {
    Some(match key {
        Key::Enter => "↩",
        Key::Escape => "⎋",
        Key::Backspace => "⌫",
        Key::Delete => "⌦",
        Key::Tab => "⇥",
        Key::Home => "↖",
        Key::End => "↘",
        Key::PageUp => "⇞",
        Key::PageDown => "⇟",
        Key::Left => "←",
        Key::Right => "→",
        Key::Up => "↑",
        Key::Down => "↓",
        _ => return None,
    })
}

fn key_name(key: Key, apple: bool) -> String {
    if apple && let Some(sign) = apple_sign(key) {
        return sign.to_owned();
    }

    match key {
        Key::Letter(c) => c.to_string(),
        Key::Digit(d) => d.to_string(),
        Key::Symbol(c) => c.to_string(),
        Key::Function(n) => format!("F{n}"),
        Key::Enter => "Enter".to_owned(),
        Key::Escape => "Esc".to_owned(),
        Key::Backspace => "Backspace".to_owned(),
        Key::Tab => "Tab".to_owned(),
        Key::Space => "Space".to_owned(),
        Key::Delete => "Del".to_owned(),
        Key::Insert => "Ins".to_owned(),
        Key::Home => "Home".to_owned(),
        Key::End => "End".to_owned(),
        Key::PageUp => "PgUp".to_owned(),
        Key::PageDown => "PgDn".to_owned(),
        Key::Left => "Left".to_owned(),
        Key::Right => "Right".to_owned(),
        Key::Up => "Up".to_owned(),
        Key::Down => "Down".to_owned(),
        Key::Menu | Key::Unknown => String::new(),
    }
}

/// A shortcut as it is written next to an item: `Ctrl+Shift+Z` and `Backspace`, and `⇧⌘Z` and `⌫` with Apple's keys
/// (a page in a browser on a Mac: macOS shows its menus itself).
pub fn shortcut_text(shortcut: &KeyboardShortcut) -> String {
    shortcut_text_for(shortcut, elg_platform::apple_keys())
}

/// A shortcut as it is written with Apple's keys or the others'.
fn shortcut_text_for(shortcut: &KeyboardShortcut, apple: bool) -> String {
    key_labels_for(shortcut, apple).join(if apple { "" } else { "+" })
}

/// The keys of a shortcut with Apple's symbols, or with the others' words: the modifiers, in the order that the system
/// has them in, and then the key.
fn key_labels_for(shortcut: &KeyboardShortcut, apple: bool) -> Vec<String> {
    let held = &shortcut.modifiers;
    let super_key = if Os::current() == Os::Windows {
        "Win"
    } else {
        "Super"
    };
    let marks = if apple {
        ["⌃", "⌥", "⇧", "⌘"]
    } else {
        ["Ctrl", "Alt", "Shift", super_key]
    };

    [held.control, held.alt, held.shift, held.super_key]
        .into_iter()
        .zip(marks)
        .filter(|(is_held, _)| *is_held)
        .map(|(_, mark)| mark.to_owned())
        .chain(Some(key_name(shortcut.key, apple)).filter(|name| !name.is_empty()))
        .collect()
}

fn keeps(item: &MenuBarItem, macos: bool) -> bool {
    if !macos && macos_only(item.role) {
        return false;
    }

    // Nothing to do without an action or a command.
    macos
        || item.action.is_some()
        || item.command.is_some()
        || !matches!(item.role, MenuRole::About | MenuRole::Settings)
}

fn resolve_item(item: &MenuBarItem, id: &mut u32, macos: bool) -> MenuItemShown {
    let own = *id;

    *id += 1;

    let mut submenu = Vec::new();

    for child in &item.submenu {
        if keeps(child, macos) {
            submenu.push(resolve_item(child, id, macos));
        } else {
            // What is left out still has its place in the count.
            *id += 1;

            let mut stack = vec![child];

            while let Some(next) = stack.pop() {
                for grandchild in &next.submenu {
                    *id += 1;

                    stack.push(grandchild);
                }
            }
        }
    }

    let shortcut = match item.command {
        Some(_) => None,
        None => item.shortcut.or_else(|| standard_shortcut(item.role)),
    };
    let state = untrack(|| item.state(None));

    MenuItemShown {
        id: own,
        title: if item.title.is_empty() {
            standard_title(item.role, macos).to_owned()
        } else {
            item.title.clone()
        },
        separator: item.title.is_empty() && item.role == MenuRole::None && item.submenu.is_empty(),
        enabled: state.enabled,
        checked: state.checked,
        shortcut,
        keys: shortcut.map(KeySequence::from),
        command: item.command.clone(),
        role: item.role,
        submenu,
        source: None,
    }
}

/// Leaves out separators at the ends and in a row, which leaving items out can make.
fn tidy(items: &mut Vec<MenuItemShown>) {
    let mut kept: Vec<MenuItemShown> = Vec::new();

    for mut item in std::mem::take(items) {
        tidy(&mut item.submenu);

        if item.separator && kept.last().is_none_or(|last| last.separator) {
            continue;
        }

        kept.push(item);
    }

    while kept.last().is_some_and(|last| last.separator) {
        kept.pop();
    }

    *items = kept;
}

fn attach(items: &mut [MenuItemShown], source: &MenuSource) {
    for item in items {
        if item.id != 0 {
            item.source = Some(source.clone());
        }

        attach(&mut item.submenu, source);
    }
}

/// The menus as they are shown: what is only for macOS and has nothing to do elsewhere is left out,
/// roles have their titles and shortcuts, and elsewhere the items of the app menu join the first
/// menu, ahead of its own.
pub fn resolve_menus(menus: &MenuSource, macos: bool) -> Vec<MenuItemShown> {
    let mut result = Vec::new();
    let mut app_items = Vec::new();
    let mut id = 1;

    for menu in menus.iter() {
        let resolved = resolve_item(menu, &mut id, macos);

        if !macos && menu.role == MenuRole::App {
            app_items.extend(resolved.submenu);

            continue;
        }

        result.push(resolved);
    }

    if !app_items.is_empty() {
        if result.is_empty() {
            result.push(MenuItemShown {
                id: 0,
                title: "File".to_owned(),
                separator: false,
                enabled: true,
                checked: None,
                shortcut: None,
                keys: None,
                command: None,
                role: MenuRole::None,
                submenu: Vec::new(),
                source: None,
            });
        }

        let first = &mut result[0].submenu;

        if !first.is_empty() {
            app_items.push(MenuItemShown {
                id: 0,
                title: String::new(),
                separator: true,
                enabled: true,
                checked: None,
                shortcut: None,
                keys: None,
                command: None,
                role: MenuRole::None,
                submenu: Vec::new(),
                source: None,
            });
        }

        first.splice(0..0, app_items);
    }

    tidy(&mut result);
    attach(&mut result, menus);

    result
}

/// The items of `menus`, those in others too, with their ids.
fn with_ids(menus: &[MenuBarItem]) -> impl Iterator<Item = (u32, &MenuBarItem)> {
    let mut stack: Vec<&MenuBarItem> = menus.iter().rev().collect();
    let walk = std::iter::from_fn(move || {
        let item = stack.pop()?;

        stack.extend(item.submenu.iter().rev());

        Some(item)
    });

    (1..).zip(walk)
}

/// The item of `menus` that has `id`.
pub fn find_menu_item(menus: &[MenuBarItem], id: u32) -> Option<&MenuBarItem> {
    with_ids(menus)
        .find(|(at, _)| *at == id)
        .map(|(_, item)| item)
}

/// The id of the first item with an action that `shortcut` is the shortcut of; 0 for none. An item
/// that is not enabled has no shortcut, nor do the items in it.
pub fn match_shortcut(menus: &[MenuItemShown], shortcut: &KeyboardShortcut) -> u32 {
    for item in menus {
        if !item.enabled {
            continue;
        }

        if item.submenu.is_empty() && item.shortcut.as_ref() == Some(shortcut) {
            return item.id;
        }

        let found = match_shortcut(&item.submenu, shortcut);

        if found != 0 {
            return found;
        }
    }

    0
}

/// What a chosen item asks of the window or the app, beyond what it does by its own action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuRequest {
    Quit,
    Minimize,
    Zoom,
    CloseWindow,
    /// The key to give the view with focus.
    Key(KeyboardShortcut),
    /// The command to do.
    Command(Rc<str>),
}

/// Who shows the menu bar of an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuBarPlacement {
    /// The system where it has menus of its own (macOS and Windows), and Elegance at the top of each window where it has
    /// none.
    #[default]
    Automatic,
    /// The system, and nobody where it has none.
    Native,
    /// Elegance, at the top of each window.
    InWindow,
    /// Nobody, unless the app has a [`MenuBarView`] somewhere in a window, which Elegance draws. The shortcuts of the items
    /// work either way.
    Hidden,
}

struct BarState {
    /// What the app gave.
    menus: RefCell<Vec<MenuBarItem>>,
    /// The marks that choosing gave to items with one that is their own.
    checks: RefCell<HashMap<u32, bool>>,
    source: RefCell<MenuSource>,
    /// The menus as they were given. What of their items changed since is in `states`, so that a menu that is open is not
    /// made again for it.
    shown: State<Vec<MenuItemShown>>,
    states: State<HashMap<u32, ItemState>>,
    /// Looks at the states again when what the items follow changes.
    following: RefCell<Option<Scope>>,
    /// Where the keys of commands are from.
    keymap: State<Option<Keymap>>,
    macos: bool,
    placement: Cell<MenuBarPlacement>,
    /// What the menu bar of the screen has on macOS where the app's menus are not in it.
    screen: RefCell<Option<MenuSource>>,
    style: RefCell<SharedMenuBarStyle>,
    /// Whether the system's standard menus are shown with the app's (`standard`).
    standard: Cell<bool>,
    /// Counts the changes to what is shown, the marks included.
    revision: Cell<u64>,
}

impl Drop for BarState {
    fn drop(&mut self) {
        self.following.take();
        self.shown.dispose();
        self.states.dispose();
        self.keymap.dispose();
    }
}

impl BarState {
    /// Looks at what of the items changes while they are shown. A tracked read of what the items follow.
    fn look(&self) {
        // Copied, as this asks the app, which can give other menus.
        let source = self.source.borrow().clone();
        let checks = self.checks.borrow().clone();
        let states: HashMap<u32, ItemState> = with_ids(&source)
            .map(|(id, item)| (id, item.state(checks.get(&id).copied())))
            .collect();

        if self.states.peek_with(|before| *before != states) {
            self.states.set(states);
            self.changed();
        }
    }

    fn changed(&self) {
        self.revision.set(self.revision.get() + 1);
    }

    /// Puts what the items are now in `items`. A tracked read.
    fn bring_up_to_date(&self, items: &mut [MenuItemShown]) {
        for item in items {
            if let Some(state) = self.states.with(|states| states.get(&item.id).copied()) {
                item.enabled = state.enabled;
                item.checked = state.checked;
            }

            self.bring_up_to_date(&mut item.submenu);
        }
    }
}

/// The menu bar of an app, shared by its windows.
#[derive(Clone)]
pub struct MenuBar {
    state: Rc<BarState>,
    /// What was chosen here asks for.
    requests: Rc<RefCell<Vec<MenuRequest>>>,
}

impl Default for MenuBar {
    fn default() -> Self {
        Self::new()
    }
}

impl MenuBar {
    pub fn new() -> Self {
        let macos = Os::current() == Os::MacOs;
        let shown = elg_reactive::without_scope(|| State::new(Vec::new()));
        let states = elg_reactive::without_scope(|| State::new(HashMap::new()));
        let keymap = elg_reactive::without_scope(|| State::new(None));
        let bar = Self {
            state: Rc::new(BarState {
                menus: RefCell::new(Vec::new()),
                checks: RefCell::new(HashMap::new()),
                shown,
                source: RefCell::new(Rc::default()),
                states,
                following: RefCell::default(),
                keymap,
                macos,
                placement: Cell::default(),
                screen: RefCell::default(),
                style: RefCell::new(Rc::new(DefaultMenuBarStyle)),
                standard: Cell::new(macos),
                revision: Cell::new(0),
            }),
            requests: Rc::default(),
        };

        bar.show();

        bar
    }

    /// Gives the menus, which are added to the system's standard menus where it has them (macOS) unless they are
    /// turned off. The marks that were chosen so far are forgotten.
    pub fn set(&self, menus: Vec<MenuBarItem>) {
        *self.state.menus.borrow_mut() = menus;

        self.show();
    }

    /// Whether the system's standard menus are shown, with the app's added to them: on macOS the app menu, File,
    /// Edit, View, Window and Help, which are there unless this turns them off; other systems have none. With them
    /// off, the app's menus are all there is, and none is none.
    pub fn set_standard(&self, standard: bool) {
        if self.state.standard.replace(standard) != standard {
            self.show();
        }
    }

    /// Who shows the bar. A window that draws it does so from the start.
    pub fn set_placement(&self, placement: MenuBarPlacement) {
        if self.state.placement.replace(placement) != placement {
            self.show();
        }
    }

    /// Whether the menus of the app are for the system.
    fn is_native(&self) -> bool {
        matches!(
            self.state.placement.get(),
            MenuBarPlacement::Automatic | MenuBarPlacement::Native
        )
    }

    /// Whether each window has the bar at its top, on a system that shows menus itself or not.
    pub fn is_in_window(&self, system_shows: bool) -> bool {
        match self.state.placement.get() {
            MenuBarPlacement::Automatic => !system_shows,
            MenuBarPlacement::InWindow => true,
            MenuBarPlacement::Native | MenuBarPlacement::Hidden => false,
        }
    }

    /// How the bar looks where it is drawn in a window. A bar that is there already keeps its look.
    pub fn set_style(&self, style: impl MenuBarStyle) {
        *self.state.style.borrow_mut() = Rc::new(style);
    }

    /// The keymap whose keys are shown with the items that are for a command.
    pub fn set_keymap(&self, keymap: &Keymap) {
        let next = self.revision() + 1;

        self.state.keymap.set(Some(keymap.clone()));
        // The keymap counts its own changes, and one that has fewer than the one before must not take it back.
        self.state
            .revision
            .set(next.saturating_sub(keymap.revision()));
    }

    /// The menus with the keys that the commands of their items have now. It is a tracked read.
    fn with_keys(&self) -> Vec<MenuItemShown> {
        fn fill(items: &mut [MenuItemShown], keymap: &Keymap) {
            for item in items {
                if let Some(command) = &item.command {
                    item.keys = keymap.keys_of(command).into_iter().next();
                }

                fill(&mut item.submenu, keymap);
            }
        }

        let mut items = self.state.shown.get();

        if let Some(keymap) = self.state.keymap.get() {
            fill(&mut items, &keymap);
        }

        items
    }

    /// Shows the menus that were given, with the standard ones where they are on.
    fn show(&self) {
        let state = &self.state;
        let given = state.menus.borrow().clone();
        // Drawn in a window, the menus are those of any other system.
        let as_macos = state.macos && self.is_native();
        let has_standard = state.standard.get() && state.macos;
        let menus = if has_standard && as_macos {
            super::standard::with_standard(&given)
        } else {
            given
        };
        let source: MenuSource = Rc::new(menus);

        *state.screen.borrow_mut() =
            (has_standard && !as_macos).then(|| Rc::new(super::standard::with_standard(&[])));

        state.following.take();
        state.checks.borrow_mut().clear();
        *state.source.borrow_mut() = source.clone();
        state.shown.set(resolve_menus(&source, as_macos));
        untrack(|| state.look());
        state.changed();

        if with_ids(&source).any(|(_, item)| item.follows_state()) {
            let scope = Scope::new();
            let state = Rc::downgrade(state);

            scope.run(|| {
                effect(move || {
                    if let Some(state) = state.upgrade() {
                        state.look();
                    }
                });
            });

            *self.state.following.borrow_mut() = Some(scope);
        }
    }

    /// The menus with their keys and with what their items are now.
    fn now(&self) -> Vec<MenuItemShown> {
        untrack(|| {
            let mut items = self.with_keys();

            self.state.bring_up_to_date(&mut items);

            items
        })
    }

    /// A number that changes when what is shown changes, the marks and the keys of the items included.
    pub fn revision(&self) -> u64 {
        let keymap = self.state.keymap.peek();

        self.state.revision.get() + keymap.map_or(0, |keymap| keymap.revision())
    }

    /// The menus as they are shown, with the marks that choosing gave, for a system that shows them itself. Where the bar is
    /// not for the system there are none, but on macOS, which always has a bar, there are the standard ones.
    pub fn native_menus(&self) -> Vec<elg_platform::MenuEntry> {
        let state = &self.state;

        if !self.is_native() {
            let keymap = state.keymap.peek();
            let screen = state.screen.borrow();

            return screen.as_ref().map_or_else(Vec::new, |menus| {
                let shown = resolve_menus(menus, true);
                let of_the_app = self.now();

                super::native::entries(
                    &shown,
                    menus,
                    &KeysOfTheApp {
                        keymap: keymap.as_ref(),
                        beside: &of_the_app,
                    },
                )
            });
        }

        let source = state.source.borrow();
        let keymap = state.keymap.peek();

        super::native::entries(
            &self.now(),
            &source,
            &KeysOfTheApp {
                keymap: keymap.as_ref(),
                beside: &[],
            },
        )
    }

    /// The menus that the shown items came from.
    pub fn current_source(&self) -> MenuSource {
        self.state.source.borrow().clone()
    }

    /// The same menus for a window that draws them, which is asked for what is chosen there.
    pub fn for_window(&self) -> Self {
        Self {
            state: self.state.clone(),
            requests: Rc::default(),
        }
    }

    /// The menus that [`native_menus`](Self::native_menus) came from.
    pub fn native_source(&self) -> MenuSource {
        let screen = self.state.screen.borrow().clone();

        screen.unwrap_or_else(|| self.current_source())
    }

    /// What is asked of the window or the app by what was chosen, since this was last called.
    pub fn take_requests(&self) -> Vec<MenuRequest> {
        std::mem::take(&mut self.requests.borrow_mut())
    }

    /// Chooses the item that has `id` in `source`, which is the menus it was shown from; an id is
    /// never looked for in menus that were given since, where it may be another item.
    pub fn choose(&self, source: &MenuSource, id: u32) {
        let state = &self.state;
        let Some(found) = find_menu_item(source, id) else {
            return;
        };

        // Copied: its callbacks may give the app other menus.
        let item = found.clone();
        let current = Rc::ptr_eq(source, &state.source.borrow());
        let known = state
            .states
            .peek_with(|states| states.get(&id).copied().filter(|_| current));
        let now = known.unwrap_or_else(|| untrack(|| item.state(None)));

        if !now.enabled {
            return;
        }

        if let Some(was) = now.checked {
            // Menus that were replaced have nothing shown to update.
            if current {
                state.checks.borrow_mut().insert(id, !was);
                untrack(|| state.look());
            }

            if let Some(toggled) = &item.toggled {
                toggled(!was);
            }
        }

        // An action replaces what the role does.
        if let Some(action) = &item.action {
            action();

            return;
        }

        if let Some(command) = item.command {
            self.requests
                .borrow_mut()
                .push(MenuRequest::Command(command));

            return;
        }

        let request = match item.role {
            MenuRole::Quit => Some(MenuRequest::Quit),
            MenuRole::Minimize => Some(MenuRequest::Minimize),
            MenuRole::Zoom => Some(MenuRequest::Zoom),
            MenuRole::CloseWindow => Some(MenuRequest::CloseWindow),
            role => edit_key(role).map(MenuRequest::Key),
        };

        if let Some(request) = request {
            self.requests.borrow_mut().push(request);
        }
    }

    /// Chooses the item of the shown menus that `shortcut` is for, or of those that the screen has beside them, which leaves
    /// to the app the keys that the app can have something else for. Gives whether there is one.
    pub fn choose_shortcut(&self, shortcut: &KeyboardShortcut) -> bool {
        let shown = self.state.source.borrow().clone();
        let mut found = (match_shortcut(&self.now(), shortcut), shown);

        if found.0 == 0
            && let Some(screen) = self.state.screen.borrow().clone()
        {
            found = (
                match_shortcut(&resolve_menus(&screen, true), shortcut),
                screen,
            );
        }

        let (id, source) = found;

        if id != 0 {
            self.choose(&source, id);
        }

        id != 0
    }

    /// The bar as a window draws it: `placed` where the app has it, or across the top.
    fn view(&self, placed: bool) -> View {
        let shown = self.state.shown;
        let (menus, choose) = (self.clone(), self.clone());
        let states = self.state.states;
        let style = self.state.style.borrow().clone();
        let bar = bar_view(
            Prop::from_fn(move || menus.with_keys()),
            Rc::new(move |source: &MenuSource, id| choose.choose(source, id)),
            StatesShown {
                checked: Rc::new(move |id| {
                    states.with(|states| states.get(&id).and_then(|state| state.checked))
                        == Some(true)
                }),
                enabled: Rc::new(move |item| {
                    states
                        .with(|states| states.get(&item.id).copied())
                        .map_or(item.enabled, |state| state.enabled)
                }),
            },
            style,
            placed,
        );

        If::new(Prop::from_fn(move || !shown.get().is_empty()), bar).into_view()
    }

    /// The bar for the top of a window, and `content` under it.
    pub fn wrap(&self, content: View) -> View {
        VStack::new()
            .spacing(0.0)
            .child(self.view(false))
            .child(
                content
                    .frame_with(|o| o.width(Length::Fill).height(Length::Fill))
                    .layout_value::<WindowContentKey>(()),
            )
            .into_view()
    }
}

/// What a bar that is drawn asks of its items while they are shown. Tracked reads.
#[derive(Clone)]
struct StatesShown {
    checked: Rc<dyn Fn(u32) -> bool>,
    enabled: Rc<dyn Fn(&MenuItemShown) -> bool>,
}

impl StatesShown {
    fn is_disabled(&self, item: &MenuItemShown) -> Prop<bool> {
        let (enabled, item) = (self.enabled.clone(), item.clone());

        Prop::from_fn(move || !enabled(&item))
    }
}

fn menu_entries(items: &[MenuItemShown], command: MenuCommand, states: StatesShown) -> View {
    let mut views = Vec::new();

    for item in items {
        if item.separator {
            views.push(Separator::horizontal().into_view());

            continue;
        }

        let view = if item.submenu.is_empty() {
            let (run, source, id) = (command.clone(), item.source.clone(), item.id);
            let mut entry = MenuItem::new(item.title.clone(), move || {
                if let Some(source) = &source {
                    run(source, id);
                }
            });

            if let Some(keys) = &item.keys {
                entry = entry.shortcut(keys.text());
            }

            if item.checked.is_some() {
                let (checked, id) = (states.checked.clone(), item.id);

                entry = entry.checked(Prop::from_fn(move || checked(id)));
            }

            entry.into_view()
        } else {
            let (submenu, command, states) =
                (item.submenu.clone(), command.clone(), states.clone());

            Submenu::new(item.title.clone(), move || {
                menu_entries(&submenu, command.clone(), states.clone())
            })
            .into_view()
        };

        views.push(view.disabled(states.is_disabled(item)));
    }

    Menu::new().children(views).into_view()
}

/// The menu bar that the views below are in the window of.
pub struct MenuBarKey;

impl EnvironmentKey for MenuBarKey {
    type Value = Option<MenuBar>;

    const NAME: &'static str = "MenuBar";

    fn default_value(_: &EnvironmentValues) -> Self::Value {
        None
    }
}

/// The menu bar of the app at a place of its own in a window, as in a title bar that the app draws. The app says with
/// [`MenuBarPlacement::Hidden`] that nobody else shows it.
#[derive(Debug, Clone, Copy, Default)]
pub struct MenuBarView;

#[crate::dot_helpers]
impl MenuBarView {
    pub fn new() -> Self {
        Self
    }
}

impl IntoView for MenuBarView {
    fn into_view(self) -> View {
        View::component(|| {
            Environment::<MenuBarKey>::new()
                .get()
                .map_or_else(View::empty, |bar| bar.view(true))
        })
    }
}

impl BasicView for MenuBarView {}

/// Draws the button of a menu as the style of the bar says, which knows whether the menu is open.
struct TitleStyle {
    bar: SharedMenuBarStyle,
    open: State<bool>,
}

impl ButtonStyle for TitleStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        self.bar.make_title(MenuBarTitleConfiguration {
            button,
            open: self.open,
        })
    }
}

/// The bar across the top of a window: a button for each menu, which opens it.
pub fn menu_bar_view(
    menus: Prop<Vec<MenuItemShown>>,
    command: MenuCommand,
    checked: Rc<dyn Fn(u32) -> bool>,
) -> View {
    let states = StatesShown {
        checked,
        enabled: Rc::new(|item| item.enabled),
    };

    bar_view(menus, command, states, Rc::new(DefaultMenuBarStyle), false)
}

fn bar_view(
    menus: Prop<Vec<MenuItemShown>>,
    command: MenuCommand,
    states: StatesShown,
    style: SharedMenuBarStyle,
    placed: bool,
) -> View {
    let indexed = Prop::from_environment(move |environment| {
        menus
            .get(environment)
            .into_iter()
            .enumerate()
            .collect::<Vec<_>>()
    });
    let look = style.clone();
    let titles = HStack::new()
        .spacing(0.0)
        .child(ForEach::new(
            indexed,
            |entry: &(usize, MenuItemShown)| entry.0,
            move |entry: &(usize, MenuItemShown)| {
                let menu = entry.1.clone();
                let is_disabled = states.is_disabled(&menu);
                let (command, states) = (command.clone(), states.clone());
                let (submenu, bar) = (menu.submenu.clone(), look.clone());
                let open = State::new(false);

                Button::new(menu.title.clone(), move || open.set(true))
                    .style(TitleStyle { bar, open })
                    .menu(open, move || {
                        menu_entries(&submenu, command.clone(), states.clone())
                    })
                    .disabled(is_disabled)
            },
        ))
        .into_view();

    // What is chosen is for the view with focus: it keeps that.
    keeps_focus_on_press(style.make_body(MenuBarConfiguration { titles, placed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shortcut(
        key: Key,
        control: bool,
        alt: bool,
        shift: bool,
        super_key: bool,
    ) -> KeyboardShortcut {
        KeyboardShortcut {
            key,
            modifiers: Modifiers {
                shift,
                control,
                alt,
                super_key,
            },
        }
    }

    #[test]
    fn a_shortcut_is_written_with_apples_symbols_in_apples_order_or_with_words() {
        let redo = shortcut(Key::Letter('Z'), false, false, true, true);
        let every = shortcut(Key::Function(5), true, true, true, true);
        let comment = shortcut(Key::Symbol('/'), false, false, false, true);

        assert_eq!(shortcut_text_for(&redo, true), "⇧⌘Z");
        assert_eq!(shortcut_text_for(&comment, true), "⌘/");
        assert_eq!(shortcut_text_for(&every, true), "⌃⌥⇧⌘F5");
        assert_eq!(
            shortcut_text_for(&every, false).replace("Win+", "Super+"),
            "Ctrl+Alt+Shift+Super+F5"
        );
    }

    #[test]
    fn a_key_that_types_nothing_is_a_sign_with_apples_keys_and_a_word_with_the_others() {
        let text =
            |key, apple| shortcut_text_for(&shortcut(key, false, false, false, false), apple);

        for (key, sign, word) in [
            (Key::Enter, "↩", "Enter"),
            (Key::Escape, "⎋", "Esc"),
            (Key::Backspace, "⌫", "Backspace"),
            (Key::Delete, "⌦", "Del"),
            (Key::Tab, "⇥", "Tab"),
            (Key::Up, "↑", "Up"),
            (Key::PageDown, "⇟", "PgDn"),
            // Apple's menus have a word for it too.
            (Key::Space, "Space", "Space"),
        ] {
            assert_eq!(
                (text(key, true), text(key, false)),
                (sign.into(), word.into())
            );
        }
    }

    #[test]
    fn the_keys_of_a_shortcut_are_named_one_by_one_and_one_with_no_name_is_left_out() {
        let zoom = shortcut(Key::Symbol('+'), true, false, true, false);
        let nameless = shortcut(Key::Unknown, true, false, false, false);

        assert_eq!(key_labels_for(&zoom, true), ["⌃", "⇧", "+"]);
        assert_eq!(key_labels_for(&zoom, false), ["Ctrl", "Shift", "+"]);
        assert_eq!(key_labels_for(&nameless, false), ["Ctrl"]);
        assert_eq!(shortcut_text_for(&nameless, false), "Ctrl");
    }
}
