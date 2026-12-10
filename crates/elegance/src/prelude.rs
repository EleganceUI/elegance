//! What an app imports: `use elegance::prelude::*;`.

pub use crate::app::{App, AppHandle, WindowDesc, WindowHandle};
pub use crate::controls::{Canvas, RoundedRectangle};
pub use crate::{DotValues, IntoProp, IntoView, Prop, View, component, elg, elg_builder};
pub use elg_app::ViewContent;
pub use elg_reactive::{Binding, Computed, State, effect};
pub use elg_ui::{
    Button, Capsule, Checkbox, Circle, ForEach, HStack, If, Image, Label, Menu, MenuButton,
    MenuItem, Picker, Progress, Rectangle, ScrollView, Separator, Slider, Spacer, Submenu, Text,
    TextArea, TextField, Toggle, VStack, ZStack,
};

/// The extension traits whose methods are the modifiers of views.
pub use crate::__private::traits::*;
