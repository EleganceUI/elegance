//! Elegance: a declarative, reactive, GPU-rendered UI framework for desktop and web in Rust.
//!
//! ```ignore
//! use eleganceui::prelude::*;
//!
//! #[component]
//! fn Counter() -> impl IntoView {
//!     let mut count = State::new(0);
//!
//!     elg! {
//!         VStack(spacing: 16) {
//!             Text("{count}").font(.large_title)
//!             HStack(spacing: 8) {
//!                 Button("−", move || count -= 1)
//!                 Button("+", move || count += 1)
//!             }
//!         }
//!         .padding(24)
//!     }
//! }
//!
//! fn main() -> Result<std::process::ExitCode, Error> {
//!     App::new()
//!         .window(WindowDesc::new("Counter").size(360, 280), Counter)
//!         .run()
//! }
//! ```
//!
//! # The `elg!` DSL and Macros
//!
//! | Syntax / Macro | Meaning |
//! |---|---|
//! | `Name(a, b)` | `Name::elg_new((a, b))` via [`dsl::ElgNew`], which makes what [`dsl::Element`] says |
//! | `Name(a, key: v)` | Constructs `Name(a)` then calls `.key(v)` |
//! | `Name { ... }` | Gives an element the views of its block ([`ChildrenExt`]), or a closure (`{ item in ... }`) |
//! | `ForEach(xs, id: \|x\| x.id) { x in ... }` | Keyed dynamic list with in-place reconciliation |
//! | `if cond { ... } else { ... }` | Reactive conditional branch ([`struct@If`]) |
//! | `match value { pat => View(), ... }` | Reactive branch switching across enum arms |
//! | `.leading`, `.accent`, `.bold`, `.polite` | Typed [`dot`] shorthand converted to the parameter type |
//! | `"{count} left"` | Reactive string closure (`move \|\| format!("{count} left")`) |
//! | `{ expr }` | Any Rust expression implementing [`IntoView`] |
//! | `#[component]` | Turns a function into a [`Component`] with prop equality for in-place updates |
//! | `#[component(constructor)]` | On the impl of a struct: `elg!` makes it with `new`, with its methods as named arguments |
//! | `#[derive(DotValues)]` | Exposes unit enum variants as `.snake_case` dot shorthands in `elg!` |
//! | `#[derive(ViewExt)]` | Gives a component every modifier of views; the derive of a family (`LayoutExt`, ...) gives it that one |
//! | `#[derive(ChildrenExt)]` | Lets a struct with a field `children: Children` take a block |
//! | `#[derive(Route)]` | Derives [`Routable`] for URL-path [`Router`] enums with stacked layouts and queries |
//! | `#[derive(RouteParam)]` | Lets an enum of plain names be a value in a URL: a field of a route, or `nav.query_binding("tab")` |
//! | `asset!("path")` | Embeds bytes from `<crate>/assets/<path>` as an [`ImageSource`] |
//!
//! # Finding View Modifiers
//!
//! The modifiers of views are in families, each a trait that is re-exported in [`prelude`]. The views of the framework
//! have all of them. A component has those that it derives: `#[derive(ViewExt)]` for every family, or
//! `#[derive(LayoutExt, EventExt)]` for the ones named. [`Placement`] is not derived: every view has it.
//!
//! Concrete controls also expose inherent `.style(...)` builders (for example [`Button::style`],
//! [`TextField::style`]), while subtree-wide styling uses [`EnvironmentExt::control_style`].
//!
//! | What you want to do | Modifiers | Trait |
//! |---|---|---|
//! | Padding, frames, safe areas, the size and geometry it has | `.padding`, `.frame`, `.container_relative_frame`, `.aspect_ratio`, `.safe_area_padding`, `.ignores_safe_area`, `.on_size_change`, `.on_geometry_change`, `.coordinate_space` | [`LayoutExt`] |
//! | Backgrounds, borders, clips, shadows, filters, transforms | `.background`, `.background_in`, `.background_view`, `.overlay`, `.border`, `.outline`, `.mask`, `.backdrop_blur`, `.opacity`, `.corner_radius`, `.clip_shape`, `.clipped`, `.shadow`, `.inner_shadow`, `.blur`, `.offset`, `.rotation_effect`, `.scale_effect`, `.blend_mode`, `.allows_hit_testing`, `.content_shape`, `.tint`, `.redacted` | [`StyleExt`] |
//! | Fonts and typography | `.font`, `.font_weight`, `.foreground_style`, `.italic`, `.monospaced_digits`, `.line_spacing`, `.line_height`, `.line_limit`, `.tracking`, `.underline`, `.strikethrough`, `.text_shadow`, `.text_stroke` | [`TextExt`] |
//! | Pointer, keys, gestures, focus, drag and drop, selection | `.on_click`, `.on_double_click`, `.on_press`, `.on_hover_change`, `.hovered`, `.on_pointer`, `.on_key`, `.on_command`, `.on_scroll`, `.on_drag`, `.on_long_press`, `.on_magnify`, `.on_rotate`, `.disabled`, `.pointer_style`, `.window_drag_area`, `.focused`, `.focusable`, `.focus_scope`, `.focus_visible`, `.focus_ring`, `.draggable`, `.drop_destination`, `.on_drop`, `.selection` | [`EventExt`] |
//! | Overlays and menus | `.popover`, `.sheet`, `.alert`, `.tooltip`, `.context_menu`, `.floating`, `.floating_container` | [`OverlayExt`] |
//! | Animations and keyframes | `.animation`, `.animates_layout`, `.keyframe_animator`, `.matched_geometry` | [`AnimationExt`] |
//! | Theme, tokens, control styles, links, environment | `.control_style`, `.theme`, `.color_scheme`, `.tokens`, `.environment`, `.reduced_motion`, `.layout_direction`, `.open_url_handler`, `.open_in_new_window_handler` | [`EnvironmentExt`] |
//! | What runs as it appears or changes, and tasks | `.on_appear`, `.on_disappear`, `.on_change`, `.task`, `.task_id` | [`LifecycleExt`] |
//! | Accessibility and live regions | `.accessibility_label`, `.accessibility_value`, `.accessibility_hint`, `.accessibility_role`, `.accessibility_live_region`, `.accessibility_hidden`, `.accessibility_action` | [`AccessibilityExt`] |
//! | Modifiers of your own | `.modifier`, `.modifiers`, `.apply`, `.layout_modifier`, `.decoration_modifier`, `.effect_modifier`, `.event_modifier` | [`ModifierExt`] |
//! | What it says to the view it is in, and its identity | `.grid_cell_columns`, `.grid_cell_alignment`, `.grid_column_alignment`, `.pane_size`, `.pane_visible`, `.scroll_target`, `.layout_value`, `.layout_priority`, `.z_index`, `.id`, `.transition` | [`Placement`] |
//! | Shape fill, stroke, trim | `.fill`, `.stroke`, `.stroke_border`, `.trim` | [`ShapeExt`], of shapes |
//!
//! # Cargo Feature Flags
//!
//! | Feature | Default | Purpose |
//! |---|---|---|
//! | `inspector` | Yes | Enables the live DevTools inspector (`F12`). Disable for smaller release binaries. |
//! | `image-formats` | Yes | Enables JPEG, GIF, WebP, BMP, TIFF, and ICO decoders (PNG is always enabled). Individual decoders (`image-jpeg`, `image-gif`, `image-webp`, `image-bmp`, `image-tiff`, `image-ico`) can be selected with `default-features = false`. |
//! | `database` | No | Adds `storage::database`: SQLite, which is compiled in and needs a C compiler, and IndexedDB on the web. |
//! | `hotreload` | No | Enables live hot patching via `dx serve --hot-patch --features hotreload` (debug builds only). |
//! | `puffin` | No | Streams frame profiling spans to `puffin_viewer` when `ELG_PROFILE=puffin` is set (desktop). |
//! | `webgl` | No | Enables the WebGL fallback backend on `wasm32` when WebGPU is unavailable. |
//! | `embedded-icons` | No | Embeds icon font files into WebAssembly binaries instead of fetching them on demand. |
//! | `phosphor-extra` | No | Bundles the thin, light, and duotone Phosphor icon weights. |
//! | `dxc` | No | Statically links DXC on Windows for app-side wgpu shaders (requires Visual Studio C++ ATL). |
//! | `patched-wgpu-hal` | No | Opts into the repository's patched `wgpu-hal` swapchain and DX12 shader cache hooks. |
//! | `test-utils` | No | Exposes `eleganceui::test` (`elg-test`) for displayless headless component and app testing. |
//! | `webview` | No | Enables embedded cross-platform [`WebView`] and [`WebViewHandle`] support (WebView2 on Windows, `<iframe>` on WebAssembly). |
//!
//! # Platform Notes
//!
//! - **Windows:** Direct3D 12 via wgpu, native per-window menu bar, Windows UI Automation via AccessKit.
//! - **macOS:** Metal via wgpu, native screen menu bar (standard menus merged unless `App::standard_menus(false)`), VoiceOver via AccessKit.
//! - **Linux (X11 & Wayland):** Vulkan via wgpu, AT-SPI via AccessKit. Floating popups use native popup windows where supported (Wayland `xdg_popup` and composited X11) and fall back cleanly to the in-window floating layer otherwise.
//! - **Web (`wasm32-unknown-unknown`):** WebGPU with optional `webgl` fallback, DOM ARIA mirror and live regions, browser History API (`pushState`/`replaceState`/`popstate`) for [`Router`], and `cargo xtask web <example>` bundling. Panics abort on WebAssembly.

