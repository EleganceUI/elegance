//! Which keys do what: keys for commands, that people can change, apart from the menus that show them.
//!
//! A command is a name, such as `save` or `editor.yank-line`. A [`Keymap`] has [`KeyBinding`]s, each with the keys of a
//! command and, if it is not for everywhere, the context that they are for it in. A command can have as many as it needs.
//! What a command does is said by the views that it is about, with [`on_command`](crate::EventExt::on_command), or by
//! the app.
//!
//! The way of a key goes from the view with focus out, and the keymap goes along: a binding has its turn where the view
//! is that its context fits. So a view has a key first, then the bindings for it, then what is around it, and those
//! without a context come last. Of two at one place the last one wins, and one whose command nothing does leaves the key
//! to the others.

mod context;
mod sequence;

pub use context::KeyContext;
pub use sequence::{KeySequence, KeymapError};

pub(crate) use sequence::types_text;

use crate::events::{KeyEvent, KeyKind};
use crate::menus::menu_bar::KeyboardShortcut;
use context::Path;
use elg_reactive::State;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The keys of a command.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyBinding {
    keys: KeySequence,
    /// None takes the keys away.
    command: Option<Rc<str>>,
    context: Option<KeyContext>,
    repeats: bool,
    before_views: bool,
}

#[crate::dot_helpers]
impl KeyBinding {
    pub fn new(keys: impl Into<KeySequence>, command: impl Into<Rc<str>>) -> Self {
        Self {
            keys: keys.into(),
            command: Some(command.into()),
            context: None,
            repeats: false,
            before_views: false,
        }
    }

    /// Takes the keys away from the bindings that came before, there and in what is around: they are for no command.
    pub fn nothing(keys: impl Into<KeySequence>) -> Self {
        Self {
            command: None,
            ..Self::new(keys, "")
        }
    }

    /// Where the keys are for the command. Without it that is everywhere.
    pub fn context(mut self, context: KeyContext) -> Self {
        self.context = Some(context);

        self
    }

    /// Whether the command runs again and again while the keys are held down.
    pub fn repeats(mut self, repeats: bool) -> Self {
        self.repeats = repeats;

        self
    }

    /// Whether the command has its turn before the views have the key, as for a list of suggestions beside a text that uses
    /// the arrow keys itself.
    pub fn before_views(mut self, before: bool) -> Self {
        self.before_views = before;

        self
    }

    pub fn keys(&self) -> &KeySequence {
        &self.keys
    }

    /// The command, or none if this takes the keys away.
    pub fn command(&self) -> Option<&str> {
        self.command.as_deref()
    }

    /// Whether the command runs while the keys are held down.
    pub(crate) fn goes_on(&self) -> bool {
        self.repeats
    }

    /// Where in `path` it is: how many views are around, with the one that it fits.
    fn depth(&self, path: &Path) -> Option<usize> {
        match &self.context {
            None => Some(0),
            Some(context) => context.depth(path),
        }
    }
}

type Bindings = Rc<Vec<KeyBinding>>;

/// Which keys do what in an app. A clone is the same one. `App::keymap` gives it to an app, and what is changed in it
/// after that counts from then on.
#[derive(Clone)]
pub struct Keymap(Rc<KeymapState>);

struct KeymapState {
    defaults: State<Bindings>,
    own: State<Bindings>,
    /// A sequence that has begun, in whichever window.
    begun: RefCell<Option<Begun>>,
    /// The key that is held down since it was a shortcut.
    held: Cell<Option<KeyboardShortcut>>,
    /// Counts the changes to the bindings.
    revision: Cell<u64>,
}

impl Drop for KeymapState {
    fn drop(&mut self) {
        self.defaults.dispose();
        self.own.dispose();
    }
}

/// The first keys of a sequence, which waits for the next one.
#[derive(Clone)]
pub(crate) struct Begun {
    pub keys: Vec<KeyboardShortcut>,
    /// When it is given up, on the clock of [`elg_core::seconds_now`].
    pub until: f64,
}

/// What some keys are at one place.
#[derive(Default)]
pub(crate) struct Meant {
    /// The bindings, that which wins first.
    pub bindings: Vec<KeyBinding>,
    /// The keys begin a longer sequence.
    pub begins: bool,
    /// The keys were taken away there, so what is around has nothing for them either.
    pub nothing: bool,
}

