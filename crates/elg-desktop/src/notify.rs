//! Notifications.

/// A notification of the system: what it says, and what clicking it does.
pub struct Notification {
    pub title: String,
    pub body: String,
    pub(crate) on_click: Option<Box<dyn FnOnce()>>,
}

impl Notification {
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            on_click: None,
        }
    }

    /// What clicking the notification does, on the UI thread while the app runs.
    pub fn on_click(mut self, action: impl FnOnce() + 'static) -> Self {
        self.on_click = Some(Box::new(action));

        self
    }
}

impl std::fmt::Debug for Notification {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notification")
            .field("title", &self.title)
            .field("body", &self.body)
            .field("clickable", &self.on_click.is_some())
            .finish()
    }
}
