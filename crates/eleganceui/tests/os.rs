//! The system an app was built for, and the keys of its shortcuts, as the facade names them.

use eleganceui::Os;
use eleganceui::prelude::*;

#[test]
fn the_system_an_app_was_built_for_is_named_by_the_facade() {
    let expected = match std::env::consts::OS {
        "windows" => Os::Windows,
        "macos" => Os::MacOs,
        _ => Os::Linux,
    };

    assert_eq!(Os::current(), expected);
}

#[test]
fn the_keys_of_a_shortcut_are_named_as_on_the_keyboard_of_the_system() {
    let save = KeyboardShortcut::primary(Key::Letter('S'));
    let held = if apple_keys() { "⌘" } else { "Ctrl" };

    assert_eq!(save.modifiers, primary_modifier());
    assert_eq!(save.key_labels(), [held, "S"]);
}
