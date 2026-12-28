//! A view in a tree of its own, without a window.

use elg_geometry::{Point, ProposedSize};
use elg_platform::{Modifiers, PointerButton};
use elg_ui::{
    EnvironmentValues, EventDispatcher, FocusKey, FocusManager, IntoView, Mount, PointerKind,
    TreeRef,
};

/// The size that `view` takes where it may have 400 points each way.
pub fn size_of(view: impl IntoView) -> (f32, f32) {
    let view = view.into_view();
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(400.0),
        height: Some(400.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let frame = tree.frame(mount.root()).expect("it is placed");

    (frame.width, frame.height)
}

/// Clicks at `at` in `view`, in a tree of its own.
pub fn click(view: impl IntoView, at: Point) {
    let tree = TreeRef::new();
    let focus = FocusManager::new(&tree);
    let mut environment = EnvironmentValues::new();

    environment.set::<FocusKey>(Some(focus.clone()));

    let mount = Mount::new(&tree, &view.into_view(), environment);

    tree.place_settled(mount.root(), Point::default(), ProposedSize::default());

    let mut events = EventDispatcher::new(&tree, mount.root(), focus);

    for kind in [PointerKind::Down, PointerKind::Up] {
        events.pointer_button(kind, at, PointerButton::Left, 1, Modifiers::default());
    }
}
