//! Floating content in windows of its own: what a view asks of the app that hosts it, and the
//! environment that such content is made in.

use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::floating::{FloatingDismiss, FloatingPlacement, PopupMotion};
use crate::view::View;
use elg_geometry::Rect;
use std::rc::Rc;

/// Content that is to float in a window of its own.
pub struct PopupRequest {
    /// A tooltip, which only shows something: the window system may treat it differently.
    pub tooltip: bool,
    pub placement: FloatingPlacement,
    /// What it is near, in the logical points of the window that asks, as it is drawn.
    pub anchor: Rect,
    /// Makes the content, where the environment is the one it is made in.
    pub content: Rc<dyn Fn(&EnvironmentValues) -> View>,
    /// The environment of the view that asks, which the content is made in.
    pub environment: EnvironmentValues,
    pub dismiss: FloatingDismiss,
    pub motion: Option<PopupMotion>,
    /// Called when the user closes it, by a press outside it or by Escape. It is not called when
    /// the view closes it with [`PopupHost::close`].
    pub on_close: Rc<dyn Fn()>,
}

/// What hosts floating content in windows of its own: the app.
pub trait PopupHost {
    /// Shows `request` in a window, when the app next turns, and names it.
    fn open(&self, request: PopupRequest) -> u64;

    /// Takes the popup away, with its motion if it has one.
    fn close(&self, popup: u64);

    /// Where what the popup is near is now, as it is drawn.
    fn move_to(&self, popup: u64, anchor: Rect);
}

/// The host of the windows below, if there is one: windows that are not on a window system that
/// has popups, and trees with no app, have none, and then floating content is drawn in the window.
pub struct PopupHostKey;

impl EnvironmentKey for PopupHostKey {
    type Value = Option<Rc<dyn PopupHost>>;

    const NAME: &'static str = "elg.popup_host";

    fn default_value(_: &EnvironmentValues) -> Option<Rc<dyn PopupHost>> {
        None
    }
}

impl EnvironmentValues {
    /// This environment as the content of a popup is made in: what belongs to the window of the
    /// view that opens it, its tree, its focus and where it is in a scroll view or a menu, is
    /// left behind, and the rest, the look, is kept.
    pub fn for_popup(&self) -> EnvironmentValues {
        let mut environment = self.clone();

        environment.set::<crate::focus::FocusKey>(None);
        environment.set::<crate::floating_layer::FloatingLayerKey>(None);
        environment.set::<crate::floating_layer::ContainerLayerKey>(None);
        environment.set::<crate::floating_layer::MenuLevelKey>(-1);
        environment.set::<crate::scroll::ScrollInfoKey>(None);
        environment.set::<crate::event_element::InControlKey>(false);
        environment.set::<crate::event_element::PointerStyleGivenKey>(false);
        environment.set::<crate::popup_host::PopupHostKey>(None);

        environment
    }
}
