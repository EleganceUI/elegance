# Input, Desktop Services & Accessibility

## Pointer, Keyboard, Gestures & Keymaps

- **Pointer & clicks:** `.on_click`, `.on_double_click`, `.on_press`, `.on_hover_change`, `.hovered(binding)`, `.on_hover_position`, `.on_pointer_enter`, `.on_pointer_leave`, `.on_pointer` / `.on_pointer_capture`, `.on_scroll` / `.on_scroll_capture`, and `.pointer_style(...)`.
- **Keyboard & text:** `.on_key` / `.on_key_capture`, `.on_key_press`, `.on_text_input`, and declarative `Keymap` command routing (`.key_context(...)`, `.on_command(id, action)`, `.on_commands(...)`, supporting chorded `KeySequence` bindings).
- **Gestures:** `.on_drag`, `.on_long_press`, `.on_magnify`, `.on_rotate`, `.on_two_finger_double_tap`, or custom `.recognize(...)` recognizers with priority control (`GesturePriority`).

## Drag & Drop

### In-App Drag & Drop (`EventExt`)

Transfer typed Rust payloads between views with optional custom previews and targeting state:

```rust
use eleganceui::prelude::*;

elg! {
    HStack(spacing: 16) {
        Text("Item 1")
            .padding(8)
            .draggable(1usize)
        Text("Drop here")
            .padding(16)
            .drop_destination(|id: usize, _at| {
                // handle dropped item id
                true
            })
    }
}
```

A `ScrollView` scrolls by itself while a drag is held near its edge, if the drag began in it or can be dropped there. A drag goes on when its row is scrolled out of a lazy list, and is cancelled when the item is removed from it.

### OS File & Text Drops (`EventExt`)

Accept files or text dragged from outside the application with `.on_drop_with(|o| ...)` (or `.on_drop(is_targeted: ..., files: ..., text: ...)` in `elg!`). Always read dropped files using `eleganceui::files::read_file(&path)` so the same code works on desktop and web (see `examples/file-drop.rs`).

## Clipboard, Files & Platform Services (`eleganceui::files`, `eleganceui::platform`)

- **Rich clipboard (`ClipboardKey`):** Read and write plain text, HTML, RGBA `ClipboardImage`, and file lists via `Environment::<ClipboardKey>::new().get()`, or `WindowHandle::clipboard()` outside of the views.
- **File dialogs:** `files::choose_files`, `files::choose_folders`, `files::choose_save_file`. Read the chosen files with `files::read_file(&path)`, as with dropped files, and list a chosen folder with `files::read_folder(&path)`; both work on every platform. On the web `choose_files` and `choose_folders` open the browser's picker, which the browser allows only right after a click, a tap or a key, so call them from the handler of a button. A page gets one folder with a copy of the files in it, and cannot write to it. `choose_save_file` is not supported on the web, where a page gets no path to save to: it logs that and answers with nothing.
- **System integration:** `platform::notify` (OS notifications), `platform::set_badge`, `platform::set_progress`, `platform::TrayIcon` (system tray with menus), `platform::open_url`, `platform::open_path`, `platform::reveal_in_file_manager`.
- **The system's own window:** `WindowHandle::native_handles()`, or `native_handles()` of the window from `Environment::<WindowKey>::new().get()` in a view, gives the `HWND`, `NSView`, X11 window, `wl_surface` or web canvas and its display, for what Elegance has no call for. The types are those of `platform::raw_window_handle`. It is none until the window is made and once it has closed, and effects that read it run again at both, so an effect can begin something with the window and end it. Using a handle is `unsafe`, and on macOS only for the main thread.
- **Deep links:** Handle OS URL launches (`myapp://...`) with `App::on_open_urls` (forwarded automatically to mounted `Router` views).

## Focus Management (`EventExt`)

- `.focusable(true)` and `.focused(binding)` opt views into Tab traversal and two-way focus binding.
- `.focus_scope()` / `.focus_scope_with(...)` provides a `FocusHandle` via `FocusScopeKey` and restores previous focus on unmount. With `trap: is_open` it confines keyboard Tab navigation, as in a modal, and takes focus while it does.
- `.focus_visible(binding)` tracks whether keyboard focus indicators should show, and `.focus_ring(...)` customizes the focus ring appearance.

## Accessibility, Live Regions & Adaptive Preferences

Elegance builds a semantic `AccessTree` exported to Windows UI Automation, macOS VoiceOver, and Linux AT-SPI via AccessKit, and to a synchronized DOM ARIA tree on the web:

- **Labels & semantics (`AccessibilityExt`):** `.accessibility_label`, `.accessibility_value`, `.accessibility_hint`, `.accessibility_role`, `.accessibility_hidden`, `.accessibility_element`, and `.accessibility_action`.
- **Live regions:** Mark status banners, toasts, validation errors, or search counts with `.accessibility_live_region(.polite)` or `.accessibility_live_region(.assertive)` (`LiveRegion`) so screen readers announce updates or newly appearing messages without moving focus.
- **Active descendant:** Field-driven selectable lists (`SelectionController`) automatically expose `active_descendant` (`aria-activedescendant` on web) on the focused text field.
- **Adaptive environment keys (`EnvironmentExt`, `TextExt`):**
  - **RTL / Bidi:** `.layout_direction(.right_to_left)` (`LayoutDirectionKey`) flips horizontal stacks, padding edges, and directional layouts.
  - **Reduced motion:** `ReducedMotionKey` (synced from OS preferences or overridden via `.reduced_motion(true)`) softens or disables transitions and animations.
  - **Dynamic text scaling:** `DynamicTypeScaleKey` / `TextScaleKey` (`.dynamic_type_scale(...)`, `.text_scale(...)`) scales typography cleanly.
  - **Safe area insets:** `SafeAreaInsetsKey` with `.safe_area_padding(...)` and `.ignores_safe_area(...)`.
