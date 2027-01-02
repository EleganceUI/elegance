//! What the rest of Elegance needs of the system: its windows (how to ask for one, what happens to
//! it, and how to wait for that), its desktop services, its media, and where an app saves its values.
//!
//! The interface is at the root of this crate (defined in `api`), and [`desktop`] has the desktop
//! services that apps call, and [`storage`] what an app saves. What talks to a system is behind the `system` feature, so that the
//! layers that only need the interface do not build it:
//!
//! - `windowing`: the windows, input, clipboard and the tree for screen readers, with winit.
//! - `desktop::native`: dialogs, notifications, badge and progress, and the tray icon.
//! - `media`: cameras and video.
//! - `storage::native`: the preferences of macOS, and files elsewhere, and the keychain of each system.

mod api;
pub mod desktop;
pub mod gpu_image;
#[cfg(feature = "system")]
pub mod media;
mod probe;
pub mod storage;
mod system;
pub mod web;
#[cfg(feature = "webview")]
pub mod webview;
#[cfg(all(feature = "system", windows))]
pub(crate) mod win32_util;
#[cfg(feature = "system")]
pub mod windowing;

pub use api::controls;
pub(crate) use api::translate;
pub use api::translate::CLICK_TIME;
pub use api::{
    AccessNode, AccessRole, AccessSnapshot, AccessibilityAction, AccessibilityActionKind,
    AccessibilityInfo, Clipboard, ClipboardImage, Cursor, DropEvent, Event, GesturePhase, Handles,
    HistoryBackend, HistoryDirection, HistoryEvent, HistoryListener, HistoryMode,
    HistorySubscription, Host, HostStep, InputEvent, Key, LiveRegion, MAX_CLIPBOARD_IMAGE_BYTES,
    MemoryHistory, MenuEntry, MenuShortcut, Modifiers, MonitorInfo, NativeHandles, NextTurn,
    Platform, PointerButton, PointerSource, PopupSpec, QuitQuery, RESIZE_MARGIN, ResizeEdge,
    SystemLoop, SystemMenuRole, TitleBar, ToggleState, Waker, Window, WindowDesc, WindowId,
    WindowMaterial, app_item_title, apple_keys, normalize_app_url, normalize_base_path,
    primary_modifier, resize_edge_at, word_modifier,
};
pub use elg_geometry::SafeAreaInsets;
pub use probe::{
    AccentAnswer, MAX_SYSTEM_TEXT_SCALE, MIN_SYSTEM_TEXT_SCALE, ProcessUsage,
    clamp_system_text_scale, emoji_font_candidates, fallback_font_candidates, process_usage,
    request_system_accent_color, system_font_candidates, system_font_file, warn_no_system_font,
};
/// The library that the types of [`NativeHandles`] come from, in the version that they are of.
pub use raw_window_handle;
pub use system::{
    system_desktop, system_desktop_backend, system_has_display, system_history,
    system_media_backend, system_platform, system_storage_backend,
};
