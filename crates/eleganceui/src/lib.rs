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
//! | `Name(a, b)` | `Name::elg_new((a, b))` via [`dsl::ElgNew`] |
//! | `Name(a, key: v)` | Constructs `Name(a)` then calls `.key(v)` |
//! | `Name { ... }` | Gives an element the views of its block ([`ChildrenExt`]), or a closure (`{ item in ... }`) |
//! | `ForEach(xs, id: \|x\| x.id) { x in ... }` | Keyed dynamic list with in-place reconciliation |
//! | `if cond { ... } else { ... }` | Reactive conditional branch ([`struct@If`]) |
//! | `match value { pat => View(), ... }` | Reactive branch switching across enum arms |
//! | `.leading`, `.accent`, `.bold`, `.polite` | Typed [`dot`] shorthand converted to the parameter type |
//! | `"{count} left"` | Reactive string closure (`move \|\| format!("{count} left")`) |
//! | `{ expr }` | Any Rust expression implementing [`IntoView`] |
//! | `#[component]` | Turns a function into a [`Component`] with prop equality for in-place updates |
//! | `#[derive(DotValues)]` | Exposes unit enum variants as `.snake_case` dot shorthands in `elg!` |
//! | `#[derive(ChildrenExt)]` | Lets a struct with a field `children: Children` take a block |
//! | `#[derive(Route)]` | Derives [`Routable`] for URL-path [`Router`] enums with stacked layouts and queries |
//! | `#[elg_builder]` | Adds typed leading-dot helpers (and optional constructor) to custom view builders |
//! | `asset!("path")` | Embeds bytes from `<crate>/assets/<path>` as an [`ImageSource`] |
//!
//! # Finding View Modifiers
//!
//! All view modifiers are implemented for every [`IntoView`] via extension traits re-exported in
//! [`prelude`]. Concrete controls also expose inherent `.style(...)` builders (for example
//! [`Button::style`], [`TextField::style`]), while subtree-wide styling uses
//! [`ControlStyleExt::control_style`].
//!
//! | What you want to do | Modifiers | Trait |
//! |---|---|---|
//! | Layout, padding, frames, safe areas | `.padding`, `.frame`, `.frame_flexible`, `.relative_frame`, `.container_relative_frame`, `.fixed_size`, `.aspect_ratio`, `.layout_priority`, `.safe_area_padding`, `.ignores_safe_area` | [`ViewExt`] |
//! | Backgrounds, overlays, borders, masks | `.background`, `.background_in`, `.background_view`, `.overlay`, `.border`, `.hairline_border`, `.outline`, `.mask`, `.backdrop_blur` | [`DecorationExt`], [`BackdropExt`] |
//! | Opacity, clips, shadows, blur, transforms | `.opacity`, `.corner_radius`, `.continuous_corner_radius`, `.clip_shape`, `.clipped`, `.shadow`, `.inner_shadow`, `.blur`, `.offset`, `.rotation_effect`, `.scale_effect`, `.skew_effect`, `.blend_mode`, `.z_index`, `.allows_hit_testing` | [`EffectsExt`] |
//! | Lifecycle, tasks, view identity | `.on_appear`, `.on_disappear`, `.on_change`, `.task`, `.task_id`, `.id` | [`LifecycleExt`] |
//! | Pointer, keyboard, gestures, disabled | `.on_click`, `.on_double_click`, `.on_activate`, `.on_hover_change`, `.hovered`, `.on_pointer`, `.on_key`, `.on_command`, `.on_scroll`, `.on_drag`, `.on_long_press`, `.on_magnify`, `.on_rotate`, `.focused`, `.focusable`, `.disabled`, `.pointer_style`, `.window_drag_area` | [`EventExt`] |
//! | Focus scopes, traps, focus rings | `.focus_scope`, `.focus_trap`, `.focus_visible`, `.focus_ring` | [`FocusExt`] |
//! | Transitions, animations, keyframes | `.transition`, `.animation`, `.animates_layout`, `.keyframe_animator`, `.matched_geometry` | [`TransitionExt`], [`ImplicitAnimationExt`], [`LayoutAnimationExt`], [`KeyframeAnimatorExt`], [`MatchedGeometryExt`] |
//! | Fonts & typography | `.font`, `.font_weight`, `.foreground_style`, `.italic`, `.monospaced_digits`, `.line_spacing`, `.line_height`, `.line_limit`, `.tracking`, `.underline`, `.strikethrough`, `.text_shadow`, `.text_stroke` | [`FontExt`], [`TextExt`] |
//! | Themes, tokens, styles, environment | `.control_style`, `.theme`, `.color_scheme`, `.tint`, `.tokens`, `.redacted`, `.unredacted`, `.environment`, `.reduced_motion`, `.layout_direction` | [`ControlStyleExt`], [`EnvironmentExt`], [`TintExt`], [`TokensExt`], [`RedactedExt`] |
//! | Overlays & menus | `.popover`, `.sheet`, `.alert`, `.tooltip`, `.context_menu`, `.floating`, `.floating_container` | [`PopoverExt`], [`SheetExt`], [`AlertExt`], [`TooltipExt`], [`ContextMenuExt`], [`FloatingExt`], [`FloatingContainerExt`] |
//! | Drag & drop (in-app & OS files) | `.draggable`, `.drop_destination`, `.on_drop` | [`DraggableExt`], [`DropDestinationExt`], [`DropExt`] |
//! | Selection, grids, split panes, scroll snap | `.selection`, `.grid_cell_columns`, `.grid_cell_alignment`, `.pane_size`, `.pane_visible`, `.scroll_target`, `.layout_value` | [`SelectionExt`], [`GridExt`], [`PaneExt`], [`ScrollExt`], [`LayoutValueExt`] |
//! | Size & geometry observation | `.on_size_change`, `.on_geometry_change`, `.coordinate_space` | [`SizeObserverExt`], [`GeometryExt`] |
//! | Accessibility & live regions | `.accessibility_label`, `.accessibility_value`, `.accessibility_hint`, `.accessibility_role`, `.accessibility_live_region`, `.accessibility_hidden`, `.accessibility_action` | [`AccessibilityExt`] |
//! | Custom modifiers & link handlers | `.modifier`, `.decoration_modifier`, `.effect_modifier`, `.event_modifier`, `.open_url_handler`, `.open_in_new_window_handler` | [`ViewModifierExt`], [`ModifierProtocolsExt`], [`LinkExt`] |
//! | Shape fill, stroke, trim | `.fill`, `.stroke`, `.stroke_border`, `.trim` | [`ShapeExt`] |
//!
//! # Cargo Feature Flags
//!
//! | Feature | Default | Purpose |
//! |---|---|---|
//! | `inspector` | Yes | Enables the live DevTools inspector (`F12`). Disable for smaller release binaries. |
//! | `image-formats` | Yes | Enables JPEG, GIF, WebP, BMP, TIFF, and ICO decoders (PNG is always enabled). Individual decoders (`image-jpeg`, `image-gif`, `image-webp`, `image-bmp`, `image-tiff`, `image-ico`) can be selected with `default-features = false`. |
//! | `hotreload` | No | Enables live hot patching via `dx serve --hot-patch --features hotreload` (debug builds only). |
//! | `puffin` | No | Streams frame profiling spans to `puffin_viewer` when `ELG_PROFILE=puffin` is set (desktop). |
//! | `webgl` | No | Enables the WebGL fallback backend on `wasm32` when WebGPU is unavailable. |
//! | `embedded-icons` | No | Embeds icon font files into WebAssembly binaries instead of fetching them on demand. |
//! | `phosphor-extra` | No | Bundles the thin, light, and duotone Phosphor icon weights. |
//! | `dxc` | No | Statically links DXC on Windows for app-side wgpu shaders (requires Visual Studio C++ ATL). |
//! | `patched-wgpu-hal` | No | Opts into the repository's patched `wgpu-hal` swapchain and DX12 shader cache hooks. |
//! | `test-utils` | No | Exposes `eleganceui::test` (`elg-test`) for displayless headless component and app testing. |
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

