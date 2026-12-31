<h1 align="center">Elegance</h1>

<p align="center">
  <strong>Declarative, reactive, GPU-rendered UI for Rust, on desktop and the web.</strong>
</p>

<p align="center">
  <a href="https://github.com/EleganceUI/elegance/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/EleganceUI/elegance/actions/workflows/ci.yml/badge.svg"></a>
  <a href="docs/README.md"><img alt="Docs" src="https://img.shields.io/badge/docs-guide-blue.svg"></a>
  <a href="LICENSE"><img alt="License: MPL-2.0" src="https://img.shields.io/badge/license-MPL--2.0-blue.svg"></a>
</p>

<p align="center">
  <a href="docs/README.md">User Guide</a> ·
  <a href="docs/modifiers.md">Modifiers Reference</a> ·
  <a href="https://eleganceui.github.io/elegance-docs/demos/">Live Demos</a> ·
  <a href="#examples">Examples</a> ·
  <a href="#getting-started">Getting Started</a>
</p>

---

Elegance is a UI framework for building desktop and web applications in Rust. You write interfaces as declarative view trees with chained modifiers and fine-grained reactive state. When state changes, only the views that read it update.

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
                Button("Reset", move || count.set(0))
                    .style(BorderedButtonStyle)
                    .disabled(move || count.get() == 0)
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

## What's Included

- **Views, layouts & navigation:** `VStack`, `HStack`, `ZStack`, wrapping `HFlow`/`VFlow`, `Grid`/`VGrid`/`HGrid`, virtualized `LazyVStack`/`LazyHStack`, `ScrollView` with snap alignment, `GeometryReader`, `ViewThatFits`, split views with drag-to-close panes (`HSplitView`, `VSplitView`), URL-path `Router` & `Slot` (`#[derive(Route)]` with stacked layouts, layout resets, query parameters that controls bind to, guards, pages kept for Back, and desktop/web history sync), and dynamic multi-window management.
- **Built-in controls & styling:** `Button`, `Link` (including `Link::to` router links), `Toggle`, `Checkbox`, rich `Text` with links and views in it, `TextField`/`TextArea` (with `format` and `on_input_filter`), `Slider`, `RangeSlider`, `Stepper`, `NumberInput`, `Picker`, `ComboBox`, `ColorPicker`, `DatePicker`, `DateRangePicker`, `Progress`, `DisclosureGroup`, `TabView` and `TabBar` (tabs of any views, over state, a query parameter or routes), virtualized `Table`, custom-view `MenuItem`/`Submenu`, field-driven `.selection(...)` (`SelectionController`), and floating overlays (`Popover`, `Sheet`, `Alert`, `Tooltip`, `ContextMenu`). Concrete controls use inherent `.style(...)` builders; subtrees use `.control_style(...)` (`EnvironmentExt`), `Theme`, and design `Tokens`.
- **Fine-grained reactivity:** `State`, `Binding`, `Computed`, `Signal`, and `effect` use lightweight `Copy` handles with automatic dependency tracking, in-place reconciliation, and scoped cleanup (`.on_appear`, `.on_disappear`, `.on_change`, `.task`, `.id`).
- **GPU visuals, animation & media:** light/dark theming, gradients, vector shapes and strokes, continuous squircle corners, frosted-glass backdrop blur, shadows, color filters, blend modes, masks, spring and curve animations, transitions, `KeyframeAnimator`, `matched_geometry`, `TimelineView`/`PhaseAnimator`, 2D `Canvas`, animated GIF/WebP images, audio/video/camera, and zero-copy `wgpu` rendering via `eleganceui-wgpu` (`GpuImageView`).
- **Desktop, input & accessibility:** native menu bars, rich clipboard, file dialogs, OS file drops (`.on_drop`), in-app drag-and-drop (`.draggable`/`.drop_destination`), notifications, tray icons, badge/progress, deep links, focus scopes & traps, AccessKit (Windows/macOS/Linux) and Web ARIA accessibility with live regions (`LiveRegion`) and active-descendant support, RTL, dynamic text scaling, and reduced motion.
- **Testing & developer tools:** displayless headless testing (`elg-test` / `eleganceui::test` via the `test-utils` feature), live DevTools Inspector (`F12`), performance overlay (`F7`), and hot patching (`dx serve --hot-patch`).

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
                            .frame(width: .fill, alignment: .leading)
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
                    .style(BorderedButtonStyle)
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

Full example apps live in [`examples/`](examples), including `counter`, `counter-controls`, `todos`, `core-elements`, `router`, `multi-window`, `file-drop`, `effects`, `effects-gallery`, `animation`, `motion`, `grids`, `split-view`, `popover`, `task-board`, `command-palette`, `text`, `icons`, `desktop`, `media`, `hello`, `components`, `icon-strip`, `preview`, `hotpatch`, `wgpu-image`, and `wgpu-direct`.

## Getting Started

Add `eleganceui` to your `Cargo.toml`:

```toml
[dependencies]
eleganceui = { git = "https://github.com/EleganceUI/elegance", branch = "main" }
```

Or clone the repository and run any included example:

```sh
git clone https://github.com/EleganceUI/elegance
cd elegance

cargo run -p eleganceui-examples --example counter
cargo run -p eleganceui-examples --example todos
cargo run -p eleganceui-examples --example core-elements
cargo run -p eleganceui-examples --example multi-window
cargo run -p eleganceui-examples --example file-drop
cargo run -p eleganceui-examples --example effects-gallery
cargo run -p eleganceui-examples --example router
```

Build and serve your own Elegance app for WebAssembly from its project directory with [`cargo-elegance`](docs/getting-started.md#building-for-the-web):

```sh
cargo install --git https://github.com/EleganceUI/elegance cargo-elegance
cargo elegance web --serve
```

Inside this repository, `cargo xtask web counter --serve` builds any example through the same tool.

See [Getting Started](docs/getting-started.md) for Cargo feature flags (`inspector`, `image-formats`, `database`, `hotreload`, `webgl`, `test-utils`, `puffin`, `embedded-icons`, `dxc`, `patched-wgpu-hal`) and platform notes.

## Platforms

| Platform | Graphics |
| --- | --- |
| **Windows** | Direct3D 12 |
| **macOS** | Metal |
| **Linux** (X11 & Wayland) | Vulkan |
| **Web** (WebAssembly) | WebGPU, with WebGL fallback |

## Documentation & Contributing

- **User Guide:** [docs/README.md](docs/README.md) ([View Modifiers Reference](docs/modifiers.md), [Styling & Theming Contract](docs/styling-and-theming.md), [Testing & Production](docs/testing-and-production.md))
- **Rustdoc API Reference:** `cargo doc --workspace --no-deps --open`
- **Online Docs & Live Demos:** [eleganceui.github.io/elegance-docs](https://eleganceui.github.io/elegance-docs/)
- **Contributing:** Issues and pull requests are welcome. See [AGENTS.md](AGENTS.md) for build, test, and PR guidelines.
- **Agent Skills**: Install self-contained agent skills using `npx skills add eleganceui/elegance-docs`

## License

Elegance is licensed under the [Mozilla Public License 2.0](LICENSE).
