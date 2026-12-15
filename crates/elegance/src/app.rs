//! The app of a program written with the DSL: windows that show views.

use elg_app::ViewContent;
use elg_ui::IntoView;
use std::ops::Deref;

pub use elg_app::{AppHandle, WindowDesc, WindowHandle};

/// An app, whose windows show views. It does what [`elg_app::App`] does, which it derefs to, and
/// takes a view where that takes the content of a window.
#[derive(Default)]
pub struct App(elg_app::App);

impl App {
    pub fn new() -> Self {
        Self(elg_app::App::new())
    }

    /// Adds a window that shows `view`, which is opened when the app runs.
    pub fn window(&self, desc: WindowDesc, view: impl IntoView) -> &Self {
        self.0.window(desc, ViewContent::new(view.into_view()));

        self
    }

    /// Adds a window that shows what `root` makes, which is a function of the app: it is called when
    /// the window is made, and again when the code is patched while the app runs, in a build with the
    /// `hotreload` feature that `dx serve --hot-patch` runs. What the views kept is made again by the
    /// new code, and what the app keeps outside them stays. `root` must be the name of a function:
    /// patches reach the code of a function that is named, and not that of a closure that holds
    /// something.
    pub fn window_fn<V: IntoView>(
        &self,
        desc: WindowDesc,
        root: impl Fn() -> V + Copy + 'static,
    ) -> &Self {
        self.0.window(desc, ViewContent::from_fn(root));

        self
    }
}

impl App {
    /// The app of the layer below, for what takes the app itself and not a reference to it, as
    /// running it in a page does (`run_web`).
    pub fn into_inner(self) -> elg_app::App {
        self.0
    }
}

impl Deref for App {
    type Target = elg_app::App;

    fn deref(&self) -> &elg_app::App {
        &self.0
    }
}
