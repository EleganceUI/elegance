<h1 align="center">Elegance</h1>

<p align="center">
  <strong>Declarative, reactive, GPU-rendered UI for Rust, on desktop and the web.</strong>
</p>

<p align="center">
  <a href="https://github.com/EleganceUI/elegance/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/EleganceUI/elegance/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://eleganceui.github.io/elegance-docs/"><img alt="Docs" src="https://img.shields.io/badge/docs-online-blue.svg"></a>
  <a href="LICENSE"><img alt="License: MPL-2.0" src="https://img.shields.io/badge/license-MPL--2.0-blue.svg"></a>
</p>

<p align="center">
  <a href="https://eleganceui.github.io/elegance-docs/">Documentation</a> ·
  <a href="https://eleganceui.github.io/elegance-docs/demos/">Live Demos</a> ·
  <a href="#examples">Examples</a> ·
  <a href="#getting-started">Getting Started</a>
</p>

---

Elegance is a UI framework for building desktop and web applications in Rust. You write interfaces as declarative view trees with chained modifiers and reactive state. When state changes, only the views that read it update.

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
    App::new()
        .window(WindowDesc::new("Counter").size(360, 280), Counter)
        .run()
}
```

> [!NOTE]
> Elegance is in early development (`0.x`). APIs may change between releases.

## What's Included

- **Views & layouts:** `VStack`, `HStack`, `ZStack`, wrapping `HFlow`/`VFlow`, grids, lazy scrolling lists, split views, and custom layouts, written with the `elg!` macro or plain Rust.
- **Built-in controls & overlays:** buttons, toggles, checkboxes, text fields, sliders, range sliders, steppers, pickers, combo boxes, color pickers, tabs, disclosure groups, virtualized tables, popovers, sheets, alerts, tooltips, and context menus.
- **Fine-grained reactivity:** `State`, `Binding`, `Computed`, and `effect` use lightweight `Copy` handles with automatic dependency tracking and scoped cleanup.
- **GPU visuals & animation:** light and dark theming, gradients, vector shapes, frosted-glass backdrop blur, shadows, blend modes, masks, spring and curve animations, transitions, a 2D `Canvas`, and direct `wgpu` rendering via `GpuImageView`.
- **Rich text & icons:** bundled Inter, JetBrains Mono, and Phosphor icon sets with variable fonts, OpenType shaping, and color emoji.
- **Desktop & media:** native menu bars, file dialogs, notifications, tray icons, badge/progress indicators, screen-reader accessibility, local/remote images, audio, video, and camera feeds.
- **Developer tools:** built-in live Inspector (`F12`), performance overlay (`F7`), and hot patching.

## Examples

### Reactive Lists & Transitions

```rust
use eleganceui::prelude::*;

#[component]
fn TaskList() -> impl IntoView {
    let items = State::new(vec!["Read the docs".to_string(), "Build an app".to_string()]);
    let draft = State::new(String::new());
    let remaining = items.map(Vec::len);

    let add = move || {
        if draft.read().is_empty() {
            return;
        }
        with_animation(Animation::smooth(0.3), || {
            items.write().push(draft.get());
        });
        draft.set(String::new());
    };

    elg! {
        VStack(alignment: .leading, spacing: 12) {
            Text("Tasks").font(.large_title)
            HStack(spacing: 8) {
                TextField("New task...", draft, on_submit: add)
                Button("Add", add).disabled(draft.map(String::is_empty))
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(items, id: |item| item.clone()) { item in
                        Text(item)
                            .padding(horizontal: 12, vertical: 8)
                            .frame(max_width: .infinity, alignment: .leading)
                            .background_in(.surface, RoundedRectangle(8))
                            .transition(Transition::opacity())
                    }
                }
            }
            Text("{remaining} tasks").font(.caption).foreground_style(.secondary)
        }
        .padding(24)
    }
}
```

### Controls & Popovers

```rust
use eleganceui::prelude::*;

#[component]
fn SettingsCard() -> impl IntoView {
    let notifications = State::new(true);
    let copies = State::new(2i32);
    let show_info = State::new(false);

    elg! {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Preferences").font(.headline)
                Spacer()
                Button("About", move || show_info.set(true))
                    .popover(show_info, || elg! {
                        Text("Settings save automatically.").padding(12)
                    })
            }
            Toggle("Enable notifications", notifications)
            Stepper("Copies", copies).min(1).max(10).step(1)
            Text("Printing {copies} copies").font(.caption).foreground_style(.secondary)
        }
        .padding(20)
        .background_in(.surface, RoundedRectangle(12))
    }
}
```

More full apps live in [`examples/`](examples), including `counter`, `todos`, `core-elements`, `effects-gallery`, `grids`, `split-view`, `popover`, `desktop`, and `wgpu-direct`.

## Getting Started

Elegance is not published on crates.io yet. Add it to your `Cargo.toml` directly from Git:

```toml
[dependencies]
eleganceui = { git = "https://github.com/EleganceUI/elegance", branch = "main" }
```

Or clone the repository and run any of the included examples:

```sh
git clone https://github.com/EleganceUI/elegance
cd elegance

cargo run -p eleganceui-examples --example counter
cargo run -p eleganceui-examples --example todos
cargo run -p eleganceui-examples --example core-elements
cargo run -p eleganceui-examples --example effects-gallery
```

You can also try the examples compiled to WebAssembly in the [Live Demos](https://eleganceui.github.io/elegance-docs/demos/) gallery or serve one locally with `cargo xtask web counter --serve`.

## Platforms

| Platform | Graphics |
| --- | --- |
| **Windows** | Direct3D 12 |
| **macOS** | Metal |
| **Linux** (X11 & Wayland) | Vulkan |
| **Web** (WebAssembly) | WebGPU, with WebGL fallback |

## Documentation & Contributing

- **Guides, API reference, and live demos:** [eleganceui.github.io/elegance-docs](https://eleganceui.github.io/elegance-docs/)
- **Contributing:** Issues and pull requests are welcome. See [AGENTS.md](AGENTS.md) for local build, test, and PR guidelines.

## License

Elegance is licensed under the [Mozilla Public License 2.0](LICENSE).
