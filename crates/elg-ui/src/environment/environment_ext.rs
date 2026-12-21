//! Setting a value of the environment for a view and what is inside it.

use crate::environment::prop::{IntoProp, Prop};
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::tree::ElementId;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use std::rc::Rc;

struct EnvironmentSet {
    content: View,
    set: Rc<dyn Fn(&mut EnvironmentValues)>,
}

// TODO(update): update in place (`ViewNode::update`): the content was lowered with the environment of the old value:
// rebind the value where the content reads it, or update the content with the new environment. Until then it is made
// again where its view changes.
impl ViewNode for EnvironmentSet {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let mut environment = context.environment().clone();

        (self.set)(&mut environment);

        self.content.lower(&context.with_environment(environment))
    }
}

/// A modifier of an app's own that changes what the view and everything inside it inherit: the font,
/// the foreground and the like.
pub trait EnvironmentModifier: 'static {
    /// Sets values for everything inside, in `values`, a copy of the environment from outside the
    /// view. Called when the view is mounted.
    fn apply(&self, values: &mut EnvironmentValues);
}

#[crate::dot_helpers]

pub trait EnvironmentExt: IntoView + Sized {
    /// Applies a modifier of the app's own that changes the environment of this view.
    fn environment_modifier(self, modifier: impl EnvironmentModifier) -> View {
        View::new(EnvironmentSet {
            content: self.into_view(),
            set: Rc::new(move |environment| modifier.apply(environment)),
        })
    }

    /// Sets `K` for this view and everything inside it.
    fn environment<K: EnvironmentKey>(self, value: impl IntoProp<K::Value>) -> View {
        let value: Prop<K::Value> = value.into_prop();

        View::new(EnvironmentSet {
            content: self.into_view(),
            set: Rc::new(move |environment| environment.set::<K>(value.clone())),
        })
    }

    /// Draws this view and everything inside it in `scheme`, light or dark, whatever the views
    /// around it are in.
    fn color_scheme(self, scheme: impl IntoProp<crate::styles::theme::ColorScheme>) -> View {
        self.environment::<crate::styles::theme::ColorSchemeKey>(scheme)
    }
}

impl<V: IntoView> EnvironmentExt for V {}
