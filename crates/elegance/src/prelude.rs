//! What an app imports: `use elegance::prelude::*;`.

pub use crate::app::{App, AppHandle, WindowDesc, WindowHandle};
pub use crate::{DotValues, IntoProp, IntoView, Prop, View, component, elg, elg_builder, preview};
pub use elg_app::ViewContent;
pub use elg_reactive::{Binding, Computed, State, effect};
pub use elg_ui::{
    Button, ForEach, HStack, If, Rectangle, ScrollView, Spacer, Text, VStack, ZStack,
};

/// The extension traits whose methods are the modifiers of views.
pub use crate::__private::traits::*;
