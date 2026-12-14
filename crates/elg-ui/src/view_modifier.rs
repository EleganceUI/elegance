//! Modifiers of an app's own that are made of other modifiers.

use crate::tree::ElementId;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use std::rc::Rc;

/// A modifier made of others, which the app names and reuses:
///
/// ```ignore
/// struct Card;
///
/// impl ViewModifier for Card {
///     fn body(&self, content: View) -> View {
///         content.padding(16).background(Color::WHITE)
///     }
/// }
///
/// text.modifier(Card)
/// ```
pub trait ViewModifier: 'static {
    /// What shows in the place of `content`, the view that is modified: usually `content` with
    /// modifiers applied. Called each time the modified view is mounted.
    fn body(&self, content: View) -> View;
}

struct Modified {
    content: View,
    modifier: Rc<dyn ViewModifier>,
}

impl ViewNode for Modified {
    fn lower(&self, context: &LowerContext) -> ElementId {
        self.modifier.body(self.content.clone()).lower(context)
    }
}

/// Applying a modifier of the app's own.
pub trait ViewModifierExt: IntoView + Sized {
    /// Applies `modifier` to this view.
    fn modifier(self, modifier: impl ViewModifier) -> View {
        View::new(Modified {
            content: self.into_view(),
            modifier: Rc::new(modifier),
        })
    }
}

impl<V: IntoView> ViewModifierExt for V {}
