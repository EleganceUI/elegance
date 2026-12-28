//! The modifiers of views, in families, and what gives a view the ones it has.
//!
//! A family ([`LayoutExt`], [`StyleExt`], ...) is a trait whose modifiers are all made of one method, which takes a
//! [`ModifierFn`]. The views of the framework have every family, and each of their modifiers gives a [`View`]. A
//! component has the families that it derives, and is still of its own type after a modifier, [`Modified`], so that
//! it does not get those of a `View` on the way. What a view says to the one it is in is [`Placement`], which every
//! view has.

pub(crate) mod accessibility;
pub(crate) mod animation;
pub(crate) mod environment;
pub(crate) mod event;
pub(crate) mod layout;
pub(crate) mod lifecycle;
pub(crate) mod modifier;
pub(crate) mod overlay;
pub(crate) mod placement;
pub(crate) mod style;
pub(crate) mod text;

use crate::view::{Component, IntoView, View};
use std::marker::PhantomData;
use std::rc::Rc;

pub use accessibility::AccessibilityExt;
pub use animation::AnimationExt;
pub use environment::EnvironmentExt;
pub use event::EventExt;
pub use layout::LayoutExt;
pub use lifecycle::LifecycleExt;
pub use modifier::ModifierExt;
pub use overlay::OverlayExt;
pub use placement::Placement;
pub use style::StyleExt;
pub use text::TextExt;

/// What the signatures of the modifiers name, by one path from any crate: see [`__elg_only`](crate::__elg_only).
#[doc(hidden)]
pub mod types {
    pub use crate::*;
    pub use elg_animation::{Animation, KeyframeTimeline};
    pub use elg_geometry::{
        Alignment, BorderWidth, CornerRadii, EdgeInsets, Edges, PixelSize, Point, Rect, Size,
        StrokeStyle, Transform2D,
    };
    pub use elg_paint::{BlendMode, Color, Shadow, ShapeStyle, TextShadow};
    pub use elg_platform::Key;
    pub use elg_reactive::Binding;
    pub use std::borrow::Cow;
}

/// Writes the modifier `$name` as a method of a component that keeps its modifiers in the field `$slot`: what
/// `#[ext(only(padding))]` is made of. Each family has a table of its own, made by `modifier_family`, which hands what
/// it does not have to the next.
#[doc(hidden)]
#[macro_export]
macro_rules! __elg_only {
    ($slot:ident $name:ident) => {
        $crate::__elg_only_layout! {
            $slot $name [
                __elg_only_style __elg_only_text __elg_only_event __elg_only_overlay
                __elg_only_animation __elg_only_environment __elg_only_lifecycle
                __elg_only_accessibility __elg_only_modifier
            ]
        }
    };
}

/// Every family of modifiers.
///
/// `#[derive(ViewExt)]` gives a component all of them, or those that `#[ext(..)]` chooses. As a bound, `V: ViewExt` is a
/// view that can be given any modifier. How they go together with what a view says to the one it is in is said at
/// [`Placement`].
pub trait ViewExt<Out = Self>:
    LayoutExt<Out>
    + StyleExt<Out>
    + TextExt<Out>
    + EventExt<Out>
    + OverlayExt<Out>
    + AnimationExt<Out>
    + EnvironmentExt<Out>
    + LifecycleExt<Out>
    + AccessibilityExt<Out>
    + ModifierExt<Out>
{
}

impl<V, Out> ViewExt<Out> for V where
    V: LayoutExt<Out>
        + StyleExt<Out>
        + TextExt<Out>
        + EventExt<Out>
        + OverlayExt<Out>
        + AnimationExt<Out>
        + EnvironmentExt<Out>
        + LifecycleExt<Out>
        + AccessibilityExt<Out>
        + ModifierExt<Out>
{
}

/// What a modifier does: a function from a view to the view with the modifier.
///
/// A closure is one, if what it captures can be cloned: a component that is mounted twice has its modifiers put on
/// both.
pub trait ModifierFn: FnOnce(View) -> View + Clone + 'static {}

impl<F: FnOnce(View) -> View + Clone + 'static> ModifierFn for F {}

/// A view that has every modifier, each of which gives a [`View`]: the views of the framework.
///
/// A type of an app that is a view without being a [`Component`] can say that it is one too. A component derives the
/// families it has.
pub trait BasicView: IntoView {}

