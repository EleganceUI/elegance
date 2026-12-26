//! The protocols of modifiers that an app implements as types: one made of other modifiers, one that
//! adds a second view to its content, one that changes how its content is drawn and hit, and one that
//! handles events for it. The ones that change the environment and take part in layout are with the
//! environment and the layout.

use crate::events::EventHandler;
use crate::events::event_element::{handled, handler_ref};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::{Effects, effected};
use crate::tree::ElementId;
use crate::view::update::UpdateOutcome;
use crate::view::{BodyMount, IntoView, LowerContext, View, ViewNode};
use elg_geometry::Alignment;
use std::any::{Any, TypeId};
use std::cell::RefCell;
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
    modifier_type: TypeId,
}

impl ViewNode for Modified {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        BodyMount::lower_body(context, || self.modifier.body(self.content.clone()))
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> bool {
        matches!(
            self.update_outcome(old, id, depth, context),
            UpdateOutcome::Updated
        )
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> UpdateOutcome {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Modified>()) else {
            return UpdateOutcome::Failed;
        };

        if self.modifier_type != old.modifier_type {
            return UpdateOutcome::Failed;
        }

        BodyMount::update_body(id, depth, context, || {
            self.modifier.body(self.content.clone())
        })
    }
}

fn modifier_node<M: ViewModifier>(content: View, modifier: M) -> View {
    View::new(Modified {
        content,
        modifier: Rc::new(modifier),
        modifier_type: TypeId::of::<M>(),
    })
}

/// Applying a modifier of the app's own.
#[crate::dot_helpers]
pub trait ViewModifierExt: IntoView + Sized {
    /// Applies `modifier` to this view.
    fn modifier(self, modifier: impl ViewModifier) -> View {
        modifier_node(self.into_view(), modifier)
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

/// Cached built view for a modifier that delegates to a single inner view (`Decorated`, `EffectModified`).
struct BuiltView {
    view: RefCell<View>,
}

struct Decorated<M> {
    content: View,
    modifier: Rc<M>,
}

impl<M: DecorationModifier> Decorated<M> {
    fn build(&self) -> View {
        let view = self.modifier.decoration();
        let alignment = self.modifier.alignment();

        match self.modifier.placement() {
            DecorationPlacement::Behind => self.content.clone().background_aligned(view, alignment),
            DecorationPlacement::InFront => self.content.clone().overlay_aligned(view, alignment),
            DecorationPlacement::Mask => self.content.clone().mask_aligned(view, alignment),
        }
    }
}

impl<M: DecorationModifier> ViewNode for Decorated<M> {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let built = self.build();
        let id = built.lower(context);

        context.tree().add_component(
            id,
            Rc::new(BuiltView {
                view: RefCell::new(built),
            }),
        );

        id
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> UpdateOutcome {
        if old
            .as_any()
            .and_then(|old| old.downcast_ref::<Self>())
            .is_none()
        {
            return UpdateOutcome::Failed;
        }

        let Some(kept) = context
            .tree()
            .component(id, depth)
            .and_then(|entry| entry.downcast::<BuiltView>().ok())
        else {
            return UpdateOutcome::Failed;
        };

        let built = self.build();
        let shown = kept.view.borrow().clone();
        let outcome = built.update_outcome(&shown, id, depth + 1, context);

        match outcome {
            UpdateOutcome::Updated => {
                kept.view.replace(built);
                UpdateOutcome::Updated
            }
            UpdateOutcome::Replaced(made) => {
                kept.view.replace(built);
                context.tree().add_component(made, kept);
                UpdateOutcome::Replaced(made)
            }
            UpdateOutcome::Failed => UpdateOutcome::Failed,
        }
    }
}

struct EffectModified<M> {
    content: View,
    modifier: Rc<M>,
}

impl<M: EffectModifier> EffectModified<M> {
    fn build(&self) -> View {
        let mut effects = Effects::default();

        self.modifier.apply(&mut effects);

        effected(self.content.clone(), effects)
    }
}

impl<M: EffectModifier> ViewNode for EffectModified<M> {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let built = self.build();
        let id = built.lower(context);

        context.tree().add_component(
            id,
            Rc::new(BuiltView {
                view: RefCell::new(built),
            }),
        );

        id
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> UpdateOutcome {
        if old
            .as_any()
            .and_then(|old| old.downcast_ref::<Self>())
            .is_none()
        {
            return UpdateOutcome::Failed;
        }

        let Some(kept) = context
            .tree()
            .component(id, depth)
            .and_then(|entry| entry.downcast::<BuiltView>().ok())
        else {
            return UpdateOutcome::Failed;
        };

        let built = self.build();
        let shown = kept.view.borrow().clone();
        let outcome = built.update_outcome(&shown, id, depth + 1, context);

        match outcome {
            UpdateOutcome::Updated => {
                kept.view.replace(built);
                UpdateOutcome::Updated
            }
            UpdateOutcome::Replaced(made) => {
                kept.view.replace(built);
                context.tree().add_component(made, kept);
                UpdateOutcome::Replaced(made)
            }
            UpdateOutcome::Failed => UpdateOutcome::Failed,
        }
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
