//! The app's menus as the main menu of AppKit, which the menu bar of the screen shows. An item that the app is told
//! of sends `chosen:` to an object of this module with its id as its tag; one that AppKit does by itself
//! (`MenuEntry::by_system`) sends its own action up the responder chain, as the menus of Xcode's template do. The
//! keys of an item's shortcut are its key equivalent: AppKit chooses the item for them before the window sees them,
//! unless the app has them first (`MenuEntry::app_has_keys_first`): then the menus only show them.

use crate::{Key, MenuEntry, MenuShortcut, SystemMenuRole, app_item_title};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventModifierFlags,
    NSMenu, NSMenuItem, NSRunningApplication,
};
use objc2_foundation::NSString;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;

define_class!(
    // SAFETY: NSObject has no rules for a subclass, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ElgMenuTarget"]
    struct MenuTarget;

    impl MenuTarget {
        /// An item of the app's was chosen: its tag is its id.
        #[unsafe(method(chosen:))]
        fn chosen(&self, item: &NSMenuItem) {
            if let Ok(id) = u32::try_from(item.tag()) {
                super::chosen(None, id);
            }
        }
    }

    unsafe impl NSObjectProtocol for MenuTarget {}
);

/// The keys of an item as AppKit matches them: the character that the key has without modifiers, and those.
type KeyEquivalent = (String, NSEventModifierFlags);

define_class!(
    /// The main menu, which is asked for the keys of all menus in it before the window that has the keyboard is given a
    /// key. It says no to those that the app has first, so that they come to the window.
    // SAFETY: NSMenu has no rules for a subclass, and this has no `Drop`.
    #[unsafe(super(NSMenu))]
    #[thread_kind = MainThreadOnly]
    #[name = "ElgMenuBar"]
    #[ivars = Vec<KeyEquivalent>]
    struct MainMenu;

    impl MainMenu {
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            // SAFETY: the method of NSMenu, with what it was called with.
            !self.is_for_the_app(event) && unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }
    }

    unsafe impl NSObjectProtocol for MainMenu {}
);

impl MainMenu {
    fn new(mtm: MainThreadMarker, keys_of_the_app: Vec<KeyEquivalent>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(keys_of_the_app);

        // SAFETY: `init` of NSMenu, on an object of a subclass that needs no more than its ivars.
        unsafe { msg_send![super(this), init] }
    }

    fn is_for_the_app(&self, event: &NSEvent) -> bool {
        let held = event.modifierFlags()
            & (NSEventModifierFlags::Command
                | NSEventModifierFlags::Control
                | NSEventModifierFlags::Option
                | NSEventModifierFlags::Shift);
        let text = |text: Option<Retained<NSString>>| text.map(|text| text.to_string());
        let key = key_of(
            text(event.charactersByApplyingModifiers(NSEventModifierFlags::empty())),
            text(event.charactersIgnoringModifiers()),
        );

        key.is_some_and(|key| {
            self.ivars()
                .iter()
                .any(|(of_the_app, with)| *of_the_app == key && *with == held)
        })
    }
}

/// The key of an event as a key equivalent says it: what it types without modifiers, `plain`, unless it has one of
/// AppKit's own characters, which it says with `named`. Those are for the keys that type nothing, as the arrows and F5, of
/// which `plain` is a control character.
fn key_of(plain: Option<String>, named: Option<String>) -> Option<String> {
    let is_named = |key: &String| {
        key.chars()
            .next()
            .is_some_and(|first| ('\u{F700}'..='\u{F7FF}').contains(&first))
    };

    named.filter(is_named).or(plain)
}

/// The keys of the items that the app has first.
fn keys_of_the_app(menus: &[MenuEntry], keys: &mut Vec<KeyEquivalent>) {
    for entry in menus {
        if entry.app_has_keys_first
            && let Some(shortcut) = entry.shortcut
        {
            let (key, held) = key_equivalent(shortcut);

            // A key that AppKit has no character for is in no menu, and would be that of any other such event.
            if !key.is_empty() {
                keys.push((key, held));
            }
        }

        keys_of_the_app(&entry.submenu, keys);
    }
}

impl MenuTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());

        // SAFETY: `init` of NSObject, on an object of a subclass that adds nothing to set up.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    /// What the app's items send their action to. An item does not keep its target: this does, for as long as the
    /// thread lives.
    static TARGET: OnceCell<Retained<MenuTarget>> = const { OnceCell::new() };

    /// The main menu that was made last.
    static MADE: RefCell<Option<Made>> = const { RefCell::new(None) };
}

struct Made {
    bar: Retained<MainMenu>,
    /// The items of its menus by their ids. AppKit puts items of its own among them.
    items: HashMap<u32, Retained<NSMenuItem>>,
}