/// Modifiers as a value, in the order they were given.
///
/// It has every family of modifiers itself, so a look that several views share is one value:
///
/// ```ignore
/// let card = ViewModifiers::new().padding(16).background(.surface);
///
/// elg! { Text("Members").modifiers(card) }
/// ```
#[derive(Clone, Default)]
pub struct ViewModifiers {
    given: Vec<Rc<dyn Fn(View) -> View>>,
}

impl ViewModifiers {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.given.is_empty()
    }

    /// Adds a modifier, around those already given.
    pub fn push(&mut self, modifier: impl ModifierFn) {
        self.given.push(Rc::new(move |view| modifier.clone()(view)));
    }

    /// `view` with the modifiers around it.
    pub(crate) fn around(&self, view: impl IntoView) -> View {
        self.given
            .iter()
            .fold(view.into_view(), |view, modifier| modifier(view))
    }
}

/// Equal where they make the same of a view, so that a component whose modifiers did not change is kept.
impl PartialEq for ViewModifiers {
    fn eq(&self, other: &Self) -> bool {
        if self.given.len() != other.given.len() {
            return false;
        }

        self.given.is_empty()
            || self
                .around(View::empty())
                .same_as(&other.around(View::empty()))
    }
}

/// A component `C` with modifiers around it. It has the families of modifiers that `C` has, and no others.
pub struct Modified<C> {
    view: View,
    of: PhantomData<fn() -> C>,
}

impl<C: IntoView> Modified<C> {
    pub fn new(component: C, modifier: impl ModifierFn) -> Self {
        Self::of(modifier(component.into_view()))
    }
}

impl<C> Modified<C> {
    fn of(view: View) -> Self {
        Self {
            view,
            of: PhantomData,
        }
    }

    fn with(self, modifier: impl ModifierFn) -> Self {
        Self::of(modifier(self.view))
    }
}

impl<C> Clone for Modified<C> {
    fn clone(&self) -> Self {
        Self::of(self.view.clone())
    }
}

impl<C> IntoView for Modified<C> {
    fn into_view(self) -> View {
        self.view
    }
}

/// A component `C` with what it says to the view it is in, which stays around the modifiers that come after.
#[derive(Clone)]
pub struct Placed<C> {
    content: C,
    placement: ViewModifiers,
}

impl<C> Placed<C> {
    fn new(content: C, modifier: impl ModifierFn) -> Self {
        let mut placement = ViewModifiers::new();

        placement.push(modifier);

        Self { content, placement }
    }

    fn map<Out>(self, modify: impl FnOnce(C) -> Out) -> Placed<Out> {
        Placed {
            content: modify(self.content),
            placement: self.placement,
        }
    }
}

impl<C: IntoView> IntoView for Placed<C> {
    fn into_view(self) -> View {
        self.placement.around(self.content)
    }
}

/// Who has [`Placement`], in a trait of its own as each family has one (see `modifier_family`): what is missing is said
/// in the same way.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot say where it is placed",
    label = "not a method of `{Self}`",
    note = "every component and every view of the framework can: a function whose callers place what it returns, returns `View`, not `impl IntoView`"
)]
pub trait HasPlacement<Out>: Sized {
    fn give(self, modifier: impl ModifierFn) -> Out;
}

impl<V: HasPlacement<Out>, Out> Placement<Out> for V {
    fn place(self, modifier: impl ModifierFn) -> Out {
        self.give(modifier)
    }
}

impl<V: BasicView> HasPlacement<View> for V {
    fn give(self, modifier: impl ModifierFn) -> View {
        modifier(self.into_view())
    }
}

impl<C: Component> HasPlacement<Placed<C>> for C {
    fn give(self, modifier: impl ModifierFn) -> Placed<C> {
        Placed::new(self, modifier)
    }
}

impl<C> HasPlacement<Placed<Modified<C>>> for Modified<C> {
    fn give(self, modifier: impl ModifierFn) -> Placed<Modified<C>> {
        Placed::new(self, modifier)
    }
}

impl<C> HasPlacement<Self> for Placed<C> {
    fn give(mut self, modifier: impl ModifierFn) -> Self {
        self.placement.push(modifier);

        self
    }
}
