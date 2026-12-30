//! Whose a key is that an item of the menus shows, on macOS: the menu bar chooses the item before the window that has the
//! keyboard is given the key, unless the app has it first.
//!
//! The other systems choose no items for keys. It is one program, as AppKit wants its menus on the main thread. The
//! window is never shown, and the keys are made here and only the menu bar is asked for them.

fn main() {
    #[cfg(target_os = "macos")]
    macos::main();

    #[cfg(not(target_os = "macos"))]
    println!("menu_keys: the menus of this system choose no items for keys, skipping");
}

#[cfg(target_os = "macos")]
mod macos {
    use elg_platform::windowing::WinitPlatform;
    use elg_platform::{Key, MenuEntry, MenuShortcut, Modifiers, Platform, WindowDesc, WindowId};
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{ClassType, MainThreadMarker, msg_send};
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::{NSPoint, NSString};

    pub fn main() {
        if !elg_platform::system_has_display() {
            println!("menu_keys: no display, skipping");

            return;
        }

        if let Err(message) = run() {
            eprintln!("menu_keys: {message}");
            std::process::exit(1);
        }

        println!("menu_keys: ok");
    }

    fn item(id: u32, title: &str, key: Key, shift: bool, app_has_keys_first: bool) -> MenuEntry {
        MenuEntry {
            id,
            title: title.to_owned(),
            enabled: true,
            shortcut: Some(MenuShortcut {
                key,
                modifiers: Modifiers {
                    super_key: true,
                    shift,
                    ..Modifiers::default()
                },
            }),
            app_has_keys_first,
            ..MenuEntry::default()
        }
    }

    /// Whether the menu bar chooses an item for the key that has `code` on the keyboard and types `types`.
    fn menu_takes(types: &str, code: u16, held: NSEventModifierFlags) -> Result<bool, String> {
        let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
        let types = NSString::from_str(types);
        // SAFETY: the method of NSEvent with arguments of its types; nil is allowed for the context.
        let event: Option<Retained<NSEvent>> = unsafe {
            msg_send![
                NSEvent::class(),
                keyEventWithType: NSEventType::KeyDown,
                location: NSPoint::new(0.0, 0.0),
                modifierFlags: held,
                timestamp: 0.0f64,
                windowNumber: 0isize,
                context: std::ptr::null_mut::<AnyObject>(),
                characters: &*types,
                charactersIgnoringModifiers: &*types,
                isARepeat: false,
                keyCode: code,
            ]
        };
        let event = event.ok_or("no event")?;
        let menu = NSApplication::sharedApplication(mtm)
            .mainMenu()
            .ok_or("no menu bar")?;

        Ok(menu.performKeyEquivalent(&event))
    }

    fn run() -> Result<(), String> {
        let mut platform = WinitPlatform::new().map_err(|error| error.to_string())?;
        let window = platform
            .create_window(&WindowDesc::default())
            .map_err(|error| error.to_string())?;
        let command = NSEventModifierFlags::Command;
        let with_shift = command | NSEventModifierFlags::Shift;

        platform.set_menus(
            window,
            &[MenuEntry {
                id: 1,
                title: "File".to_owned(),
                enabled: true,
                submenu: vec![
                    item(2, "New", Key::Letter('N'), false, true),
                    item(3, "Open", Key::Letter('O'), false, false),
                    item(4, "Open Folder", Key::Letter('O'), true, true),
                ],
                ..MenuEntry::default()
            }],
        );

        for (what, types, code, held, takes) in [
            ("a key that the app has first", "n", 45, command, false),
            ("a key that the menu has", "o", 31, command, true),
            (
                "the same one with Shift, which the app has first",
                "O",
                31,
                with_shift,
                false,
            ),
            ("a key of no item", "p", 35, command, false),
        ] {
            let took = menu_takes(types, code, held)?;

            if took != takes {
                return Err(format!("{what}: the menu bar took it: {took}"));
            }
        }

        items_change_in_the_menu_that_is_there(&mut platform, window)?;
        platform.destroy_window(window);

        Ok(())
    }

    /// Another menu would close the one that is open.
    fn items_change_in_the_menu_that_is_there(
        platform: &mut WinitPlatform,
        window: WindowId,
    ) -> Result<(), String> {
        let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
        let bar = || NSApplication::sharedApplication(mtm).mainMenu();
        let menus = |title: &str, enabled: bool| {
            [MenuEntry {
                id: 1,
                title: "File".to_owned(),
                enabled: true,
                submenu: vec![MenuEntry {
                    enabled,
                    checked: Some(enabled),
                    ..item(2, title, Key::Letter('S'), false, false)
                }],
                ..MenuEntry::default()
            }]
        };

        platform.set_menus(window, &menus("Save", false));

        let before = bar().ok_or("no menu bar")?;
        let save = before
            .itemAtIndex(0)
            .and_then(|file| file.submenu())
            .and_then(|file| file.itemAtIndex(0))
            .ok_or("no item")?;

        platform.set_menus(window, &menus("Save", true));

        if bar().as_ref() != Some(&before) || !save.isEnabled() || save.state() != 1 {
            return Err("an item that can be chosen now is not changed where it is".to_owned());
        }

        platform.set_menus(window, &menus("Save All", true));

        if bar().as_ref() == Some(&before) {
            return Err("an item with another title is not shown".to_owned());
        }

        Ok(())
    }
}
