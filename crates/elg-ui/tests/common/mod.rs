//! A window to put a view in, as the C++ tests of events do: a white 100 by 100 window with the
//! view in it.
#![allow(dead_code)]

use elg_geometry::{Point, ProposedSize};
use elg_paint::Color;
use elg_ui::{
    ElementId, EnvironmentValues, EventTarget, FocusKey, FocusManager, IntoView, Mount, Rectangle,
    ShapeExt, TreeRef, View, ViewExt, ZStack,
};

pub struct Window {
    pub tree: TreeRef,
    pub focus: FocusManager,
    pub root: ElementId,
    mount: Mount,
}

fn white() -> Color {
    Color::new(1.0, 1.0, 1.0, 1.0)
}

pub fn black() -> Color {
    Color::new(0.0, 0.0, 0.0, 1.0)
}

/// A black square, to give handlers something to be hit on.
pub fn square() -> View {
    Rectangle.fill(black()).into_view()
}

impl Window {
    /// The view at (25, 25), 50 by 50, over a view that hears nothing.
    pub fn new(view: impl IntoView) -> Self {
        let content = ZStack::new()
            .child(Rectangle.fill(white()))
            .child(view.into_view().frame(50.0, 50.0));

        Self::fill(content)
    }

    /// `view` as the window's content, laid out from its top left corner.
    pub fn fill(view: impl IntoView) -> Self {
        Self::sized(view, 100.0, 100.0)
    }

    pub fn sized(view: impl IntoView, width: f32, height: f32) -> Self {
        let tree = TreeRef::new();
        let focus = FocusManager::new(&tree);
        let mut environment = EnvironmentValues::new();

        environment.set::<FocusKey>(Some(focus.clone()));

        let mount = Mount::new(&tree, &view.into_view(), environment);
        let root = mount.root();
        let proposal = ProposedSize {
            width: Some(width),
            height: Some(height),
        };

        tree.size_that_fits(root, proposal);
        tree.place(root, Point::default(), proposal);

        Self {
            tree,
            focus,
            root,
            mount,
        }
    }

    pub fn path_at(&self, x: f32, y: f32) -> Vec<ElementId> {
        self.tree.hit_test(self.root, Point::new(x, y))
    }

    /// The handlers of events under a point, outermost first.
    pub fn targets_at(&self, x: f32, y: f32) -> Vec<EventTarget> {
        self.path_at(x, y)
            .into_iter()
            .filter_map(|id| self.tree.event_target(id))
            .collect()
    }

    pub fn mount(&self) -> &Mount {
        &self.mount
    }
}