// The macros name this crate as `::eleganceui`, which inside it is this.
extern crate self as eleganceui;

/// An image compiled into the program from the `assets/` folder of the crate that calls this:
/// `Image(asset!("images/logo.png"))`, with the path relative to `<crate>/assets/`. The bytes are in the
/// program, so it works wherever the app is run from (the app, a preview, an installed copy), unlike a
/// relative file path, which is resolved against the current directory. A file that is not there is an
/// error when the program is built, and a change to it builds the program again. An embedded image is not
/// reloaded by `dx serve --hot-patch`.
#[macro_export]
macro_rules! asset {
    ($path:literal) => {
        $crate::__private::ImageSource::data(
            &::std::include_bytes!(::std::concat!(
                ::std::env!("CARGO_MANIFEST_DIR"),
                "/assets/",
                $path
            ))[..],
        )
    };
}

pub mod app;
mod children;
mod constructors;
mod controls;
pub mod dot;
pub mod dsl;
mod elements;
mod images;
mod layout;
pub mod prelude;
mod shapes;

/// What an app saves, under the id that `App::id` gives it: `storage::kv()` for settings and other small values,
/// `storage::session()` for those that last as long as the app runs, and `storage::secure()` for secrets. Many records
/// go to `storage::database`, with the feature of that name. A `Storage` has all of them on any other thread, and in a
/// program that runs no app. What a platform implements (`StorageBackend` and
/// its parts) is not for apps, and is not here.
pub mod storage {
    pub use elg_platform::storage::{
        Answer, FromValue, KeyValueStore, MAX_KEY_BYTES, MAX_SECRET_BYTES, MAX_SECRET_KEY_BYTES,
        Secret, SecretAnswer, SecretError, SecureStorage, Storage, Value, kv, secure, session,
    };