/// Changes which items of the main menu can be chosen, and their marks, to those of `menus`, which has the same items.
/// Gives whether it did: not where the main menu is no longer the one that was made here.
pub(super) fn update(menus: &[MenuEntry]) -> bool {
    fn change(items: &HashMap<u32, Retained<NSMenuItem>>, entries: &[MenuEntry]) {
        for entry in entries {
            if let Some(item) = items.get(&entry.id) {
                show_state(item, entry);
            }

            change(items, &entry.submenu);
        }
    }

    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let now = NSApplication::sharedApplication(mtm).mainMenu();

    MADE.with(|made| {
        let made = made.borrow();
        let Some(made) = made.as_ref() else {
            return false;
        };
        let is_shown = now.is_some_and(|now| {
            let bar: &NSMenu = &made.bar;

            std::ptr::eq(&*now, bar)
        });

        if is_shown {
            change(&made.items, menus);
        }

        is_shown
    })
}

/// Whether the item can be chosen, and its mark.
fn show_state(item: &NSMenuItem, entry: &MenuEntry) {
    item.setEnabled(entry.enabled);
    item.setState(match entry.checked {
        Some(true) => NSControlStateValueOn,
        _ => NSControlStateValueOff,
    });
}

/// Makes `menus` the main menu of the app. Not on the main thread, which AppKit's menus belong to, nothing is done.
pub(super) fn set(menus: &[MenuEntry]) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let target = TARGET.with(|cell| cell.get_or_init(|| MenuTarget::new(mtm)).clone());
    let name = app_name(mtm);
    let maker = Maker {
        mtm,
        app: &app,
        target: &target,
        name: &name,
        items: RefCell::default(),
    };
    let mut keys = Vec::new();

    keys_of_the_app(menus, &mut keys);

    let bar = MainMenu::new(mtm, keys);

    bar.setAutoenablesItems(false);

    for entry in menus {
        bar.addItem(&maker.item(entry));
    }

    app.setMainMenu(Some(&bar));

    let items = maker.items.take();

    MADE.with(|made| made.replace(Some(Made { bar, items })));
}

/// The name that the app goes by: the bundle's where it has one, its program's file name where it has not.
fn app_name(mtm: MainThreadMarker) -> String {
    let _ = mtm;

    NSRunningApplication::currentApplication()
        .localizedName()
        .map(|name| name.to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "App".to_owned())
}

/// What the items of one menu bar are made with.
struct Maker<'a> {
    mtm: MainThreadMarker,
    app: &'a NSApplication,
    target: &'a MenuTarget,
    name: &'a str,
    /// Those that were made so far, by their ids.
    items: RefCell<HashMap<u32, Retained<NSMenuItem>>>,
}

impl Maker<'_> {
    fn item(&self, entry: &MenuEntry) -> Retained<NSMenuItem> {
        if entry.separator {
            return NSMenuItem::separatorItem(self.mtm);
        }

        let title = self.title(entry);
        let (key, modifiers) = entry
            .shortcut
            .map(key_equivalent)
            .unwrap_or((String::new(), NSEventModifierFlags::empty()));
        let action = self.action(entry);
        // SAFETY: the selector is one of AppKit's actions or `chosen:` of the target, and the strings are AppKit's.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.mtm),
                &NSString::from_str(&title),
                action,
                &NSString::from_str(&key),
            )
        };

        item.setKeyEquivalentModifierMask(modifiers);
        item.setTag(entry.id as isize);
        show_state(&item, entry);

        if entry.id != 0 {
            self.items.borrow_mut().insert(entry.id, item.clone());
        }

        if action == Some(sel!(chosen:)) {
            let target: &AnyObject = self.target.as_ref();

            // SAFETY: the target is kept by this module for as long as the thread lives, and answers `chosen:`.
            unsafe { item.setTarget(Some(target)) };
        }

        if entry.submenu.is_empty() && !is_menu(entry.role) {
            return item;
        }

        let menu = NSMenu::initWithTitle(NSMenu::alloc(self.mtm), &NSString::from_str(&title));

        menu.setAutoenablesItems(false);

        for child in &entry.submenu {
            menu.addItem(&self.item(child));
        }

        match entry.role {
            SystemMenuRole::Services => self.app.setServicesMenu(Some(&menu)),
            SystemMenuRole::Window => self.app.setWindowsMenu(Some(&menu)),
            SystemMenuRole::Help => self.app.setHelpMenu(Some(&menu)),
            _ => {}
        }

        item.setSubmenu(Some(&menu));

        item
    }

    fn title(&self, entry: &MenuEntry) -> String {
        if !entry.title.is_empty() {
            return entry.title.clone();
        }

        app_item_title(entry.role, self.name).unwrap_or_default()
    }

    /// What choosing the item sends: AppKit's own action for what it does by itself, `chosen:` for an item of the
    /// app's, and nothing for a menu.
    fn action(&self, entry: &MenuEntry) -> Option<Sel> {
        if !entry.submenu.is_empty() || is_menu(entry.role) {
            return None;
        }

        if entry.by_system
            && let Some(action) = system_action(entry.role)
        {
            return Some(action);
        }

        (entry.id != 0).then_some(sel!(chosen:))
    }
}

