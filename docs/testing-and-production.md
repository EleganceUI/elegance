# Testing & Production

## Headless Testing Without a Display (`elg-test` / `eleganceui::test`)

Apps and component libraries can mount views, drive the run loop, inject input, inspect accessibility, and mock desktop services without a display server or GPU.

Enable the `test-utils` feature on `eleganceui` in `[dev-dependencies]` (or depend on `elg-test` directly):

```toml
[dev-dependencies]
eleganceui = { git = "https://github.com/EleganceUI/elegance", branch = "main", features = ["test-utils"] }
```

### Testing a Component

```rust
use eleganceui::prelude::*;
use eleganceui::test::TestWindow;

#[component]
fn Counter() -> impl IntoView {
    let mut count = State::new(0);

    elg! {
        VStack(spacing: 8) {
            Text("Count: {count}")
            Button("+", move || count += 1)
        }
    }
}

#[test]
fn counter_increments_when_button_is_pressed() {
    let mut window = TestWindow::sized(elg! { Counter() }, 240.0, 160.0);

    assert_eq!(window.text_labels(), ["Count: 0"]);
    assert!(window.press_by_label("+"));
    assert_eq!(window.text_labels(), ["Count: 1"]);
}
```

### Available Helpers

- **`TestWindow` & `TestWindowOptions`:** Mount views at any logical size and scale, advance time with `TestClock` (`advance`, `set_time`, `step`, `settle`), inject pointer/scroll/key/text input, query nodes by label/role/placeholder (`find_by_label`, `find_by_role`, `focused_node`, `accessibility_tree`), and trigger actions (`press_by_label`, `click_by_label`, `focus_by_label`, `set_value_by_label`).
- **`FakeClipboard` & `FakeDesktop`:** In-memory stand-ins for clipboard and desktop dialogs/notifications/tray/URLs so tests never touch OS services.
- **`AppHarness` & `FakePlatform`:** Drive full `App` lifecycle tests (multi-window, menus, close requests, errors, deep links) headlessly.
- **Optional pixel rendering:** `TestWindow::render_pixels` renders frames offscreen via `wgpu` when a GPU adapter is present (`have_gpu()`). Tests that do not call `render_pixels` need no GPU and no display.

## Error Handling & Close Requests

- **`App::on_error`:** Elegance builds with `panic = "unwind"` on desktop and catches panics at app-code boundaries (view bodies, callbacks, effects, custom layouts/styles) to report them through `App::on_error` (`ErrorAction::Continue` or `Quit`) rather than silently corrupting state. On WebAssembly, panics are logged and abort.
- **`App::on_close_request`:** Intercepts window close requests and returns `CloseAnswer::Close` or `CloseAnswer::Stay` (with `request.close()` to confirm asynchronously after showing an unsaved-changes dialog).

## Developer Tools & Profiling

- **Live Inspector (`F12`):** Enabled by the default `inspector` feature. Inspect the live element tree, breadcrumbs, box metrics, layout guides, properties, accessibility tree, and element picking. Disable the `inspector` feature in release builds when you do not want it bundled.
- **Performance Overlay (`F7` or `Ctrl+F12`):** Displays live frame times, 1% lows, stage costs, and damage tracking. Start with it visible via `ELG_PERF_OVERLAY=1`.
- **Profiling Switches:**
  - `ELG_PROFILE=summary` prints per-stage timing summaries to stderr.
  - `ELG_PROFILE=puffin` (with `--features puffin`) serves live profiling frames to `puffin_viewer`.
  - `ELG_SOFTWARE=1` forces software rendering (useful for testing fallback adapters).
  - `ELG_POPUP_WINDOWS=0` forces popovers, tooltips, and menus into the in-window floating layer.

## Deployment Notes

- **Desktop release builds:** Disable unused features (`default-features = false`, selecting only the `image-*` decoders you need and omitting `inspector` if desired).
- **Web deployment:** Run `cargo xtask web <example> --release` and deploy `target/web/<example>/` to any static host. The generated `_headers` and `Caddyfile` include Cross-Origin headers, compression, caching rules, and SPA fallback to `/index.html` for path-mode `Router` URLs.
