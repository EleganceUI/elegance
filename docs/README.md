# Elegance User Guide

Welcome to the Elegance documentation. Elegance is a declarative, reactive, GPU-rendered UI framework for Rust that runs the same application code on Windows, macOS, Linux, and the web.

## Guides

1. [Getting Started](getting-started.md): installation, toolchain setup, first app, desktop runs, web builds (`cargo elegance web`), hot patching, Cargo features, and platform notes.
2. [Core Model](core-model.md): the `elg!` DSL, `#[component]`, fine-grained reactivity (`State`, `Binding`, `Computed`, `effect`, `Scope`, `untrack`), `Prop`, `Environment`, and view identity/lifecycle (`.on_appear`, `.on_disappear`, `.on_change`, `.task`, `.id`).
3. [View Modifiers Reference](modifiers.md): how your components get modifiers, and every view modifier grouped by task (with its family and `elg!` usage), plus control `.style(...)` and `ShapeExt`.
4. [Layout & Navigation](layout-and-navigation.md): stacks, `HFlow`/`VFlow`, grids, lazy lists, `ScrollView`, responsive & geometry primitives, `HSplitView`/`VSplitView` (including drag-to-close panes), URL-path `Router` & `Slot` with links, tabs and kept pages, and multi-window apps.
5. [Controls & Styling](controls-and-styling.md): all built-in controls, custom view labels in `MenuItem`/`Submenu`, field-driven selection (`SelectionController`), `TabView` and custom tab bars (`TabBar`), `TextField`/`TextArea`, and floating overlays.
6. [Styling & Theming Contract](styling-and-theming.md): design tokens (`Tokens`, `TokenSet`), semantic `Theme`, `.control_style(...)`, and the full `*Style` / `*Configuration` trait matrix.
7. [Graphics, Animation & Media](graphics-and-animation.md): shapes, strokes, gradients, shadows, backdrop blur, blend modes, masks, `Canvas`, images & animated images, audio/video/camera, `eleganceui-wgpu`, transitions, keyframes, `matched_geometry`, and `TimelineView`.
8. [Input, Desktop & Accessibility](input-desktop-and-accessibility.md): pointer, keyboard, gestures, keymaps, in-app drag-and-drop, OS file drops, rich clipboard & desktop services, focus scopes/traps, live regions, RTL, dynamic type scale, reduced motion, and safe areas.
9. [Storage](storage.md): the id of an app, `storage::kv()` and `storage::session()`, errors, where each platform keeps the values, secrets, cookies, databases (`storage::database`), and `FakeStorage`.
10. [Testing & Production](testing-and-production.md): headless testing without a display (`elg-test` / `eleganceui::test`), error handling, close requests, Inspector (`F12`), Perf Overlay (`F7`), profiling, and deployment.
