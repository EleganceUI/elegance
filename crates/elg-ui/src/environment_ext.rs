//! Setting a value of the environment for a view and what is inside it.

use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::prop::{IntoProp, Prop};
use crate::tree::ElementId;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use std::rc::Rc;

struct EnvironmentSet {
    content: View,
    set: Rc<dyn Fn(&mut EnvironmentValues)>,
}

impl ViewNode for EnvironmentSet {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let mut environment = context.environment().clone();

        (self.set)(&mut environment);

        self.content.lower(&context.with_environment(environment))
    }
}

pub trait EnvironmentExt: IntoView + Sized {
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
    fn color_scheme(self, scheme: impl IntoProp<crate::theme::ColorScheme>) -> View {
        self.environment::<crate::theme::ColorSchemeKey>(scheme)
    }
}

impl<V: IntoView> EnvironmentExt for V {}