    /// Records in tables, with indexes and transactions: SQLite on a desktop and IndexedDB on the web (the feature
    /// `database`).
    #[cfg(feature = "database")]
    pub mod database {
        pub use elg_platform::storage::database::{
            Database, DatabaseAnswer, DatabaseError, Key, MAX_RECORD_BYTES, Query, Record, Schema,
            Transaction, Version, database,
        };
    }

    /// What only a browser has: the cookies of the page. It is in every build, and an error that says so elsewhere.
    pub mod web {
        pub use elg_platform::storage::web::{Cookie, Cookies, Expiry, SameSite, cookies};
    }
}

/// Headless helpers for testing views and apps without a display (`TestWindow`, `TestClock`,
/// `FakeClipboard`, `FakeDesktop`, `FakeStorage`, `FakePlatform`, `AppHarness`, and optional offscreen pixels).
///
/// Available behind the `test-utils` feature (or by depending on `elg-test` directly in
/// `[dev-dependencies]`).
///
/// ```
/// use eleganceui::prelude::*;
/// use eleganceui::test::TestWindow;
///
/// #[component]
/// fn Counter() -> impl IntoView {
///     let mut count = State::new(0);
///
///     elg! {
///         VStack(spacing: 8) {
///             Text("Count: {count}")
///             Button("+", move || count += 1)
///         }
///     }
/// }
///
/// let mut window = TestWindow::sized(elg! { Counter() }, 240.0, 160.0);
///
/// assert_eq!(window.text_labels(), ["Count: 0"]);
/// assert!(window.press_by_label("+"));
/// assert_eq!(window.text_labels(), ["Count: 1"]);
/// ```
#[cfg(feature = "test-utils")]
pub mod test {
    pub use elg_test::*;
}

/// The files of the person, on every platform: the dialogs that choose files and folders, and reading what was chosen or
/// dropped, as `eleganceui::files::read_file`.
pub mod files {
    pub use elg_platform::desktop::{
        ChooseFolderOptions, FileFilter, FolderEntry, OpenFilesOptions, SaveFileOptions,
        choose_files, choose_folders, choose_save_file, read_file, read_folder,
    };
}

