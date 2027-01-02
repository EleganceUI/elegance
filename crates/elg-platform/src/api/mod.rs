//! The platform-agnostic contract: windows, events, input, accessibility, menus, and the run loop
//! interface that the layers above `elg-platform` build on.

pub(crate) mod access;
pub mod controls;
pub(crate) mod edges;
pub(crate) mod event;
pub(crate) mod history;
pub(crate) mod host;
pub(crate) mod input;
pub(crate) mod menus;
pub(crate) mod platform;
// What the window system and the web platform share of how input is told.
pub(crate) mod translate;
pub(crate) mod window;

pub use access::{
    AccessNode, AccessRole, AccessSnapshot, AccessibilityAction, AccessibilityActionKind,
    AccessibilityInfo, LiveRegion, ToggleState,
};
pub use edges::{RESIZE_MARGIN, ResizeEdge, resize_edge_at};
pub use event::{Event, NextTurn};
pub use history::{
    HistoryBackend, HistoryDirection, HistoryEvent, HistoryListener, HistoryMode,
    HistorySubscription, MemoryHistory, normalize_app_url, normalize_base_path,
};
pub use host::{Host, HostStep, SystemLoop};
pub use input::{
    DropEvent, GesturePhase, InputEvent, Key, Modifiers, PointerButton, PointerSource, apple_keys,
    primary_modifier, word_modifier,
};
pub use menus::{MenuEntry, MenuShortcut, SystemMenuRole, app_item_title};
pub use platform::{
    Clipboard, ClipboardImage, MAX_CLIPBOARD_IMAGE_BYTES, Platform, QuitQuery, Waker,
};
pub use window::{
    Cursor, Handles, MonitorInfo, NativeHandles, PopupSpec, TitleBar, Window, WindowDesc, WindowId,
    WindowMaterial,
};