/// Whether an item of the role is a menu, which has items even where it was given none (the services).
fn is_menu(role: SystemMenuRole) -> bool {
    matches!(
        role,
        SystemMenuRole::App
            | SystemMenuRole::Services
            | SystemMenuRole::Window
            | SystemMenuRole::Help
    )
}

/// The action of AppKit that does what the role says, sent to the first responder that takes it.
fn system_action(role: SystemMenuRole) -> Option<Sel> {
    Some(match role {
        SystemMenuRole::About => sel!(orderFrontStandardAboutPanel:),
        SystemMenuRole::Hide => sel!(hide:),
        SystemMenuRole::HideOthers => sel!(hideOtherApplications:),
        SystemMenuRole::ShowAll => sel!(unhideAllApplications:),
        SystemMenuRole::CloseWindow => sel!(performClose:),
        SystemMenuRole::Minimize => sel!(performMiniaturize:),
        SystemMenuRole::Zoom => sel!(performZoom:),
        SystemMenuRole::ToggleFullscreen => sel!(toggleFullScreen:),
        SystemMenuRole::BringAllToFront => sel!(arrangeInFront:),
        _ => return None,
    })
}

/// The key equivalent of a shortcut: the character that AppKit matches, and the modifiers held with it.
fn key_equivalent(shortcut: MenuShortcut) -> KeyEquivalent {
    let function = |code: u32| char::from_u32(code).map(String::from).unwrap_or_default();
    let key = match shortcut.key {
        Key::Letter(c) => c.to_lowercase().collect(),
        Key::Digit(d) => char::from_digit(u32::from(d), 10)
            .map(String::from)
            .unwrap_or_default(),
        // With Shift in the mask, AppKit matches the character that the key has without it.
        Key::Symbol(c) => c.to_string(),
        Key::Function(n @ 1..=35) => function(0xF704 + u32::from(n) - 1),
        Key::Function(_) | Key::Menu | Key::Unknown => String::new(),
        Key::Enter => "\r".to_owned(),
        Key::Escape => "\u{1b}".to_owned(),
        Key::Backspace => "\u{8}".to_owned(),
        Key::Tab => "\t".to_owned(),
        Key::Space => " ".to_owned(),
        Key::Delete => function(0xF728),
        Key::Insert => function(0xF727),
        Key::Home => function(0xF729),
        Key::End => function(0xF72B),
        Key::PageUp => function(0xF72C),
        Key::PageDown => function(0xF72D),
        Key::Up => function(0xF700),
        Key::Down => function(0xF701),
        Key::Left => function(0xF702),
        Key::Right => function(0xF703),
    };
    let held = shortcut.modifiers;
    let mut flags = NSEventModifierFlags::empty();

    flags.set(NSEventModifierFlags::Command, held.super_key);
    flags.set(NSEventModifierFlags::Control, held.control);
    flags.set(NSEventModifierFlags::Option, held.alt);
    flags.set(NSEventModifierFlags::Shift, held.shift);

    (key, flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Modifiers;

    #[test]
    fn a_key_that_types_nothing_is_the_character_that_its_shortcut_has() {
        let of = |key| {
            let shortcut = MenuShortcut {
                key,
                modifiers: Modifiers::default(),
            };

            Some(key_equivalent(shortcut).0)
        };
        let text = |text: &str| Some(text.to_owned());

        // What AppKit says of each key with Command, without its modifiers and ignoring them.
        for (key, plain, named) in [
            (Key::Function(5), "\u{10}", "\u{F708}"),
            (Key::Up, "\u{1e}", "\u{F700}"),
            (Key::Delete, "\u{7f}", "\u{F728}"),
            (Key::Home, "\u{1}", "\u{F729}"),
            (Key::PageDown, "\u{c}", "\u{F72D}"),
            (Key::Backspace, "\u{8}", "\u{7f}"),
            (Key::Tab, "\t", "\u{19}"),
            (Key::Letter('N'), "n", "N"),
        ] {
            assert_eq!(key_of(text(plain), text(named)), of(key), "{key:?}");
        }
    }

    #[test]
    fn a_key_that_no_menu_can_have_is_not_one_that_the_app_has_first() {
        let entry = |key| MenuEntry {
            app_has_keys_first: true,
            shortcut: Some(MenuShortcut {
                key,
                modifiers: Modifiers::default(),
            }),
            ..MenuEntry::default()
        };
        let mut keys = Vec::new();

        keys_of_the_app(&[entry(Key::Menu), entry(Key::Function(5))], &mut keys);

        assert_eq!(keys.len(), 1);
    }

    #[test]
    fn a_shortcut_of_punctuation_is_the_character_without_shift_and_shift_in_the_mask() {
        let (key, held) = key_equivalent(MenuShortcut {
            key: Key::Symbol('/'),
            modifiers: Modifiers {
                shift: true,
                super_key: true,
                ..Modifiers::default()
            },
        });

        assert_eq!(key, "/");
        assert_eq!(
            held,
            NSEventModifierFlags::Command | NSEventModifierFlags::Shift
        );
    }
}