/// Two are the same if they are clones of one.
impl PartialEq for Keymap {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Default for Keymap {
    fn default() -> Self {
        Self::new()
    }
}

impl Keymap {
    pub fn new() -> Self {
        elg_reactive::without_scope(|| {
            Self(Rc::new(KeymapState {
                defaults: State::new(Rc::default()),
                own: State::new(Rc::default()),
                begun: RefCell::default(),
                held: Cell::default(),
                revision: Cell::default(),
            }))
        })
    }

    /// Sets the bindings that the app comes with, in place of those it had.
    pub fn set_defaults(&self, bindings: Vec<KeyBinding>) -> &Self {
        self.0.defaults.set(Rc::new(bindings));
        self.0.revision.set(self.0.revision.get() + 1);

        self
    }

    /// Sets the bindings that a person made, which win over those that the app comes with.
    pub fn set_own(&self, bindings: Vec<KeyBinding>) -> &Self {
        self.0.own.set(Rc::new(bindings));
        self.0.revision.set(self.0.revision.get() + 1);

        self
    }

    /// The keys that a command has, to show them: those that a person gave it come first, and then those that the app comes
    /// with and that were not given to something else. It is a tracked read.
    pub fn keys_of(&self, command: &str) -> Vec<KeySequence> {
        let (defaults, own) = (self.0.defaults.get(), self.0.own.get());
        let is_of = |binding: &&KeyBinding| binding.command() == Some(command);
        let given_away = |binding: &KeyBinding, later: &[KeyBinding]| {
            later.iter().any(|other| {
                other.keys == binding.keys
                    && other.context == binding.context
                    && other.command != binding.command
            })
        };
        let left = |bindings: &[KeyBinding], after: &[KeyBinding]| {
            let mut left: Vec<KeySequence> = Vec::new();

            for (index, binding) in bindings.iter().enumerate().filter(|(_, one)| is_of(one)) {
                let gone =
                    given_away(binding, &bindings[index + 1..]) || given_away(binding, after);

                if !gone {
                    left.push(binding.keys.clone());
                }
            }

            left
        };
        let mut keys = left(&own, &[]);

        for sequence in left(&defaults, &own) {
            if !keys.contains(&sequence) {
                keys.push(sequence);
            }
        }

        keys
    }

    /// A number that changes with the bindings.
    pub(crate) fn revision(&self) -> u64 {
        self.0.revision.get()
    }

    /// Whether `key` is that of a binding somewhere, or begins it.
    pub(crate) fn has(&self, key: &KeyboardShortcut) -> bool {
        let (defaults, own) = (self.0.defaults.peek(), self.0.own.peek());

        defaults
            .iter()
            .chain(own.iter())
            .any(|binding| binding.command.is_some() && binding.keys.keys().first() == Some(key))
    }

    /// What `keys` are where `depth` of the views of `path` are around: for the bindings that have their turn before the
    /// views, for the others, or for all.
    pub(crate) fn meant(
        &self,
        keys: &[KeyboardShortcut],
        path: &Path,
        depth: usize,
        before_views: Option<bool>,
    ) -> Meant {
        let (defaults, own) = (self.0.defaults.peek(), self.0.own.peek());
        let mut meant = Meant::default();
        let there = own
            .iter()
            .rev()
            .chain(defaults.iter().rev())
            .filter(|binding| {
                binding.keys.keys().starts_with(keys) && binding.depth(path) == Some(depth)
            });

        let mut taken_away: Vec<&KeySequence> = Vec::new();

        for binding in there {
            let is_whole = binding.keys.keys().len() == keys.len();

            if taken_away.contains(&&binding.keys) {
                continue;
            }

            match (&binding.command, is_whole) {
                (None, _) => {
                    taken_away.push(&binding.keys);
                    meant.nothing |= is_whole;
                }
                _ if before_views.is_some_and(|before| before != binding.before_views) => {}
                (Some(_), true) => meant.bindings.push(binding.clone()),
                (Some(_), false) => meant.begins = true,
            }
        }

        meant
    }

