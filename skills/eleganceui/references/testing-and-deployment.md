# Headless Testing, Cargo Features, Tooling & Deployment

## Headless Testing (`elg-test` / `eleganceui::test`)

Test views, input, accessibility, timers, and desktop services without a display server or GPU by enabling `test-utils` in `[dev-dependencies]`:

```toml
[dev-dependencies]
eleganceui = { git = "https://github.com/EleganceUI/elegance", branch = "main", features = ["test-utils"] }
```

### Component Unit Test Example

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

### Testing Primitives

- **`TestWindow` & `TestWindowOptions`:** Mount views at any logical size/scale; advance time via `TestClock` (`advance`, `set_time`); pump frames (`step`, `settle`); inject pointer/scroll/key/text events; query via `text_labels`, `find_by_label`, `find_by_role`, `focused_node`, `accessibility_tree`; trigger actions via `press_by_label`, `click_by_label`, `focus_by_label`, `set_value_by_label`.
- **`FakeClipboard` & `FakeDesktop`:** In-memory doubles for clipboard, file dialogs, notifications, tray, and URLs.
- **`AppHarness` & `FakePlatform`:** Full multi-window `App` lifecycle testing (menus, close requests, errors, deep links). Because `AppHarness::app` is an `elg_app::App` taking `elg_app::ViewContent::new(view.into_view())`, add `elg-app` to `[dev-dependencies]`.
- **Offscreen pixel checks:** `TestWindow::render_pixels` renders via `wgpu` when `have_gpu()` is true; tests that omit `render_pixels` need no GPU or display.

## Error Handling & Close Requests

- **`App::on_error`:** Desktop builds (`panic = "unwind"`) catch app-code panics at view/callback/effect/layout/style boundaries and pass them to `App::on_error` (`ErrorAction::Resume` or `ErrorAction::Quit`). On WebAssembly, panics log and abort.
- **`App::on_close_request`:** Intercepts window close requests and returns `CloseAnswer::Proceed` or `CloseAnswer::Stay` (retain `CloseRequest` and call `request.proceed()` later, e.g., after an unsaved-changes confirmation).

## Cargo Features

| Feature | Default | Purpose |
| --- | --- | --- |
| `inspector` | Yes | Live DevTools Inspector (`F12`). Disable for leaner release builds. |
| `image-formats` | Yes | Enables JPEG, GIF, WebP, BMP, TIFF, ICO decoders (PNG is always enabled). |
| `image-jpeg`, `image-gif`, `image-webp`, `image-bmp`, `image-tiff`, `image-ico` | Via `image-formats` | Granular decoders when using `default-features = false`. |
| `hotreload` | No | Live function patching via `subsecond` (`dx serve --hot-patch`, debug only; use `App::window_fn`). |
| `puffin` | No | Streams profiling scopes to `puffin_viewer` when `ELG_PROFILE=puffin`. |
| `webgl` | No | WebGL fallback backend on `wasm32` when WebGPU is unavailable. |
| `embedded-icons` | No | Embeds built-in icon fonts into `wasm32` binaries instead of lazy-fetching. |
| `phosphor-extra` | No | Bundles thin, light, and duotone Phosphor icon weights. |
| `dxc` | No | Links DXC on Windows for app-side wgpu shaders (requires VS C++ ATL). |
| `patched-wgpu-hal` | No | Uses Elegance's patched `wgpu-hal` (non-blocking Vulkan resize, `DXGI_SCALING_NONE`). |
| `test-utils` | No | Re-exports `elg-test` as `eleganceui::test`. |

## Runtime Debug & Profiling Switches

- `F12`: Live DevTools Inspector (requires `inspector` feature).
- `F7` / `Ctrl+F12` or `ELG_PERF_OVERLAY=1`: Performance overlay (frame times, 1% lows, stage costs).
- `ELG_PROFILE=1` / `ELG_PROFILE=puffin`: Per-thread zone timings to stderr or `puffin_viewer`.
- `ELG_GPU_SOFTWARE=1`: Prefer software adapter over hardware GPU.
- `ELG_POPUP_WINDOWS=0`: Force popovers, tooltips, and menus into the in-window floating layer.

## Desktop & Web Deployment

- **Desktop release:** Disable unused features (`default-features = false`, picking only required `image-*` decoders and omitting `inspector` if unwanted).
- **Web (`wasm32-unknown-unknown`):**
  - Requires `rustup target add wasm32-unknown-unknown` and `wasm-bindgen-cli` matching `Cargo.lock`.
  - In workspace builds: `cargo xtask web <example> [--release] [--no-webgl] [--serve [PORT]]` outputs `target/web/<example>/` (`gpu/`, `webgl/`, `index.html`, `manifest.json`, `_headers`, `Caddyfile`, `assets/`, `fonts/`).
  - For path-mode `Router` apps on the web, set `base = "/"` (or your subpath) under `[package.metadata.web.<app>]` and ensure your static host rewrites unmatched paths to `/index.html` (or use `.hash_mode()`).

## Upstream Documentation

- [Testing & Production](https://github.com/EleganceUI/elegance/blob/main/docs/testing-and-production.md)
- [Getting Started (Web & Cargo Features)](https://github.com/EleganceUI/elegance/blob/main/docs/getting-started.md)
- Examples: [hotpatch.rs](https://github.com/EleganceUI/elegance/blob/main/examples/hotpatch.rs)
