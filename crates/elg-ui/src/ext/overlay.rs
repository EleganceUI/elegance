//! The modifiers that show something over a view.

use crate::ext::ModifierFn;
use crate::floating::alert::{AlertAction, AlertOptions, alert_over};
use crate::floating::floating_layer::ContainerLayer;
use crate::floating::floating_view::{FloatingKind, floating};
use crate::floating::popover::{PopoverOptions, popover_near};
use crate::floating::sheet::{SheetOptions, sheet_over};
use crate::floating::tooltip::{TooltipNode, TooltipOptions};
use crate::menus::menu::{ContextMenuNode, ContextMenuOptions, MenuOptions, menu_near};
use crate::{FloatingOptions, IntoBinding, IntoProp, IntoView, Prop, Text, View};
use std::rc::Rc;

/// Popovers, sheets, alerts, tooltips, context menus, and floating content of any kind.
#[crate::modifier_family(add_overlay)]
pub trait OverlayExt<Out = Self>: Sized {
    /// Takes one modifier: the only method that an implementation by hand has. The others are made of it.
    fn add_overlay(self, modifier: impl ModifierFn) -> Out;

    /// Shows what `content` makes in a panel near this view while `is_presented` is true. A press
    /// outside it, or Escape, sets `is_presented` to false.
    fn popover<V: IntoView>(
        self,
        is_presented: impl IntoBinding<bool>,
        content: impl Fn() -> V + 'static,
    ) -> Out {
        self.popover_with(is_presented, content, |options| options)
    }

    /// The same, with the options that `options` sets on the defaults: `.popover(shown, content,
    /// edge: .trailing)` in `elg!`, or `at: word` for a place in the view.
    fn popover_with<V: IntoView>(
        self,
        is_presented: impl IntoBinding<bool>,
        content: impl Fn() -> V + 'static,
        options: impl FnOnce(PopoverOptions) -> PopoverOptions,
    ) -> Out {
        let is_presented = is_presented.into_binding();
        let content = Rc::new(move || content().into_view());
        let options = options(PopoverOptions::default());

        self.add_overlay(move |anchor| popover_near(anchor, is_presented, content, options, None))
    }

    /// Shows `menu` near this view while `is_presented` is true, below it or above it where there is no room:
    /// `Button("File", move || open.toggle()).menu(open, || elg! { Menu { .. } })`. A press outside it, Escape, or
    /// choosing an item sets `is_presented` to false. The menu is made each time it opens. To screen readers a button
    /// is one that opens a menu.
    fn menu<V: IntoView>(
        self,
        is_presented: impl IntoBinding<bool>,
        menu: impl Fn() -> V + 'static,
    ) -> Out {
        self.menu_with(is_presented, menu, |options| options)
    }

    /// The same, with the options that `options` sets on the defaults: `.menu(open, menu, alignment: .end)` in `elg!`.
    fn menu_with<V: IntoView>(
        self,
        is_presented: impl IntoBinding<bool>,
        menu: impl Fn() -> V + 'static,
        options: impl FnOnce(MenuOptions) -> MenuOptions,
    ) -> Out {
        let is_presented = is_presented.into_binding();
        let menu = Rc::new(move || menu().into_view());
        let options = options(MenuOptions::default());

        self.add_overlay(move |anchor| menu_near(anchor, is_presented, menu, options))
    }

    /// Presents `content` as a window-modal sheet while `is_presented` is true.
    fn sheet<V: IntoView>(
        self,
        is_presented: impl IntoBinding<bool>,
        content: impl Fn() -> V + 'static,
    ) -> Out {
        self.sheet_with(is_presented, content, |options| options)
    }

    /// Presents `content` as a window-modal sheet with customized [`SheetOptions`].
    fn sheet_with<V: IntoView>(
        self,
        is_presented: impl IntoBinding<bool>,
        content: impl Fn() -> V + 'static,
        options: impl FnOnce(SheetOptions) -> SheetOptions,
    ) -> Out {
        let is_presented = is_presented.into_binding();
        let content = Rc::new(move || content().into_view());
        let options = options(SheetOptions::default());

        self.add_overlay(sheet_over(is_presented, content, options))
    }

