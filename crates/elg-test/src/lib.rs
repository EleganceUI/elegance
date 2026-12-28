//! Headless testing helpers for Elegance views and apps.
//!
//! [`TestWindow`] mounts any Elegance view at a size and scale and drives it through layout,
//! reactive effects, timers, lifecycle hooks, input dispatch, and accessibility without needing a
//! display server or a GPU. When pixel assertions are needed and an adapter is available,
//! [`TestWindow::render_pixels`] and [`render_scene`] render frames offscreen.
//!
//! For full `App` run-loop tests without a display, [`FakePlatform`], [`Control`], and
//! `AppHarness` (enabled by the default `app` feature) wire an `App` to an in-memory platform and
//! offscreen backend.
//!
//! # Testing a component
//!
//! ```
//! use elg_test::TestWindow;
//! use eleganceui::prelude::*;
//!
//! #[component]
//! fn Counter() -> impl IntoView {
//!     let mut count = State::new(0);
//!
//!     elg! {
//!         VStack(spacing: 12) {
//!             Text("Count: {count}")
//!             Button("Increment", move || count += 1)
//!         }
//!     }
//! }
//!
//! let mut window = TestWindow::sized(elg! { Counter() }, 300.0, 200.0);
//!
//! assert_eq!(window.text_labels(), ["Count: 0"]);
//! assert!(window.find_by_label("Increment").is_some());
//!
//! assert!(window.press_by_label("Increment"));
//! assert_eq!(window.text_labels(), ["Count: 1"]);
//!
//! assert!(window.press_by_label("Increment"));
//! assert_eq!(window.text_labels(), ["Count: 2"]);
//! ```

#[cfg(feature = "app")]
mod app;
mod clipboard;
mod clock;
mod desktop;
mod pixels;
mod platform;
mod storage;
#[cfg(feature = "webview")]
mod webview;
mod window;

#[cfg(feature = "app")]
pub use app::{AppHarness, Counting, OnBuild, OnInput, Seen, SeenFrame, one_at_a_time};
pub use clipboard::FakeClipboard;
pub use clock::TestClock;
pub use desktop::{DesktopSession, FakeDesktop};
pub use pixels::{Pixels, gpu_context, have_gpu, render_scene};
pub use platform::{
    Control, FakePlatform, FakeWindow, PopupFrame, Shown, WindowLog, held_in, images_in,
};
pub use storage::{FakeStorage, StorageSession};
#[cfg(feature = "webview")]
pub use webview::{FakeHistoryAction, FakeWebView, FakeWebViewHost};
pub use window::{
    DEFAULT_HEIGHT, DEFAULT_WIDTH, TestWindow, TestWindowOptions, bundled_fonts,
    pointer_button_event, pointer_moved_event,
};
