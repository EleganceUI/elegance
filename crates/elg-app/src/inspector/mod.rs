//! The inspector: the developer tool that F12 opens, a window of its own that shows the tree of
//! another window.
//!
//! This module has what the run keeps of it and decides: whether it may open, which window it
//! shows, and what F12 asks. The run opens and closes the window, as it does all windows.

mod model;
mod view;

use elg_platform::{InputEvent, Key, WindowId};
use elg_ui::{InspectedTree, View};
use model::Model;
use std::rc::Rc;

/// What the run is to do about the inspector, at a place where it is safe to open and close windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Toggle {
    /// Show this window, closing the inspector of another if there is one.
    Open(WindowId),
    Close,
}

/// What the inspector window shows of the tree of a window with this title, and the state that it
/// reads, which the run keeps to bring up to date.
pub(crate) fn make(title: &str, tree: InspectedTree) -> (View, Rc<Model>) {
    let model = Model::new(title, tree);

    (view::view(&model), model)
}

/// What the run keeps of the inspector.
pub(crate) struct Host {
    /// Whether the app lets it open. F12 is the app's when it does not.
    enabled: bool,
    /// What F12 asked, until the run does it.
    pending: Option<Toggle>,
    /// The window of the inspector, and the window it shows, while it is open.
    open: Option<(WindowId, WindowId)>,
    /// What the inspector window reads.
    model: Option<Rc<Model>>,
}

impl Host {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            pending: None,
            open: None,
            model: None,
        }
    }

    /// Whether the window is the inspector.
    pub fn is_tool(&self, window: WindowId) -> bool {
        self.open.is_some_and(|(tool, _)| tool == window)
    }

    /// The window that the inspector shows.
    pub fn target(&self) -> Option<WindowId> {
        self.open.map(|(_, target)| target)
    }

    /// The inspector is open, as `tool`, showing `target`.
    pub fn opened(&mut self, tool: WindowId, target: WindowId, model: Rc<Model>) {
        self.open = Some((tool, target));
        self.model = Some(model);
    }

    pub fn closed(&mut self) {
        self.open = None;
        self.model = None;
    }

    /// The window of the inspector, while it is open.
    pub fn tool(&self) -> Option<WindowId> {
        self.open.map(|(tool, _)| tool)
    }

    pub fn take_pending(&mut self) -> Option<Toggle> {
        self.pending.take()
    }

    /// Looks at a key that came to `window`, before the window does. True when it is the inspector's
    /// and so not for the app: F12 when the key goes down, repeats included, with no Control, Alt or
    /// Super. The key coming up is the app's.
    ///
    /// `inspectable` is whether the content of the window can be shown, and `modal` whether a menu is
    /// open, when F12 is left alone.
    pub fn key(
        &mut self,
        window: WindowId,
        event: &InputEvent,
        inspectable: bool,
        modal: bool,
    ) -> bool {
        let InputEvent::Key {
            pressed: true,
            key: Key::Function(12),
            modifiers,
            ..
        } = event
        else {
            return false;
        };

        if !self.enabled || modal || modifiers.control || modifiers.alt || modifiers.super_key {
            return false;
        }

        // In the inspector, or in the window that it shows, it closes it.
        if self.is_tool(window) || self.target() == Some(window) {
            self.pending = Some(Toggle::Close);

            return true;
        }

        if !inspectable {
            return false;
        }

        self.pending = Some(Toggle::Open(window));

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_platform::Modifiers;

    fn key(pressed: bool, key: Key, modifiers: Modifiers, repeat: bool) -> InputEvent {
        InputEvent::Key {
            pressed,
            key,
            modifiers,
            repeat,
        }
    }

    fn test_model() -> Rc<Model> {
        let tree = elg_ui::TreeRef::new();
        let view = elg_ui::IntoView::into_view(elg_ui::Text::new("x"));
        let mount = elg_ui::Mount::new(&tree, &view, elg_ui::EnvironmentValues::new());

        Model::new("T", InspectedTree::new(&tree, mount.root()))
    }

    fn f12() -> InputEvent {
        key(true, Key::Function(12), Modifiers::default(), false)
    }

    #[test]
    fn f12_going_down_is_the_inspectors_and_going_up_is_not() {
        let mut host = Host::new(true);

        assert!(host.key(WindowId(1), &f12(), true, false));
        assert_eq!(host.take_pending(), Some(Toggle::Open(WindowId(1))));
        assert!(!host.key(
            WindowId(1),
            &key(false, Key::Function(12), Modifiers::default(), false),
            true,
            false
        ));
        assert_eq!(host.take_pending(), None);

        // A key held down repeats, and the repeats are the inspector's too.
        assert!(host.key(
            WindowId(1),
            &key(true, Key::Function(12), Modifiers::default(), true),
            true,
            false
        ));
    }

    #[test]
    fn it_is_left_alone_with_a_modifier_or_a_menu_open_or_for_content_that_cannot_be_shown() {
        let mut host = Host::new(true);

        for modifiers in [
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            Modifiers {
                super_key: true,
                ..Modifiers::default()
            },
        ] {
            assert!(!host.key(
                WindowId(1),
                &key(true, Key::Function(12), modifiers, false),
                true,
                false
            ));
        }

        // Shift alone is still F12.
        assert!(host.key(
            WindowId(1),
            &key(
                true,
                Key::Function(12),
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
                false
            ),
            true,
            false
        ));
        host.take_pending();

        assert!(!host.key(WindowId(1), &f12(), true, true), "a menu is open");
        assert!(
            !host.key(WindowId(1), &f12(), false, false),
            "nothing to show"
        );
        assert!(!host.key(
            WindowId(1),
            &key(true, Key::Function(11), Modifiers::default(), false),
            true,
            false
        ));
        assert_eq!(host.take_pending(), None);
    }

    #[test]
    fn it_is_the_apps_when_the_app_does_not_let_it_open() {
        let mut host = Host::new(false);

        assert!(!host.key(WindowId(1), &f12(), true, false));
        assert_eq!(host.take_pending(), None);
    }

    #[test]
    fn f12_in_the_inspector_or_in_what_it_shows_closes_it_and_in_another_window_shows_that() {
        let mut host = Host::new(true);

        host.opened(WindowId(2), WindowId(1), test_model());

        assert!(host.key(WindowId(2), &f12(), false, false));
        assert_eq!(host.take_pending(), Some(Toggle::Close));
        assert!(host.key(WindowId(1), &f12(), true, false));
        assert_eq!(host.take_pending(), Some(Toggle::Close));
        assert!(host.key(WindowId(3), &f12(), true, false));
        assert_eq!(host.take_pending(), Some(Toggle::Open(WindowId(3))));

        host.closed();

        assert!(host.tool().is_none() && !host.is_tool(WindowId(2)));
    }
}
