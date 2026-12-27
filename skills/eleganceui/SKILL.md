---
name: eleganceui
description: Build, style, navigate, and test cross-platform Rust desktop and WebAssembly UI applications with the Elegance framework (`eleganceui`). Use when creating or editing Rust code that uses `eleganceui`, the `elg!` macro, `#[component]`, `#[derive(Route)]`, `State`/`Binding`/`Computed` reactivity, `ControlStyleExt`, `Tokens`/`Theme`, `eleganceui-wgpu`, or headless `elg-test` (`TestWindow`, `AppHarness`) tests—even if the user only mentions "Elegance UI" or "Rust native UI with elg!". Do NOT use for other Rust UI frameworks (egui, iced, gpui, dioxus, leptos, slint) or for modifying Elegance's internal workspace crates.
license: MPL-2.0
metadata:
  author: EleganceUI
  version: "1.0"
---

# Elegance UI (`eleganceui`)

Elegance is a declarative, fine-grained reactive, GPU-rendered UI framework for Rust (`edition = "2024"`, Rust `1.96+`) targeting Windows (DX12), macOS (Metal), Linux (Vulkan), and WebAssembly (WebGPU with WebGL fallback). The same application code runs on desktop and the web.

## Quickstart & Project Setup

Add `eleganceui` to `Cargo.toml`:

```toml
[dependencies]
eleganceui = { git = "https://github.com/EleganceUI/elegance", branch = "main" }

[dev-dependencies]
eleganceui = { git = "https://github.com/EleganceUI/elegance", branch = "main", features = ["test-utils"] }
```

Minimal application (`App::run()` must be called on the main thread):

```rust
use std::process::ExitCode;
use eleganceui::prelude::*;

#[component]
fn Counter() -> impl IntoView {
    let mut count = State::new(0);

    elg! {
        VStack(spacing: 16) {
            Text("{count}").font(.large_title)
            HStack(spacing: 8) {
                Button("−", move || count -= 1)
                Button("Reset", move || count.set(0))
                    .style(BorderedButtonStyle)
                    .disabled(move || count.get() == 0)
                Button("+", move || count += 1)
            }
        }
        .padding(24)
    }
}

fn main() -> Result<ExitCode, Error> {
    App::new()
        .window(WindowDesc::new("Counter").size(360, 280), Counter)
        .run()
}
```

## Core Mental Model

1. **Import `eleganceui::prelude::*;` first.** All core views, controls, reactive primitives, modifier extension traits, styles, and macros are re-exported there.
2. **Write views with `elg!` and `#[component]`.** `elg!` expands at compile time into standard Rust builders and typed leading-dot shorthands (`.leading`, `.large_title`, `.surface`, `.infinity`). `#[component]` runs its body once per mount and compares props on parent updates so unchanged subtrees skip rebuilding.
3. **Treat reactive handles as `Copy`.** `State<T>`, `Binding<T>`, `Computed<T>`, and `Signal<T>` are lightweight `Copy` handles into the reactive arena. Read with `.get()` (tracked clone), `.read()` (tracked borrow), `.peek()` (untracked clone), or `.with(|v| ...)`. Write with `.set(v)`, `.write()`, `.update(|v| ...)`, `+=`/`-=`, or `.toggle()` on `State<bool>`.
4. **Separate per-control `.style(...)` from subtree `.control_style(...)`.** Call the inherent `.style(...)` builder directly on a concrete control (`Button`, `TextField`, `Slider`, etc.) for compile-time-checked styling. Apply `.control_style(...)` (`ControlStyleExt`) on a parent container to style all matching controls in a subtree.
5. **Pass reactive values directly to props.** Any modifier or view parameter taking `impl IntoProp<T>` accepts a static value, `State<T>`, `Computed<T>`, `Signal<T>`, `Binding<T>`, a closure `move || -> T`, or `Prop::from_environment(|env| -> T)`.

## Standard Implementation Workflow

1. **Inspect existing setup:** Check `Cargo.toml` for `edition = "2024"`, `eleganceui` features, and whether `test-utils` is enabled in `[dev-dependencies]`.
2. **Model state & components:** Keep local component state in `State::new(...)`, derive read-only values with `state.map(...)` or `Computed::new(...)`, pass two-way state to controls as `State` or `Binding<T>`, and share cross-tree state via `EnvironmentKey` + `.environment::<K>(...)`.
3. **Compose the view tree:** Use `elg!` with `VStack`, `HStack`, `ZStack`, `ScrollView`, `LazyVStack`, `ForEach(items, id: |x| x.id) { item in ... }`, `if`, and `match`.
4. **Style via tokens, theme, and control styles:** Prefer semantic colors (`.surface`, `.surface_raised`, `.secondary`, `.accent`) and `Theme` / `Tokens` over hardcoded colors so light and dark modes work automatically.
5. **Verify headlessly before finishing:** Write or update a `TestWindow` test (no display or GPU required) and run `cargo test` and `cargo clippy --all-targets -- -D warnings`.

