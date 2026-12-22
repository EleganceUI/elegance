//! The protocols of modifiers that an app implements as types: one made of other modifiers, one that
//! adds a second view to its content, one that changes how its content is drawn and hit, and one that
//! handles events for it. The ones that change the environment and take part in layout are with the
//! environment and the layout.

use crate::events::EventHandler;
use crate::events::event_element::{handled, handler_ref};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::{Effects, effected};
use crate::tree::ElementId;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::Alignment;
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

// TODO(update): update in place (`ViewNode::update`): a view modifier's body is a component's: run it again with its
// states (as `Deferred` does) and update the elements it made. Until then it is made again where its view changes.
impl ViewNode for Modified {
    fn lower(&self, context: &LowerContext) -> ElementId {
        self.modifier.body(self.content.clone()).lower(context)
    }
}

/// Applying a modifier of the app's own.
#[crate::dot_helpers]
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

/// Where the view of a [`DecorationModifier`] goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecorationPlacement {
    /// Behind the content: hits go to the content first.
    Behind,
    /// In front of the content: hits go to the decoration first.
    InFront,
    /// Not drawn: its alpha limits the content to where it is.
    Mask,
}

/// A modifier of an app's own that adds a second view, sized to the content: it is offered exactly
/// the size of the content, and does not affect layout.
pub trait DecorationModifier: 'static {
    /// The second view. Made each time the modified view is mounted.
    fn decoration(&self) -> View;

    fn placement(&self) -> DecorationPlacement;

    /// Where the second view sits when its size differs from the content's.
    fn alignment(&self) -> Alignment {
        Alignment::CENTER
    }
}

/// A modifier of an app's own that changes how its content is drawn and hit tested, and not its
/// layout.
pub trait EffectModifier: 'static {
    /// Sets the effects it applies, in `effects`, which has none. Called each time the modified view
    /// is mounted; each effect modifier has its own, so chained ones apply one after the other.
    fn apply(&self, effects: &mut Effects);
}

/// The handler that an [`EventModifier`] makes for one mounted view.
pub struct Handler(crate::events::target::HandlerRef);

impl Handler {
    pub fn new(handler: impl EventHandler + 'static) -> Self {
        Self(handler_ref(handler))
    }
}

/// A modifier of an app's own that handles the events of its content.
pub trait EventModifier: 'static {
    /// A new handler for the view that is mounted, so that it can keep what it needs of a press or a
    /// gesture. Called each time the modified view is mounted.
    fn make_handler(&self) -> Handler;
}

struct Decorated<M> {
    content: View,
    modifier: Rc<M>,
}

impl<M: DecorationModifier> ViewNode for Decorated<M> {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let view = self.modifier.decoration();
        let alignment = self.modifier.alignment();
        let decorated = match self.modifier.placement() {
            DecorationPlacement::Behind => self.content.clone().background_aligned(view, alignment),
            DecorationPlacement::InFront => self.content.clone().overlay_aligned(view, alignment),
            DecorationPlacement::Mask => self.content.clone().mask_aligned(view, alignment),
        };

        decorated.lower(context)
    }
}

struct EffectModified<M> {
    content: View,
    modifier: Rc<M>,
}

impl<M: EffectModifier> ViewNode for EffectModified<M> {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let mut effects = Effects::default();

        self.modifier.apply(&mut effects);

        effected(self.content.clone(), effects).lower(context)
    }
}

/// Applying the modifiers of an app's own that are not made of others.
#[crate::dot_helpers]
pub trait ModifierProtocolsExt: IntoView + Sized {
    /// Applies a modifier that adds a second view.
    fn decoration_modifier(self, modifier: impl DecorationModifier) -> View {
        View::new(Decorated {
            content: self.into_view(),
            modifier: Rc::new(modifier),
        })
    }

    /// Applies a modifier that changes how the view is drawn and hit.
    fn effect_modifier(self, modifier: impl EffectModifier) -> View {
        View::new(EffectModified {
            content: self.into_view(),
            modifier: Rc::new(modifier),
        })
    }

    /// Applies a modifier that handles the events of the view.
    fn event_modifier(self, modifier: impl EventModifier) -> View {
        handled(self, move |_| modifier.make_handler().0)
    }
}

impl<V: IntoView> ModifierProtocolsExt for V {}
