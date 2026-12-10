//! What an app imports: `use elegance::prelude::*;`.

pub use crate::app::{App, AppHandle, WindowDesc, WindowHandle};
pub use crate::controls::{Canvas, EmptyView, RoundedRectangle};
// `NavigationSplitView { .. }` of the DSL is made by the facade's builder; the view's own type is not named.
pub use crate::{DotValues, IntoProp, IntoView, Prop, View, component, elg, elg_builder};
pub use elg_app::ViewContent;
pub use elg_reactive::{Binding, Computed, State, effect};
pub use elg_ui::{
    Button, Capsule, Checkbox, Circle, ForEach, HSplitView, HStack, If, Image, Label, LazyHStack,
    LazyVStack, Menu, MenuButton, MenuItem, NavigationSplitView, NavigationStack, NumberInput,
    Picker, Progress, Rectangle, ScrollView, Separator, Slider, Spacer, StackSeparators, Submenu,
    Text, TextArea, TextField, Toggle, VSplitView, VStack, ZStack,
};

/// The extension traits whose methods are the modifiers of views.
pub use crate::__private::traits::*;