/// Headless helpers for testing views and apps without a display (`TestWindow`, `TestClock`,
/// `FakeClipboard`, `FakeDesktop`, `FakePlatform`, `AppHarness`, and optional offscreen pixels).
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

/// The system's dialogs, notifications, badge and tray icon, as `eleganceui::desktop::TrayMenuItem`. What
/// a platform implements (`DesktopBackend` and its parts) is not for apps, and is not here.
pub mod desktop {
    pub use elg_platform::desktop::{
        ChooseFolderOptions, FileFilter, Notification, OpenFilesOptions, ProgressState,
        SaveFileOptions, TrayIcon, TrayIconOptions, TrayMenuItem, choose_files, choose_folders,
        choose_save_file, notify, open_path, open_url, read_file, reveal_in_file_manager,
        set_badge, set_progress,
    };
}

// What the prelude has is also at the root, as `eleganceui::Size`.
pub use prelude::*;

/// The version of the library, as `major.minor.patch`.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub use eleganceui_macros::{DotValues, Route, component, elg, elg_builder};
pub use elg_core::Os;
pub use elg_ui::{IntoProp, IntoView, Prop, View};

/// Where the macros find `Prop` and `IntoProp`.
pub mod prop {
    pub use elg_ui::{IntoProp, Prop};
}

/// What the expansions of the macros name. Not for use.
#[doc(hidden)]
pub mod __private {
    pub use crate::children::ChildrenExt;
    pub use crate::dsl::{
        ElgNew, Interpolated, Missing, ReadPlain, ReadReactive, Reader, if_view, match_view,
    };
    pub use crate::layout::{ChildrenOfElement, ChildrenOfLayout, LayoutArg};
    pub use elg_ui::{Children, Component, ImageSource, IntoView, View};

    /// The modifier methods of every extension trait, so `elg!` can call them as methods.
    pub mod traits {
        pub use elg_ui::{
            AccessibilityExt as _, AlertExt as _, BackdropExt as _, ContextMenuExt as _,
            ControlStyleExt as _, DecorationExt as _, DraggableExt as _, DropDestinationExt as _,
            DropExt as _, EffectsExt as _, EnvironmentExt as _, EventExt as _,
            FloatingContainerExt as _, FloatingExt as _, FocusExt as _, FontExt as _,
            GeometryExt as _, GridExt as _, ImplicitAnimationExt as _, KeyframeAnimatorExt as _,
            LayoutAnimationExt as _, LayoutValueExt as _, LifecycleExt as _, LinkExt as _,
            MatchedGeometryExt as _, ModifierProtocolsExt as _, PaneExt as _, PopoverExt as _,
            RedactedExt as _, ScrollExt as _, SelectionExt as _, ShapeExt as _, SheetExt as _,
            SizeObserverExt as _, TextExt as _, TintExt as _, TokensExt as _, TooltipExt as _,
            TransitionExt as _, ViewExt as _, ViewModifierExt as _,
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
