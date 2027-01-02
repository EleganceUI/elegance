//! What somebody types into an input whose value is not its text letter by letter: a number, a color, or a text that
//! counts once they are done with it.

use elg_reactive::{Binding, State, untrack};
use std::cell::Cell;
use std::rc::Rc;

/// The text of such an input. It is that of the value, also as the app changes it while the input has focus, until
/// something else is typed. That is held until it is applied, or given up.
pub(crate) struct Draft {
    /// The value as a text. What is no value is refused by not setting it, and the text goes back.
    value: Cell<Binding<String>>,
    /// Counts the bindings that took the place of the first.
    version: State<u64>,
    typed: State<Option<String>>,
}

impl Draft {
    pub fn new(value: Binding<String>) -> Rc<Self> {
        Rc::new(Self {
            value: Cell::new(value),
            version: State::new(0),
            typed: State::new(None),
        })
    }

    pub fn set_value(&self, value: Binding<String>) {
        self.value.set(value);
        self.version.set(self.version.peek() + 1);
    }

    /// The text to show and to edit. `on_typed` hears each edit before it is held, and can apply it at once.
    pub(crate) fn text(self: &Rc<Self>, on_typed: impl Fn(&str) + 'static) -> Binding<String> {
        let (read, write) = (self.clone(), self.clone());

        Binding::new(
            move || {
                read.version.get();

                read.typed.get().unwrap_or_else(|| read.value.get().get())
            },
            move |text: String| {
                on_typed(&text);
                write.hold(text);
            },
        )
    }

    /// A text that is that of the value is nothing typed, also after something was typed and taken back.
    fn hold(&self, text: String) {
        let shown = untrack(|| self.value.get().get());

        self.typed.set((text != shown).then_some(text));
    }

    /// What is typed and not applied. An input whose scope has ended has nothing, though it can be drawn and lose focus
    /// after that, as in a popover that goes out with a motion.
    pub fn typed(&self) -> Option<String> {
        self.typed.is_alive().then(|| self.typed.peek()).flatten()
    }

    pub fn write(&self, text: String) {
        self.value.get().set(text);
    }

    /// Sets the value from what is typed, if something is.
    pub fn apply(&self) {
        if let Some(text) = self.typed() {
            self.typed.set(None);
            self.write(text);
        }
    }

    /// Goes back to the value. Returns whether anything was typed.
    pub fn give_up(&self) -> bool {
        let was_typed = self.typed().is_some();

        if was_typed {
            self.typed.set(None);
        }

        was_typed
    }
}