    pub(crate) fn begin(&self, begun: Begun) {
        *self.0.begun.borrow_mut() = Some(begun);
    }

    /// The sequence that has begun, which is over by that.
    pub(crate) fn take_begun(&self) -> Option<Begun> {
        self.0.begun.take()
    }

    /// Notes which key went down as a shortcut.
    pub(crate) fn hold(&self, key: KeyboardShortcut) {
        self.0.held.set(Some(key));
    }

    /// A key goes down or up: the one that was held down as a shortcut is not any more, unless this is that again.
    pub(crate) fn note_key(&self, event: &KeyEvent) {
        let is_up = event.kind == KeyKind::Up
            && self.0.held.get().is_some_and(|held| held.key == event.key);

        if is_up || event.kind == KeyKind::Down && !event.repeat {
            self.0.held.set(None);
        }
    }

    pub(crate) fn holds(&self, key: &KeyboardShortcut) -> bool {
        self.0.held.get() == Some(*key)
    }

    /// When the sequence that has begun is given up.
    pub(crate) fn waits_until(&self) -> Option<f64> {
        self.0.begun.borrow().as_ref().map(|begun| begun.until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(keys: &str, command: &str, context: &str) -> KeyBinding {
        let binding = KeyBinding::new(keys.parse::<KeySequence>().unwrap(), command);

        if context.is_empty() {
            binding
        } else {
            binding.context(context.parse().unwrap())
        }
    }

    fn nothing(keys: &str, context: &str) -> KeyBinding {
        KeyBinding {
            command: None,
            ..binding(keys, "", context)
        }
    }

    fn texts(keys: &[KeySequence]) -> Vec<String> {
        keys.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_keys_of_a_command_are_those_of_a_person_and_then_those_of_the_app_that_are_left() {
        let keymap = Keymap::new();

        keymap.set_defaults(vec![
            binding("ctrl-p", "files", ""),
            binding("ctrl-t", "files", ""),
            binding("ctrl-e", "files", ""),
        ]);

        assert_eq!(
            texts(&keymap.keys_of("files")),
            ["ctrl-p", "ctrl-t", "ctrl-e"]
        );

        keymap.set_own(vec![
            binding("f1", "files", ""),
            binding("ctrl-t", "tab", ""),
            nothing("ctrl-e", ""),
            // The same keys somewhere else are not taken away.
            binding("ctrl-p", "print", "page"),
        ]);

        assert_eq!(texts(&keymap.keys_of("files")), ["f1", "ctrl-p"]);
        assert_eq!(texts(&keymap.keys_of("tab")), ["ctrl-t"]);
    }

    #[test]
    fn the_last_binding_comes_first_and_one_that_takes_the_keys_away_hides_those_before() {
        let keymap = Keymap::new();
        let path = [vec!["Editor".to_owned()]];
        let keys = |text: &str| text.parse::<KeySequence>().unwrap();
        let commands = |text: &str, depth| {
            let meant = keymap.meant(keys(text).keys(), &path, depth, Some(false));
            let names: Vec<String> = meant
                .bindings
                .iter()
                .filter_map(|binding| binding.command().map(str::to_owned))
                .collect();

            (names, meant.begins, meant.nothing)
        };
        let named = |names: &[&str]| {
            names
                .iter()
                .map(|&name| name.to_owned())
                .collect::<Vec<_>>()
        };

        keymap.set_defaults(vec![
            binding("y", "one", "Editor"),
            binding("y", "other", "Editor"),
            binding("y y", "both", "Editor"),
            binding("y", "anywhere", ""),
        ]);

        assert_eq!(commands("y", 1), (named(&["other", "one"]), true, false));
        assert_eq!(commands("y y", 1), (named(&["both"]), false, false));
        assert_eq!(commands("y", 0), (named(&["anywhere"]), false, false));

        keymap.set_own(vec![nothing("y", "Editor"), binding("y", "mine", "Editor")]);

        assert_eq!(commands("y", 1), (named(&["mine"]), true, true));

        keymap.set_own(vec![nothing("y y", "Editor")]);

        assert_eq!(commands("y", 1), (named(&["other", "one"]), false, false));
        assert_eq!(commands("y y", 1), (named(&[]), false, true));
    }
}
