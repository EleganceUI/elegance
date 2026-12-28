# Getting Started

## Prerequisites

- **Rust toolchain:** Rust `1.96` or newer (`edition = "2024"`).
- **Platform linkers / graphics:**
  - **Windows:** Direct3D 12 via `wgpu`. Uses `rust-lld`.
  - **macOS:** Metal via `wgpu`.
  - **Linux:** Vulkan via `wgpu` on X11 or Wayland (Debian/Ubuntu: `lld` for fast linking).
  - **Web:** `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`) and `wasm-bindgen-cli` matching `Cargo.lock`.

## Adding Elegance

Add `eleganceui` to your `Cargo.toml`:

```toml
[dependencies]
eleganceui = { git = "https://github.com/EleganceUI/elegance", branch = "main" }
```

## Your First App

Every app calls `App::new()...run()` on the main thread. The same code runs on desktop and the web:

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

## Running Examples

Clone the repository and run any example from `examples/`:

```sh
cargo run -p eleganceui-examples --example counter
cargo run -p eleganceui-examples --example todos
cargo run -p eleganceui-examples --example core-elements
cargo run -p eleganceui-examples --example multi-window
cargo run -p eleganceui-examples --example file-drop
cargo run -p eleganceui-examples --example effects-gallery
cargo run -p eleganceui-examples --example router
```

## Building for the Web

Every Elegance app builds for WebAssembly (WebGPU with WebGL fallback) from its own project directory using `cargo elegance web`:

```sh
# One-time setup
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo install --git https://github.com/EleganceUI/elegance cargo-elegance
```

Then, inside your app's project directory:

```sh
cargo elegance web --serve
```

In a project with a single binary target, `cargo elegance web` needs no target arguments. For workspaces or multi-target packages, pass `-p <package>`, `--bin <name>`, or `--example <name>`.

`cargo elegance web [--release] [--no-webgl] [--serve [PORT]]` passes the wasm stack size and size-optimised release profile to Cargo automatically, pulls bundled fonts and default colours from your `elg-ui` dependency, and writes a ready-to-deploy bundle under `target/web/<name>/` containing:

- `gpu/` (WebGPU wasm bundle) and `webgl/` (WebGL fallback unless `--no-webgl`)
- `index.html` (with the loader inlined), `manifest.json`, `_headers`, and `Caddyfile` (with SPA fallback routing for `Router`)
- `assets/` and `fonts/` fetched on demand (the Latin font metrics are bundled without outlines so layout runs immediately while full outlines download)

Customize the generated page in your app's `Cargo.toml` under `[package.metadata.web]` (everything has a sensible default, so a new app needs none of it):

```toml
[package.metadata.web]
title = "My App"
lang = "en"
icon = "branding/icon.svg"    # copied into the page root and linked as <link rel="icon">
assets = "public"             # folder copied recursively into the page output
base = "/"                    # needed when using path-mode Router URLs
background-light = "#F5F5F7"
background-dark = "#1C1C1E"
early-fonts = ["Inter"]
```

In a package with multiple binaries or examples (like this repository's `examples/Cargo.toml`), per-target overrides live under `[package.metadata.web.<name>]` and override any shared keys from `[package.metadata.web]`.

An app whose `Router` uses path URLs needs `base = "/"` (or the subpath it is served from), because the files of the page are named relative to it and a page opened at `/projects/2` would otherwise look for them under `/projects/`. `--serve` answers such routes with `index.html`, as the generated `Caddyfile` does; missing files under `gpu/`, `webgl/`, `fonts/`, or `assets/` return 404.

Inside a clone of this repository, `cargo xtask web [EXAMPLE] [--release] [--no-webgl] [--serve [PORT]]` calls the same `cargo-elegance` implementation for `examples/` (for example, `cargo xtask web router --serve`).

Check WebAssembly compilation of the workspace layers at any time with:

```sh
cargo xtask wasm-check
```

## Hot Patching

Elegance supports live function patching in debug builds using `dx serve --hot-patch`:

1. Enable the `hotreload` feature on `eleganceui`.
2. Pass your root view builder to `App::window_fn` (see `examples/hotpatch.rs` and `examples/preview/`).
3. Run:

```sh
dx serve --hot-patch --features hotreload --example hotpatch
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| `inspector` | Yes | Live DevTools inspector (`F12`). Turn off for smaller release builds. |
| `image-formats` | Yes | Enables JPEG, GIF, WebP, BMP, TIFF, and ICO decoding (PNG is always built). |
| `image-jpeg`, `image-gif`, `image-webp`, `image-bmp`, `image-tiff`, `image-ico` | Via `image-formats` | Individual image decoders for minimal builds with `default-features = false`. |
| `database` | No | `storage::database`: SQLite, which is compiled in and needs a C compiler, and IndexedDB on the web. See [Storage](storage.md#databases). |
| `hotreload` | No | Hot patching via `subsecond` (`dx serve --hot-patch`), debug builds only. |
| `puffin` | No | Streams profiling scopes to `puffin_viewer` when `ELG_PROFILE=puffin` is set. |
| `webgl` | No | WebGL fallback backend on `wasm32` when WebGPU is unavailable. |
| `embedded-icons` | No | Embeds built-in icon fonts into `wasm32` binaries instead of fetching them lazily. |
| `phosphor-extra` | No | Bundles the thin, light, and duotone Phosphor icon weights. |
| `dxc` | No | Links DXC on Windows for app-side wgpu shaders (requires Visual Studio C++ ATL). |
| `patched-wgpu-hal` | No | Opts into the repository's patched `wgpu-hal` (non-blocking Vulkan resize, `DXGI_SCALING_NONE`, DX12 shader cache persistence). |
| `test-utils` | No | Re-exports `elg-test` as `eleganceui::test` for displayless headless tests. |

## Platform Notes

- **Windows:** Native per-window menu bar, Direct3D 12 rendering, AccessKit UI Automation.
- **macOS:** Native screen menu bar (standard menus included unless `App::standard_menus(false)`), Metal rendering, AccessKit VoiceOver.
- **Linux (X11 & Wayland):** In-window menu bar, Vulkan rendering, AccessKit AT-SPI. Popups use native popup windows where supported (`xdg_popup` on Wayland, composited X11) and fall back to the in-window floating layer otherwise (`ELG_POPUP_WINDOWS=0` forces the in-window path).
- **Web (`wasm32`):** Browser History API sync for `Router`, DOM ARIA mirror with live regions, clipboard, file drops and the browser's picker of files and folders (`files::choose_files`, `files::choose_folders`), read with `eleganceui::files::read_file` and `read_folder`. Panics abort on WebAssembly (there is no unwinding).
