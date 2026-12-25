//! The shortcuts of the keymap, which come along the way of a key.

use super::route::{KeyPlace, KeyTarget};
use super::*;
use crate::keymap::{Begun, Keymap, types_text};
use crate::menus::menu_bar::KeyboardShortcut;

/// How long, in seconds, a sequence that has begun waits for its next key.
const SEQUENCE_PAUSE: f64 = 1.0;

/// Who took a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyTaken {
    /// A view, or nothing at all.
    #[default]
    ByView,
    /// A shortcut that is for something in the window.
    ByShortcut,
    /// The app, or a shortcut that is for what is around the window: a menu that was open is not what one is about any
    /// more.
    ByApp,
}

/// A key on its way, as the keymap sees it.
pub(super) struct Shortcuts {
    keymap: Keymap,
    pressed: KeyboardShortcut,
    repeat: bool,
    /// What the views on the way say of themselves, from the outside in, and which of the handlers on the way says it.
    path: Vec<Vec<String>>,
    at: Vec<usize>,
    /// The key would be typed, but is a shortcut in the mode that the view is in: before that types it.
    before_text: bool,
    /// No shortcut is meant by the key.
    over: bool,
    /// The keys were taken away where this turn has come by, so what is around has nothing for them. Every turn along the
    /// way finds that out by itself: what comes before the views is not only for what is inside of what comes after them.
    taken_away: bool,
}

impl Shortcuts {
    /// How many views are around with the one whose handler is the `index`th on the way, if that says something of itself.
    pub fn depth_at(&self, index: usize) -> Option<usize> {
        self.at.iter().position(|at| *at == index).map(|at| at + 1)
    }

    /// The depths, from the inside out, with 0 for what is for everywhere.
    fn depths(&self) -> impl Iterator<Item = usize> + use<> {
        (0..=self.path.len()).rev()
    }

    fn place(&self, depth: usize, route: &[KeyTarget]) -> KeyPlace {
        depth
            .checked_sub(1)
            .map_or(KeyPlace::Around, |index| route[self.at[index]].place)
    }
}

impl EventDispatcher {
    /// The keymap whose shortcuts work in the window.
    pub fn set_keymap(&mut self, keymap: Option<Keymap>) {
        self.keymap = keymap;
    }

    /// Who took the last key.
    pub fn key_taken(&self) -> KeyTaken {
        self.key_taken
    }

    /// What the keymap needs to know of a key and its way. None where there is no keymap, or the key is no shortcut.
    pub(super) fn shortcuts(&self, event: &KeyEvent, route: &[KeyTarget]) -> Option<Shortcuts> {
        let keymap = self.keymap.clone()?;

        // A modifier that goes down is one of those.
        if event.kind != KeyKind::Down || event.key == Key::Unknown {
            return None;
        }

        let pressed = KeyboardShortcut {
            key: event.key,
            modifiers: event.modifiers,
        };
        let (mut path, mut at) = (Vec::new(), Vec::new());

        for (index, handler) in route.iter().enumerate().rev() {
            if let Some(words) = handler.target.key_context() {
                path.push(words.split_whitespace().map(str::to_owned).collect());
                at.push(index);
            }
        }

        let is_plain = || {
            route
                .iter()
                .filter(|handler| handler.place == KeyPlace::Window)
                .find_map(|handler| handler.target.plain_shortcuts())
                .unwrap_or(false)
        };
        let is_text = types_text(&pressed) && self.focus.accepts_text_input();
        let before_text = is_text && is_plain();

        Some(Shortcuts {
            // While a key is held down its shortcut goes on only if it was one from the start.
            over: is_text && !before_text || event.repeat && !keymap.holds(&pressed),
            taken_away: false,
            before_text,
            keymap,
            pressed,
            repeat: event.repeat,
            path,
            at,
        })
    }

    /// Does what the keys that are bound `depth` deep ask for, if a view or the app does that. `before_views` is for the
    /// bindings that have their turn before the views, or for the others, or for all.
    fn shortcut_at(
        &mut self,
        shortcuts: &mut Shortcuts,
        keys: &[KeyboardShortcut],
        depth: usize,
        before_views: Option<bool>,
        route: &[KeyTarget],
    ) -> bool {
        if shortcuts.over || shortcuts.taken_away {
            return false;
        }

        let keymap = shortcuts.keymap.clone();
        let meant = keymap.meant(keys, &shortcuts.path, depth, before_views);

        shortcuts.taken_away = meant.nothing;

        if meant.begins {
            let until = seconds_now() + SEQUENCE_PAUSE;

            keymap.begin(Begun {
                keys: keys.to_vec(),
                until,
            });
            self.sequence_until = Some(until);
            self.taken_by_shortcut(shortcuts, KeyPlace::Window);

            return false;
        }

        for binding in &meant.bindings {
            // It was done as the key went down.
            if shortcuts.repeat && !binding.goes_on() {
                self.taken_by_shortcut(shortcuts, KeyPlace::Window);

                return false;
            }

            if let Some(redraw) = binding
                .command()
                .and_then(|command| self.do_command(command, route))
            {
                self.taken_by_shortcut(shortcuts, shortcuts.place(depth, route));

                return redraw;
            }
        }

        false
    }

    /// Does what the key by itself asks for `depth` deep.
    pub(super) fn own_shortcut_at(
        &mut self,
        shortcuts: &mut Shortcuts,
        depth: usize,
        route: &[KeyTarget],
    ) -> bool {
        let keys = [shortcuts.pressed];

        self.shortcut_at(shortcuts, &keys, depth, Some(false), route)
    }

