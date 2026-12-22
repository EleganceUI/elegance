<h1 align="center">Elegance</h1>

<p align="center">
  <strong>Declarative, reactive UI for Rust, rendered on the GPU, on the desktop and in the browser.</strong>
</p>

<p align="center">
  <a href="https://github.com/EleganceUI/elegance-rewrite/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/EleganceUI/elegance-rewrite/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="License: MPL-2.0" src="https://img.shields.io/badge/license-MPL--2.0-blue.svg"></a>
  <img alt="Rust 1.96+" src="https://img.shields.io/badge/rust-1.96%2B-orange.svg">
</p>

<p align="center">
  <a href="#getting-started">Getting started</a> ·
  <a href="#building-from-source">Building</a> ·
  <a href="#repository-layout">Layout</a> ·
  <a href="AGENTS.md">Working on Elegance</a> ·
  <a href="#contributing">Contributing</a>
</p>

---

Elegance is a framework for building applications in Rust. You describe the interface as a tree of
views, style it with chained modifiers, and bind it to reactive state: when state changes, only the
views that read it update. Rendering goes through [wgpu](https://wgpu.rs), on Metal, Direct3D 12 and
Vulkan, and in a browser on WebGPU or WebGL.

This repository is the pure-Rust rewrite of the C++ framework of the same name. It is a Cargo
workspace with one crate for each layer, and its goal is feature parity with the original.

```rust
use eleganceui::prelude::*;

#[component]
fn Counter() -> impl IntoView {
    let mut count = State::new(0);

    elg! {
        VStack(spacing: 16) {
            Text("{count}").font(.large_title)
            HStack(spacing: 8) {
                Button("−", move || count -= 1)
                Button("+", move || count += 1)
            }
        }
        .padding(24)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(WindowDesc::new("Counter").size(360, 280), Counter);
    app.run()
}
```

An app is written once. `App::run()` starts it on every platform; in a page it goes to the element
`app`.

> [!NOTE]
> Elegance is in early development (0.x). The API can change between releases.

## Features

- **Declarative views.** Stacks, grids, lists, navigation and split views, popovers, tooltips,
  menus, text fields and more, composed as plain functions, in the `elg!` macro or in plain Rust.
- **Fine-grained reactivity.** `State`, `Binding`, `Computed` and `Signal` are `Copy` handles into
  an arena; a component's body runs once and only what reads a value reruns when it changes.
- **Styling and theming.** Light and dark themes that follow the system, design tokens, and
  custom styles.
- **Rendering.** Gradients, paths and shapes, a `Canvas`, blur, shadows, blend modes, and
  animated layout and transitions, all on the GPU.
- **Text in pure Rust.** `rustybuzz` shapes, `ttf-parser` reads fonts, and `fdsm` makes the
  distance fields of glyphs. Inter and JetBrains Mono are bundled, with colour emoji and variable
  fonts.
- **Media and desktop integration.** Images (local and remote), sound, cameras and video, file
  dialogs, notifications, a tray icon, and a native menu bar on macOS and Windows.
- **Accessibility.** Screen reader support through [AccessKit](https://accesskit.dev) on each
  system.
- **wgpu interop.** [`eleganceui-wgpu`](crates/eleganceui-wgpu) shows what your own wgpu code draws in
  a view, through memory that your device and the renderer share, without a copy through the CPU.
- **Hot patching.** `dx serve --hot-patch` swaps the code of a running app.
- **Tools built in.** An inspector (F12) and a performance overlay (F7).

## Platform support

| Platform | Graphics | Notes |
| --- | --- | --- |
| Windows | Direct3D 12 | Tested in CI |
| macOS | Metal | Tested in CI |
| Linux | Vulkan; X11 and Wayland | Tested in CI, in a virtual display |
| Web | WebGPU, with WebGL where there is none | Built with `cargo xtask web` |

## Getting started

Elegance is not on crates.io yet, so for now an app lives in a clone of this repository: clone it and add
your app to the workspace, or start from a package of [`examples/`](examples).

It builds on the `wgpu-hal` of crates.io. This repository also keeps a patched copy in `third_party/wgpu-hal` that
makes resizing a window smoother (a Vulkan window does not wait for the GPU at each size, a Direct3D 12 window shows
an image of another size unstretched) and keeps the renderer's compiled shaders on Windows. It is optional: build with
`cargo --config patches/wgpu-hal.toml` and the feature `patched-wgpu-hal`, or, in an app, add a `[patch.crates-io]`
entry for `wgpu-hal` with a `path` to that folder of a clone and turn the same feature on. See `AGENTS.md` for what it changes.

The [`examples/`](examples) package holds apps to start from, from the smallest (`counter`) to
`components`, `todos`, `split-view`, `popover`, `effects-gallery` and the wgpu ports `wgpu-image`
and `wgpu-direct`. Run one with:

```sh
cargo run -p eleganceui-examples --example counter
```

To see one in a browser:

```sh
cargo xtask web counter --serve
```

## Building from source

### Prerequisites

- Rust 1.96.0 (edition 2024), which `rust-toolchain.toml` pins; `rustup` installs it.
- **Linux:** the `lld` linker (`.cargo/config.toml` uses `ld.lld`) and the development packages of
  the windowing, audio and video crates; the list that CI installs is in
  [`ci.yml`](.github/workflows/ci.yml). `xvfb-run` runs the window tests without a display.
- **Windows:** the linker is `rust-lld`, which the toolchain ships. The optional `dxc` feature
  needs the "C++ ATL" component of Visual Studio 2022 17.11 or later.
- **Web:** `rustup target add wasm32-unknown-unknown`, and `wasm-bindgen`'s CLI at the version
  `Cargo.lock` has.

### Build and test

```sh
cargo build --workspace
cargo xtask ci
```

`cargo xtask ci` is the one gate: formatting, `clippy -D warnings`, every test, and the checks of
the generated files. The same command runs on Linux, macOS and Windows in
[GitHub Actions](.github/workflows/ci.yml).

Other tasks:

| Task | What it does |
| --- | --- |
| `cargo xtask web [EXAMPLE]` | Builds an example for the browser; `--serve` serves it |
| `cargo xtask wasm-check` | Checks that the layers of an app build for `wasm32-unknown-unknown` |
| `cargo xtask web-perf [EXAMPLE]` | Loads the page in headless Chromium and prints its timings |
| `cargo xtask design-tokens` | Regenerates the token table from `assets/tokens/` |
| `cargo xtask dx12-shaders` | On Windows, compiles the renderer's shaders into the program (the patched `wgpu-hal`) |

Some environment variables help while developing: `ELG_PROFILE=1` prints where each thread spends
its time, `ELG_PERF_OVERLAY=1` starts with the overlay on, and `ELG_GPU_REQUIRED=1` makes the GPU
tests fail instead of skip where there is no adapter. [AGENTS.md](AGENTS.md) lists the rest.

## Repository layout

The crates depend only on those above them in this table.

| Crate | What it holds |
| --- | --- |
| `elg-core` | Errors, logging, UI tasks, panic handling, which OS this is |
| `elg-geometry` | Points, rectangles, transforms, paths |
| `elg-reactive` | State, bindings, computed values, effects, scopes, timers |
| `elg-animation` | Frame clock, curves, springs, transactions |
| `elg-paint` | Colours, gradients, shape styles, filters |
| `elg-text` | Fonts, shaping, layout of text, glyph fields |
| `elg-render` | The display list, the wgpu renderer, the render thread |
| `elg-net` | HTTP fetching and its cache |
| `elg-media` | Sound, image decoding, and the feeds of video |
| `elg-platform` | Windows, input, and everything that is specific to a system |
| `elg-ui` | Elements, layout, events, focus, views, styles, accessibility |
| `elg-app` | The app, its windows and the run loop |

Beside them, [`eleganceui`](crates/eleganceui) is the facade that apps use,
[`eleganceui-macros`](crates/eleganceui-macros) holds `elg!` and the attributes,
[`eleganceui-wgpu`](crates/eleganceui-wgpu) shows your own wgpu rendering in a view, `examples/` holds the
sample apps, `xtask/` the build tasks, and `third_party/` the patched `wgpu-hal` that a build can opt into
(`patches/wgpu-hal.toml`).

## Design decisions

- Rust is the only public surface: there is no C API.
- Windowing is winit 0.30 and rendering is wgpu, pinned to `=31.0.1`.
- Text is pure Rust: no HarfBuzz, FreeType or msdfgen.
- Panics from app code are caught at the boundary and reported, so the build keeps `panic = "unwind"`.

[AGENTS.md](AGENTS.md) says how the code is built and how changes are checked in.

## Related repositories

| Repository | Description |
| --- | --- |
| [elegance](https://github.com/EleganceUI/elegance) | The C++ original, the reference for what Elegance does |
| [elegance-rs](https://github.com/EleganceUI/elegance-rs) | The older Rust bindings to it, whose `elg!` macro and ergonomics the API here follows |

## Contributing

Bug reports, feature requests and pull requests are welcome.

- **Bugs:** open an issue with a minimal reproduction, your platform, your Rust version, and the
  output.
- **Pull requests:** keep each to one logical change with the tests that show it. Run `cargo fmt`
  and `cargo clippy --workspace --all-targets -- -D warnings` before a commit, and `cargo xtask ci`
  before a push. Read [AGENTS.md](AGENTS.md) first.

## License

Elegance is licensed under the [Mozilla Public License 2.0](LICENSE). Dependencies are distributed
under their own licenses.
