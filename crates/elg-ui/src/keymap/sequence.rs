//! Keys that are pressed one after the other, and how they are written.

use crate::menus::menu_bar::{KeyboardShortcut, shortcut_text};
use elg_platform::{Key, Modifiers, primary_modifier};
use std::fmt;
use std::str::FromStr;

/// What is wrong with the text of keys or of a context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeymapError(pub(super) String);

impl fmt::Display for KeymapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for KeymapError {}

/// One key with its modifiers, or several of them that are pressed one after the other.
///
/// It is made of a [`KeyboardShortcut`] or of several, or read from text. It has at least one key. There the keys have spaces between them, and a
/// key has its modifiers before it: `primary-shift-p`, `y y`, `ctrl-k ctrl-s`, `f5`.
///
/// - The modifiers are `ctrl`, `alt`, `shift`, `cmd` (the Windows key where there is no Command) and `primary`, which is
///   Command with Apple's keys and Control elsewhere.
/// - A key that types something is written as what it types without Shift: `a`, `7`, `/`. The others are `enter`,
///   `escape`, `backspace`, `tab`, `space`, `delete`, `insert`, `home`, `end`, `pageup`, `pagedown`, `left`, `right`,
///   `up`, `down`, `menu`, and `f1` to `f12`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeySequence(Vec<KeyboardShortcut>);

impl KeySequence {
    /// The keys, in the order that they are pressed in.
    pub fn keys(&self) -> &[KeyboardShortcut] {
        &self.0
    }

    /// The keys as they are shown to people, as in a menu: `Ctrl+K Ctrl+S`, or `⌘K ⌘S` with Apple's keys.
    pub fn text(&self) -> String {
        let keys: Vec<String> = self.0.iter().map(shortcut_text).collect();

        keys.join(" ")
    }
}

impl From<KeyboardShortcut> for KeySequence {
    fn from(key: KeyboardShortcut) -> Self {
        Self(vec![key])
    }
}

impl<const N: usize> From<[KeyboardShortcut; N]> for KeySequence {
    fn from(keys: [KeyboardShortcut; N]) -> Self {
        const { assert!(N > 0, "a sequence of keys has at least one") };

        Self(keys.into())
    }
}

/// The names of keys that type nothing.
const NAMES: [(&str, Key); 17] = [
    ("enter", Key::Enter),
    ("escape", Key::Escape),
    ("backspace", Key::Backspace),
    ("tab", Key::Tab),
    ("space", Key::Space),
    ("delete", Key::Delete),
    ("insert", Key::Insert),
    ("home", Key::Home),
    ("end", Key::End),
    ("pageup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("left", Key::Left),
    ("right", Key::Right),
    ("up", Key::Up),
    ("down", Key::Down),
    ("menu", Key::Menu),
    ("esc", Key::Escape),
];

fn key_named(name: &str) -> Option<Key> {
    let mut letters = name.chars();

    if let (Some(only), None) = (letters.next(), letters.next()) {
        return match only {
            letter if letter.is_ascii_alphabetic() => {
                Some(Key::Letter(letter.to_ascii_uppercase()))
            }
            digit if digit.is_ascii_digit() => Some(Key::Digit(digit as u8 - b'0')),
            symbol if symbol.is_ascii_punctuation() => Some(Key::Symbol(symbol)),
            _ => None,
        };
    }

    if let Some(number) = name.strip_prefix('f').and_then(|n| n.parse().ok()) {
        return (1..=12).contains(&number).then_some(Key::Function(number));
    }

    NAMES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, key)| *key)
}

fn read_key(text: &str) -> Result<KeyboardShortcut, KeymapError> {
    let lower = text.to_ascii_lowercase();
    // A key can be the minus that is between it and its modifiers.
    let (held, name) = match lower.strip_suffix("--") {
        Some(held) => (Some(held), "-"),
        None => lower
            .rsplit_once('-')
            .filter(|(_, name)| !name.is_empty())
            .map_or((None, lower.as_str()), |(held, name)| (Some(held), name)),
    };
    let mut modifiers = Modifiers::default();

    for word in held.iter().flat_map(|held| held.split('-')) {
        match word {
            "" => {
                return Err(KeymapError(format!(
                    "A modifier is missing before a “-” in “{text}”"
                )));
            }
            "ctrl" | "control" => modifiers.control = true,
            "alt" | "option" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            "cmd" | "super" | "win" => modifiers.super_key = true,
            "primary" => {
                let primary = primary_modifier();

                modifiers.control |= primary.control;
                modifiers.super_key |= primary.super_key;
            }
            _ => return Err(KeymapError(format!("“{word}” in “{text}” is no modifier"))),
        }
    }

    let key = key_named(name).ok_or_else(|| KeymapError(format!("“{text}” is no key")))?;

    Ok(KeyboardShortcut { key, modifiers })
}