    fn taken_by_shortcut(&mut self, shortcuts: &Shortcuts, place: KeyPlace) {
        self.consumed = true;
        self.key_taken = if place.is_in_window() {
            KeyTaken::ByShortcut
        } else {
            KeyTaken::ByApp
        };
        shortcuts.keymap.hold(shortcuts.pressed);
    }

    /// Does what `keys` ask for anywhere along the way of the key, from the inside out.
    fn shortcut_along(
        &mut self,
        shortcuts: &mut Shortcuts,
        keys: &[KeyboardShortcut],
        before_views: Option<bool>,
        route: &[KeyTarget],
    ) -> bool {
        let mut redraw = false;

        shortcuts.taken_away = false;

        for depth in shortcuts.depths() {
            if !self.consumed {
                redraw |= self.shortcut_at(shortcuts, keys, depth, before_views, route);
            }
        }

        // The next turn along the way is one of its own.
        shortcuts.taken_away = false;

        redraw
    }

    /// Goes on with a sequence that has begun, or ends it. Also says whether a command ran by that which was not for this
    /// key, after which its way can be another.
    pub(super) fn go_on_with_sequence(
        &mut self,
        shortcuts: &mut Shortcuts,
        route: &[KeyTarget],
    ) -> (bool, bool) {
        let Some(begun) = shortcuts.keymap.take_begun() else {
            return (false, false);
        };

        self.sequence_until = None;

        if shortcuts.repeat {
            // The key that began it is still held down.
            self.sequence_until = Some(begun.until);
            shortcuts.keymap.begin(begun);
            self.taken_by_shortcut(shortcuts, KeyPlace::Window);

            return (false, false);
        }

        if shortcuts.pressed.key == Key::Escape {
            self.taken_by_shortcut(shortcuts, KeyPlace::Window);

            return (false, false);
        }

        // Text is not typed while a sequence waits for its next key.
        let mut keys = begun.keys.clone();
        let was_over = std::mem::take(&mut shortcuts.over);

        keys.push(shortcuts.pressed);

        let redraw = self.shortcut_along(shortcuts, &keys, None, route);

        shortcuts.over = was_over;

        if self.consumed {
            return (redraw, false);
        }

        // It does not go on with this key: what was pressed so far may be a shortcut already.
        let done = self.end_sequence(&begun.keys, shortcuts, route);

        (redraw | done.unwrap_or(false), done.is_some())
    }

    /// Does what the key is bound to that comes before the views have it. Where the key would be typed that is all it is
    /// bound to.
    pub(super) fn first_shortcuts(
        &mut self,
        shortcuts: &mut Shortcuts,
        route: &[KeyTarget],
    ) -> bool {
        let keys = [shortcuts.pressed];
        let which = (!shortcuts.before_text).then_some(true);
        let redraw = self.shortcut_along(shortcuts, &keys, which, route);

        // Every binding had its turn, and what is left of the key is text.
        shortcuts.over |= shortcuts.before_text;

        redraw
    }

    /// Does what the keys of a sequence are for that did not go on. None where that is nothing.
    fn end_sequence(
        &mut self,
        keys: &[KeyboardShortcut],
        shortcuts: &Shortcuts,
        route: &[KeyTarget],
    ) -> Option<bool> {
        for depth in shortcuts.depths() {
            let meant = shortcuts.keymap.meant(keys, &shortcuts.path, depth, None);
            let done = meant
                .bindings
                .iter()
                .filter_map(|binding| binding.command())
                .find_map(|command| self.do_command(command, route));

            if done.is_some() || meant.nothing {
                return done;
            }
        }

        None
    }

    /// The sequence that began in this window has waited long enough.
    pub(super) fn sequence_is_due(&mut self) -> bool {
        let Some(until) = self.sequence_until.filter(|until| *until <= seconds_now()) else {
            return false;
        };

        self.sequence_until = None;

        let Some(keymap) = self.keymap.clone() else {
            return false;
        };

        // It can have gone on in another window.
        if keymap.waits_until() != Some(until) {
            return false;
        }

        let Some(begun) = keymap.take_begun() else {
            return false;
        };
        let route = self.key_route();
        let last = begun.keys[begun.keys.len() - 1];
        let mut event = KeyEvent::new(KeyKind::Down, last.key);

        event.modifiers = last.modifiers;

        self.shortcuts(&event, &route)
            .and_then(|shortcuts| self.end_sequence(&begun.keys, &shortcuts, &route))
            .unwrap_or(false)
    }

    /// A press ends a sequence that has begun, which was about something else.
    pub(super) fn forget_sequence(&mut self) {
        if let Some(keymap) = &self.keymap {
            keymap.take_begun();
        }

        self.sequence_until = None;
    }

    /// Does a command of the keymap as a key that is bound to it would, for a menu that it was chosen in.
    pub fn command(&mut self, command: &str) -> bool {
        self.entry(false, |this| {
            let route = this.key_route();
            let done = this.do_command(command, &route);

            this.consumed = done.is_some();

            done.unwrap_or(false)
        })
    }

    /// Asks the views on the way of a key, and then the app, to do a command. Gives whether it is seen, once one did it.
    fn do_command(&mut self, command: &str, route: &[KeyTarget]) -> Option<bool> {
        route.iter().find_map(|handler| {
            let result = handler.target.command(command);

            if result.redraw {
                handler.tree.invalidate_paint(handler.target.id());
            }

            result.consumed.then_some(result.redraw)
        })
    }
}
