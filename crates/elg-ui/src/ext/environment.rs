//! The modifiers of what the views inside a view read.

use crate::controls::link::{OpenUrlHandler, OpenUrlKey};
use crate::environment::environment_ext::{EnvironmentModifier, EnvironmentSet, environment_value};
use crate::environment::system::{LayoutDirectionKey, ReducedMotionKey, SafeAreaInsetsKey};
use crate::ext::ModifierFn;
use crate::styles::control_style::ControlStyle;
use crate::styles::tokens::{Replaced, TokenSet};
use crate::{
    EnvironmentKey, EnvironmentValues, IntoProp, LayoutDirection, OpenInNewWindowHandler,
    OpenInNewWindowKey, SafeAreaInsets, View,
};
use std::rc::Rc;

/// Values of the environment, the theme, its tokens, the styles of controls, and what opens links.
#[crate::modifier_family(add_environment)]
pub trait EnvironmentExt<Out = Self>: Sized {
    /// Takes one modifier: the only method that an implementation by hand has. The others are made of it.
    fn add_environment(self, modifier: impl ModifierFn) -> Out;

    // Values that the views inside read.

    /// Applies a modifier of the app's own that changes the environment of this view.
    fn environment_modifier(self, modifier: impl EnvironmentModifier) -> Out {
        let set = Rc::new(move |environment: &mut EnvironmentValues| modifier.apply(environment));

        self.add_environment(move |content| View::new(EnvironmentSet { content, set }))
    }

    /// Sets `K` for this view and everything inside it.
    fn environment<K: EnvironmentKey>(self, value: impl IntoProp<K::Value>) -> Out {
        self.add_environment(environment_value::<K>(value))
    }

    /// Draws this view and everything inside it in `scheme`, light or dark, whatever the views
    /// around it are in.
    fn color_scheme(self, scheme: impl IntoProp<crate::styles::theme::ColorScheme>) -> Out {
        self.environment::<crate::styles::theme::ColorSchemeKey>(scheme)
    }

    /// Sets whether reduced motion is active for this view and everything inside it.
    fn reduced_motion(self, reduced: impl IntoProp<bool>) -> Out {
        self.environment::<ReducedMotionKey>(reduced)
    }

    /// Sets the horizontal layout and reading direction for this view and everything inside it.
    fn layout_direction(self, direction: impl IntoProp<LayoutDirection>) -> Out {
        self.environment::<LayoutDirectionKey>(direction)
    }

    /// Overrides the safe-area insets reported to this view and everything inside it.
    fn safe_area_insets(self, insets: impl IntoProp<SafeAreaInsets>) -> Out {
        self.environment::<SafeAreaInsetsKey>(insets)
    }

    /// Sets the [`Theme`](crate::Theme) for this view and everything inside it.
    fn theme(self, theme: impl IntoProp<crate::styles::theme::Theme>) -> Out {
        self.environment::<crate::styles::theme::ThemeKey>(theme)
    }

    // Styles, tokens and links.

    /// Sets a control or surface style for matching views inside this subtree.
    ///
    /// Pass any built-in style struct directly (for example `.control_style(BorderedButtonStyle)`),
    /// or wrap a custom style in its `Any*Style` wrapper (for example
    /// `.control_style(AnyButtonStyle::new(MyButtonStyle))`).
    fn control_style(self, style: impl ControlStyle + Clone) -> Out {
        self.add_environment(move |content| style.apply(content))
    }

    /// Replaces tokens for this view and what is inside it: each token of `set` has the value it
    /// gives, the others keep theirs, and the nearest replacement applies. A token of your own has
    /// a name that starts with `app.`.
    fn tokens(self, set: impl IntoProp<TokenSet>) -> Out {
        let set = set.into_prop();

        self.add_environment(move |content| View::new(Replaced { content, set }))
    }

    /// Overrides how [`Link::url`](crate::Link::url) opens URLs inside this view subtree.
    fn open_url_handler(self, handler: impl Fn(&str) + 'static) -> Out {
        let handler: OpenUrlHandler = Rc::new(handler);

        self.environment::<OpenUrlKey>(Some(handler))
    }

    /// Overrides how modifier-clicked router links (`Cmd+Click`, `Ctrl+Click`, middle-click on
    /// [`Link::to`](crate::Link::to)) open a destination URL in a new window on Desktop.
    fn open_in_new_window_handler(self, handler: impl Fn(&str) + 'static) -> Out {
        let handler: OpenInNewWindowHandler = Rc::new(handler);

        self.environment::<OpenInNewWindowKey>(Some(handler))
    }
}