## Common Pitfalls & Gotchas

- **Do NOT call `.clone()` on reactive handles:** `State`, `Binding`, `Computed`, and `Signal` are `Copy`. Calling `.clone()` is unnecessary noise and obscures ownership.
- **Do NOT call `App::run()` off the main thread:** `winit` requires the main thread; calling `App::run()` on a worker thread returns `Error::Usage`.
- **Do NOT confuse `Image(arg)` argument types:** Inside `elg!`, `Image` dispatches strictly on Rust type via `IntoImage`:
  - `&str` / `String` → icon lookup (`Image("trash")`, `Image::system("phosphor.house")`), **not** a file path.
  - `asset!("images/logo.png")` (`ImageSource`) → compile-time embedded image.
  - `&Path` / `PathBuf` (`Image::file(...)`) → filesystem image.
  - `Arc<[u8]>` / `Vec<u8>` → in-memory decoded bytes.
  - Remote HTTP/HTTPS URLs → use `async_image` / `async_image_with`, not `Image`.
- **Do NOT read OS-dropped files with `std::fs::read`:** Use `eleganceui::desktop::read_file(&path)` inside `.on_drop` handlers so the same code works on desktop and WebAssembly.
- **Do NOT assume `make_body` re-runs on state changes:** Custom `*Style::make_body` runs once per mount. Always read `cfg.is_hovered()`, `cfg.is_pressed()`, etc. inside reactive closures or `Prop` expressions.
- **Do NOT omit `base = "/"` on web path-mode `Router` apps:** Without `base = "/"` in `[package.metadata.web.<app>]`, deep links like `/projects/2` resolve scripts and fonts relative to `/projects/` instead of the root.
- **Do NOT forget `elg-app` when using `AppHarness`:** `AppHarness::app` is an `elg_app::App` whose windows take `elg_app::ViewContent::new(view.into_view())`; add `elg-app` as a dev-dependency when using `AppHarness`.
- **Do NOT panic in WebAssembly code paths:** `wasm32` builds have no unwinding; panics abort immediately. Handle fallible operations explicitly.

## Reference Guides (Load On Demand)

Read only the reference file needed for the current task:

- **DSL syntax, macros, reactivity, `Prop`, `Environment`, lifecycle, `.task_id`, `.id`:** Read [references/core-and-reactivity.md](references/core-and-reactivity.md)
- **Layouts, `Grid`, `LazyVStack`, `ScrollView`, split views, `NavigationStack`, `#[derive(Route)]` URL `Router`/`Slot`, multi-window:** Read [references/layout-and-navigation.md](references/layout-and-navigation.md)
- **Built-in controls, `TextField`/`TextArea`, menus, `SelectionController`, overlays (`Popover`/`Sheet`/`Alert`/`Tooltip`), `Tokens`, `Theme`, and the full 24-trait `*Style` matrix:** Read [references/controls-and-styling.md](references/controls-and-styling.md)
- **Modifiers cheat sheet, vector shapes, `Canvas`, images/SVG/media, `eleganceui-wgpu`, animations/transitions/keyframes, input/keymaps, drag-and-drop, desktop services, focus, and accessibility:** Read [references/graphics-input-and-desktop.md](references/graphics-input-and-desktop.md)
- **Headless testing (`elg-test` / `TestWindow` / `FakeDesktop` / `AppHarness`), error/close handling, Cargo features, hot patching, profiling switches, and desktop/web deployment:** Read [references/testing-and-deployment.md](references/testing-and-deployment.md)

## Official Documentation

Use the bundled `references/` above first. When deeper API details or full runnable examples are needed, consult the upstream documentation:

- [Online Documentation llms.txt](https://eleganceui.github.io/elegance-docs/llms.txt)
- [User Guide Index](https://github.com/EleganceUI/elegance/blob/main/docs/README.md) ([Getting Started](https://github.com/EleganceUI/elegance/blob/main/docs/getting-started.md), [View Modifiers Reference](https://github.com/EleganceUI/elegance/blob/main/docs/modifiers.md))
- [Example Apps](https://github.com/EleganceUI/elegance/tree/main/examples) (`counter`, `todos`, `core-elements`, `router`, `split-view`, `command-palette`, `task-board`, `motion`, `wgpu-direct`)
- Local Rustdoc API reference: `cargo doc -p eleganceui --no-deps --open`

## Pre-Completion Checklist

- [ ] Imports use `eleganceui::prelude::*;` (no guessed internal `elg_*` paths unless `elg-app` is needed for `AppHarness`).
- [ ] All `ForEach` lists provide a stable `id: |item| ...` key.
- [ ] Control styles use inherent `.style(...)` on individual controls or `.control_style(...)` on subtrees.
- [ ] Interactive UI paths have a displayless `TestWindow` unit test under `#[cfg(test)]` (with `test-utils` feature).
- [ ] `cargo check` / `cargo test` and `cargo clippy --all-targets -- -D warnings` pass cleanly.