    /// Presents a modal alert with `title`, `message`, and `actions` while `is_presented` is true.
    fn alert(
        self,
        is_presented: impl IntoBinding<bool>,
        title: impl IntoProp<String>,
        message: impl IntoProp<String>,
        actions: impl IntoIterator<Item = AlertAction>,
    ) -> Out {
        let actions: Vec<AlertAction> = actions.into_iter().collect();
        self.alert_with(is_presented, title, |options| {
            options.message(message).actions(actions)
        })
    }

    /// Presents a modal alert with customized [`AlertOptions`].
    fn alert_with(
        self,
        is_presented: impl IntoBinding<bool>,
        title: impl IntoProp<String>,
        options: impl FnOnce(AlertOptions) -> AlertOptions,
    ) -> Out {
        let is_presented = is_presented.into_binding();
        let options = options(AlertOptions::default());

        self.add_overlay(alert_over(is_presented, title.into_prop(), options))
    }

    /// Shows a text near this view while the pointer rests on it, static or reactive:
    /// `.tooltip("Settings")`. An empty text shows nothing.
    fn tooltip(self, text: impl IntoProp<String>) -> Out {
        self.tooltip_with(text, |options| options)
    }

    /// The same, with the options that `options` sets on the defaults: `.tooltip("Settings",
    /// delay: 0.3)` in `elg!`.
    fn tooltip_with(
        self,
        text: impl IntoProp<String>,
        options: impl FnOnce(TooltipOptions) -> TooltipOptions,
    ) -> Out {
        let text: Prop<String> = text.into_prop();
        let says = text.clone();
        let options = move |defaults| {
            let options: TooltipOptions = options(defaults);
            let enabled = options.enabled.clone();

            options.enabled(Prop::from_environment(move |environment| {
                enabled.get(environment) && !says.get(environment).is_empty()
            }))
        };

        self.tooltip_view(move || Text::new(text.clone()), options)
    }

    /// Shows what `content` makes near this view while the pointer rests on it, with the options
    /// that `options` sets on the defaults. Screen readers do not see it.
    fn tooltip_view<V: IntoView>(
        self,
        content: impl Fn() -> V + 'static,
        options: impl FnOnce(TooltipOptions) -> TooltipOptions,
    ) -> Out {
        let content = Rc::new(move || content().into_view());
        let options = options(TooltipOptions::default());

        self.add_overlay(move |anchor| {
            View::new(TooltipNode {
                anchor,
                content,
                options,
            })
        })
    }

    /// Shows `menu` at the pointer when the right button is released over this view, or below it
    /// when the Menu key or Shift+F10 is pressed while it has focus. It moves with what it was opened on, and closes
    /// when that is scrolled out of sight.
    fn context_menu(self, menu: impl Fn() -> View + 'static) -> Out {
        self.context_menu_with(menu, |options| options)
    }

    /// The same, with the options that `options` sets on the defaults.
    fn context_menu_with(
        self,
        menu: impl Fn() -> View + 'static,
        options: impl FnOnce(ContextMenuOptions) -> ContextMenuOptions,
    ) -> Out {
        let menu = Rc::new(menu);
        let options = options(ContextMenuOptions::default());

        self.add_overlay(move |content| {
            View::new(ContextMenuNode {
                content,
                menu,
                options,
            })
        })
    }

    /// Shows what `content` makes near this view, above the views of the window, while
    /// `is_presented` is true. A press outside it, or Escape, sets `is_presented` to false. The
    /// content is made each time it opens, where this view is.
    fn floating(
        self,
        is_presented: impl IntoBinding<bool>,
        content: impl Fn() -> View + 'static,
        options: FloatingOptions,
    ) -> Out {
        self.add_overlay(floating(
            is_presented.into_binding(),
            Rc::new(move |_| content()),
            options,
            FloatingKind::default(),
        ))
    }

    /// The same, with the options that `options` sets on the defaults.
    fn floating_with(
        self,
        is_presented: impl IntoBinding<bool>,
        content: impl Fn() -> View + 'static,
        options: impl FnOnce(FloatingOptions) -> FloatingOptions,
    ) -> Out {
        self.floating(is_presented, content, options(FloatingOptions::default()))
    }

    /// What floats inside this view with the boundary `Container` is above what this view holds and
    /// under the views outside it, kept within it and cut to it, and moves with it when it scrolls
    /// or moves. Escape and a press outside still close it, as in the window.
    fn floating_container(self) -> Out {
        self.add_overlay(|content| View::new(ContainerLayer { content }))
    }
}
