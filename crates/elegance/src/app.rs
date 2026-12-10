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
}

impl Deref for App {
    type Target = elg_app::App;

    fn deref(&self) -> &elg_app::App {
        &self.0
    }
}
