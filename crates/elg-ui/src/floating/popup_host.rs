//! Floating content in windows of its own: what a view asks of the app that hosts it, and the
//! environment that such content is made in.

use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::floating::{FloatingDismiss, FloatingPlacement, PopupMotion};
use crate::tree::{ElementId, WeakTreeRef};
use crate::view::{LowerContext, View, ViewNode};
use elg_geometry::Rect;
use elg_reactive::untrack;
use std::cell::RefCell;
use std::rc::Rc;

/// Content that is to float in a window of its own.
pub struct PopupRequest {
    /// A tooltip, which only shows something: the window system may treat it differently.
    pub tooltip: bool,
    /// A menu: it is modal, which closes the menus beside and below it as it opens and, with the
    /// others, when a press lands elsewhere, and it is given the keys.
    pub menu: bool,
    /// How deep it is among menus: 0 for one opened from a button, 1 for its submenu.
    pub level: i32,
    pub placement: FloatingPlacement,
    /// What it is near, in the logical points of the window that asks, as it is drawn.
    pub anchor: Rect,
    /// Makes the content, where the environment is the one it is made in.
    pub content: Rc<dyn Fn(&EnvironmentValues) -> View>,
    /// The environment of the view that asks, which the content is made in.
    pub environment: EnvironmentValues,
    pub dismiss: FloatingDismiss,
    /// It belongs to a text that goes on being written: keys and text are for the window near it, also when a press
    /// outside closes it.
    pub leaves_keys: bool,
    /// A menu that was opened with the keys: the first item that can be chosen has focus from the start.
    pub starts_at_first: bool,
    /// How the content goes as the host takes the popup away. It comes in with its motion by itself.
    pub exit: PopupExit,
    /// What [`FloatingLayer::next`](crate::FloatingLayer::next) said in the window as it was asked for: a sheet that
    /// opens there later is in front of it.
    pub since: u64,
    /// Called when the user closes it, by a press outside it or by Escape. It is not called when
    /// the view closes it with [`PopupHost::close`].
    pub on_close: Rc<dyn Fn()>,
}

/// How the content of a popup goes, which the host waits for before it takes the window away.
#[derive(Clone, Default)]
pub struct PopupExit(Rc<RefCell<Option<Moving>>>);

/// The element that brings the content in and out.
struct Moving {
    tree: WeakTreeRef,
    element: ElementId,
    motion: PopupMotion,
}

impl PopupExit {
    /// The content starts to go. False where it has no motion, and the window is to go at once.
    pub fn start(&self) -> bool {
        self.0.borrow().as_ref().is_some_and(|moving| {
            moving.tree.upgrade().is_some_and(|tree| {
                tree.transition_out(moving.element, Some(&moving.motion.animation))
            })
        })
    }

    /// Whether the content, which [started](Self::start) to go, has gone.
    pub fn is_over(&self) -> bool {
        self.0.borrow().as_ref().is_none_or(|moving| {
            moving
                .tree
                .upgrade()
                .is_none_or(|tree| tree.exit_is_over(moving.element))
        })
    }
}

/// The content of a popup that has a motion: it comes in with that as it is mounted, and goes when `exit` starts.
pub(crate) struct MovingContent {
    pub(crate) content: View,
    pub(crate) motion: PopupMotion,
    pub(crate) exit: PopupExit,
}

impl ViewNode for MovingContent {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let tree = context.tree();
        let content = self.content.lower(context);
        let element = tree.with_transition(content, self.motion.transition);

        tree.transition_in(element, Some(&self.motion.animation));
        self.exit.0.replace(Some(Moving {
            tree: tree.downgrade(),
            element,
            motion: self.motion.clone(),
        }));

        element
    }
}

/// What hosts floating content in windows of its own: the app.
pub trait PopupHost {
    /// Shows `request` in a window, when the app next turns, and names it.
    fn open(&self, request: PopupRequest) -> u64;

    /// Takes the popup away, once its content has [gone](PopupExit).
    fn close(&self, popup: u64);

    /// Where what the popup is near is now, as it is drawn.
    fn move_to(&self, popup: u64, anchor: Rect);

    /// Closes the menus at `from_level` and deeper, deepest first, as the user does: what asked
    /// for each is told.
    fn close_menus(&self, from_level: i32);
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

        environment.set::<crate::events::focus::FocusKey>(None);
        environment.set::<crate::events::focus::FocusScopeKey>(None);
        environment.set::<crate::floating::floating_layer::FloatingLayerKey>(None);
        environment.set::<crate::floating::floating_layer::ContainerLayerKey>(None);
        environment.set::<crate::floating::floating_layer::MenuLevelKey>(-1);
        environment.set::<crate::scroll::ScrollInfoKey>(None);
        environment.set::<crate::events::event_element::InControlKey>(false);
        environment.set::<crate::events::event_element::PointerStyleGivenKey>(false);
        environment.set::<crate::floating::popup_host::PopupHostKey>(None);
        #[cfg(feature = "webview")]
        environment.set::<crate::webview::WebViewHostKey>(None);
        environment.set::<crate::window::window_host::WindowKey>(
            crate::window::window_host::WindowRef::none(),
        );
        environment.set::<crate::environment::system::SafeAreaInsetsKey>(
            elg_geometry::SafeAreaInsets::ZERO,
        );

        environment
    }
}

/// Closes the menus at `from_level` and deeper: through the host of popups where menus are windows
/// of their own, and else in the layer of the window.
pub(crate) fn close_menus_from(environment: &EnvironmentValues, from_level: i32) {
    if let Some(host) = untrack(|| environment.get::<PopupHostKey>()) {
        host.close_menus(from_level);
    } else if let Some(layer) =
        untrack(|| environment.get::<crate::floating::floating_layer::FloatingLayerKey>())
    {
        layer.close_menus_from(from_level);
    }
}
