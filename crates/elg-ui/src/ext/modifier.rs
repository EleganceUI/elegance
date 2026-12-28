//! The modifiers that an app writes itself.

use crate::View;
use crate::events::event_element::handling;
use crate::ext::{ModifierFn, ViewModifiers};
use crate::layout::modifiers::{LayoutModifier, layout_modified};
use crate::view::view_modifier::{
    Decorated, DecorationModifier, EffectModified, EffectModifier, EventModifier, ViewModifier,
    modifier_node,
};
use std::rc::Rc;

/// Puts modifiers of the app's own on a view: a [`ViewModifier`], a [`LayoutModifier`], a function.
#[crate::modifier_family(add_modifier)]
pub trait ModifierExt<Out = Self>: Sized {
    /// Takes one modifier: the only method that an implementation by hand has. The others are made of it.
    fn add_modifier(self, modifier: impl ModifierFn) -> Out;

    /// Applies `modifier` to this view.
    fn modifier(self, modifier: impl ViewModifier) -> Out {
        let modifier = Rc::new(modifier);

        self.add_modifier(move |content| modifier_node(content, modifier))
    }

    /// Puts `modifiers` on the view, in the order they were given: a look that several views share as one value.
    fn modifiers(self, modifiers: ViewModifiers) -> Out {
        self.add_modifier(move |content| modifiers.around(content))
    }

    /// A modifier of your own that takes part in layout.
    fn layout_modifier(self, modifier: impl LayoutModifier) -> Out {
        self.add_modifier(layout_modified(modifier))
    }

    /// Hands the view so far to `modifier`, and goes on from what it returns: a modifier of your
    /// own, written as a function, that can be put anywhere in a chain.
    fn apply(self, modifier: impl ModifierFn) -> Out {
        self.add_modifier(modifier)
    }

    /// Applies a modifier that adds a second view.
    fn decoration_modifier(self, modifier: impl DecorationModifier) -> Out {
        let modifier = Rc::new(modifier);

        self.add_modifier(move |content| View::new(Decorated { content, modifier }))
    }

    /// Applies a modifier that changes how the view is drawn and hit.
    fn effect_modifier(self, modifier: impl EffectModifier) -> Out {
        let modifier = Rc::new(modifier);

        self.add_modifier(move |content| View::new(EffectModified { content, modifier }))
    }

    /// Applies a modifier that handles the events of the view.
    fn event_modifier(self, modifier: impl EventModifier) -> Out {
        self.add_modifier(handling(move |_| modifier.make_handler().0))
    }
}
