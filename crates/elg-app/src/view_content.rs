//! A window that shows a view.

use crate::window::{Built, FrameRequest, WindowContent};
use elg_geometry::Size;
use elg_ui::{ColorSchemeKey, EnvironmentValues, Mount, ThemeColor, TreeRef, View, build_frame};

/// Shows a view in a window: it is mounted when the first frame is built, and a frame is made of
/// it each time the window needs one, and when anything it shows changes.
pub struct ViewContent {
    view: View,
    environment: EnvironmentValues,
    tree: TreeRef,
    mount: Option<Mount>,
}

impl ViewContent {
    /// Content that shows `view` in the environment of a window.
    pub fn new(view: View) -> Self {
        let mut environment = EnvironmentValues::new();

        environment.set::<ColorSchemeKey>(elg_ui::ColorScheme::Light);

        Self {
            view,
            environment,
            tree: TreeRef::new(),
            mount: None,
        }
    }

    /// The same content in `environment` instead of the default one.
    pub fn with_environment(mut self, environment: EnvironmentValues) -> Self {
        self.environment = environment;

        self
    }
}

impl WindowContent for ViewContent {
    fn build(&mut self, request: &FrameRequest) -> Built {
        // Mounted here, inside the run, so that what its bodies and effects throw is the app's.
        let root = self
            .mount
            .get_or_insert_with(|| Mount::new(&self.tree, &self.view, self.environment.clone()))
            .root();

        let background = self.environment.color(ThemeColor::Background);
        let size = Size::new(request.size.width, request.size.height);
        let frame = build_frame(&self.tree, root, size, request.scale, background);

        // Making the frame is what changed things to show: it needs no frame of its own.
        self.tree.take_changed();

        Built {
            scene: frame.scene,
            animating: frame.animating,
        }
    }

    fn changed(&mut self) -> bool {
        self.mount.is_some() && self.tree.take_changed()
    }
}