/// What the system does for an app beside its windows: notifications, the badge and progress on the icon, the tray icon,
/// and opening URLs and files in other apps, as `eleganceui::platform::notify`. What a platform implements
/// (`DesktopBackend` and its parts) is not for apps, and is not here.
///
/// For what Elegance has no call for, an app can ask the system itself: `WindowHandle::native_handles`, and
/// `WindowRef::native_handles` in a view, say what the window system calls a window. Each system has its own kind:
///
/// ```no_run
/// use eleganceui::platform::raw_window_handle::RawWindowHandle;
/// use eleganceui::prelude::*;
///
/// fn use_system_window(window: &WindowHandle) {
///     let Some(native) = window.native_handles() else {
///         return;
///     };
///
///     match native.window {
///         RawWindowHandle::Win32(own) => println!("an HWND: {}", own.hwnd),
///         RawWindowHandle::AppKit(own) => println!("an NSView: {:?}", own.ns_view),
///         RawWindowHandle::Xlib(own) => println!("a window of X11: {}", own.window),
///         // `native.display` has the `wl_display` that this belongs to.
///         RawWindowHandle::Wayland(own) => println!("a wl_surface: {:?}", own.surface),
///         _ => {}
///     }
/// }
/// ```
pub mod platform {
    pub use elg_platform::desktop::{
        Notification, ProgressState, TrayIcon, TrayIconOptions, TrayMenuItem, notify, open_path,
        open_url, reveal_in_file_manager, set_badge, set_progress,
    };
    pub use elg_platform::{NativeHandles, raw_window_handle};
}

// What the prelude has is also at the root, as `eleganceui::Size`.
pub use prelude::*;

/// The version of the library, as `major.minor.patch`.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub use eleganceui_macros::{DotValues, Route, RouteParam, component, elg};
pub use elg_core::Os;
pub use elg_ui::{IntoProp, IntoView, Prop, RouteParam, View};

/// Where the macros find `Prop` and `IntoProp`.
pub mod prop {
    pub use elg_ui::{IntoProp, Prop};
}

/// What the expansions of the macros name. Not for use.
#[doc(hidden)]
pub mod __private {
    pub use crate::children::ChildrenExt;
    pub use crate::dsl::{
        Element, ElgNew, Interpolated, Missing, ReadPlain, ReadReactive, Reader, if_view,
        match_view,
    };
    pub use crate::layout::{ChildrenOfElement, ChildrenOfLayout, LayoutArg};
    pub use elg_ui::__elg_only;
    pub use elg_ui::ext::{
        AccessibilityExt, AnimationExt, EnvironmentExt, EventExt, LayoutExt, LifecycleExt,
        Modified, ModifierExt, ModifierFn, OverlayExt, StyleExt, TextExt, ViewModifiers,
    };
    pub use elg_ui::{Children, Component, ImageSource, IntoView, View};

    /// The modifier methods of every extension trait, so `elg!` can call them as methods.
    pub mod traits {
        pub use elg_ui::{
            AccessibilityExt as _, AnimationExt as _, EnvironmentExt as _, EventExt as _,
            LayoutExt as _, LifecycleExt as _, ModifierExt as _, OverlayExt as _, Placement as _,
            ShapeExt as _, StyleExt as _, TextExt as _,
        };
    }

    /// Two values of a prop of a component, which `#[component]` compares for `Component::same_as`: by `==` where
    /// their type has it (`SameByEq`), and as not the same where it has not (`SameNever`, which method lookup comes to
    /// only then, as it takes one more reference).
    pub struct Same<'a, T>(pub &'a T, pub &'a T);

    pub trait SameByEq {
        fn same(&self) -> bool;
    }

    impl<T: PartialEq> SameByEq for Same<'_, T> {
        fn same(&self) -> bool {
            self.0 == self.1
        }
    }

    pub trait SameNever {
        fn same(&self) -> bool;
    }

    impl<T> SameNever for &Same<'_, T> {
        fn same(&self) -> bool {
            false
        }
    }

    /// A `.name` shorthand's value, a clone of its namespace field. A function rather than
    /// `Clone::clone` in the expansion, which clippy flags as `clone_on_copy` in user code.
    #[inline]
    pub fn dot_value<T: Clone>(value: &T) -> T {
        value.clone()
    }
}