impl FromStr for KeySequence {
    type Err = KeymapError;

    fn from_str(text: &str) -> Result<Self, KeymapError> {
        let keys: Vec<KeyboardShortcut> = text
            .split_whitespace()
            .map(read_key)
            .collect::<Result<_, _>>()?;

        if keys.is_empty() {
            return Err(KeymapError("There is no key".to_owned()));
        }

        Ok(Self(keys))
    }
}

/// The text that the keys are read from. It has no `primary`: that is a different key on another system.
impl fmt::Display for KeySequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, shortcut) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }

            let held = shortcut.modifiers;

            for (on, name) in [
                (held.control, "ctrl-"),
                (held.alt, "alt-"),
                (held.shift, "shift-"),
                (held.super_key, "cmd-"),
            ] {
                if on {
                    f.write_str(name)?;
                }
            }

            match shortcut.key {
                Key::Letter(letter) => write!(f, "{}", letter.to_ascii_lowercase())?,
                Key::Digit(digit) => write!(f, "{digit}")?,
                Key::Symbol(symbol) => write!(f, "{symbol}")?,
                Key::Function(number) => write!(f, "f{number}")?,
                key => f.write_str(
                    NAMES
                        .iter()
                        .find(|(_, of)| *of == key)
                        .map_or("", |(name, _)| name),
                )?,
            }
        }

        Ok(())
    }
}

/// Whether the key types text, so that it is no shortcut where one types.
pub(crate) fn types_text(shortcut: &KeyboardShortcut) -> bool {
    let held = shortcut.modifiers;
    let types = matches!(
        shortcut.key,
        Key::Letter(_) | Key::Digit(_) | Key::Symbol(_) | Key::Space
    );

    types && !held.control && !held.alt && !held.super_key
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> KeySequence {
        text.parse().unwrap()
    }

    fn with(key: Key, set: impl Fn(&mut Modifiers)) -> KeyboardShortcut {
        let mut modifiers = Modifiers::default();

        set(&mut modifiers);

        KeyboardShortcut { key, modifiers }
    }

    #[test]
    fn keys_are_read_with_their_modifiers_and_one_after_the_other() {
        let y = with(Key::Letter('Y'), |_| {});

        assert_eq!(read("y y"), [y, y].into());
        assert_eq!(
            read("primary-shift-P"),
            KeyboardShortcut {
                key: Key::Letter('P'),
                modifiers: Modifiers {
                    shift: true,
                    ..primary_modifier()
                },
            }
            .into()
        );
        assert_eq!(
            read("ctrl-k  ctrl-/"),
            [
                with(Key::Letter('K'), |held| held.control = true),
                with(Key::Symbol('/'), |held| held.control = true),
            ]
            .into()
        );
        assert_eq!(read("f12"), with(Key::Function(12), |_| {}).into());
        assert_eq!(read("f"), with(Key::Letter('F'), |_| {}).into());
        assert_eq!(
            read("alt-7"),
            with(Key::Digit(7), |held| held.alt = true).into()
        );
        assert_eq!(
            read("shift-tab"),
            with(Key::Tab, |held| held.shift = true).into()
        );
    }

    #[test]
    fn the_minus_is_a_key_and_what_is_between_modifiers() {
        assert_eq!(read("-"), with(Key::Symbol('-'), |_| {}).into());
        assert_eq!(
            read("cmd--"),
            with(Key::Symbol('-'), |held| held.super_key = true).into()
        );
        assert_eq!(
            read("ctrl-shift--"),
            with(Key::Symbol('-'), |held| {
                held.control = true;
                held.shift = true;
            })
            .into()
        );
    }

    #[test]
    fn what_is_written_is_read_as_the_same_keys() {
        for text in [
            "ctrl-alt-shift-cmd-a",
            "y y",
            "ctrl--",
            "escape",
            "f5",
            "shift-pagedown space 7 [",
        ] {
            assert_eq!(read(text).to_string(), text);
        }
    }

    #[test]
    fn text_that_is_no_key_is_refused() {
        for text in [
            "",
            " ",
            "ctrl-",
            "hyper-a",
            "ab",
            "f13",
            "f0",
            "ctrl-shift",
            "é",
            "--",
            "-a",
            "ctrl--a",
            "ctrl---",
        ] {
            assert!(text.parse::<KeySequence>().is_err(), "{text}");
        }
    }
}
