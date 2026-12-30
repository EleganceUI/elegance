# Working on Elegance

Elegance is a declarative, reactive, GPU-rendered UI framework. These notes are for anyone,
human or AI, who changes it. Read them before the first change; they say what is settled,
how the code is built, and how work gets checked in.

## Where things are

- `cargo xtask ci` is the main check: formatting, `clippy -D warnings`, every test, and the checks of the
  generated files. Work goes in through pull requests, and `.github/workflows/ci.yml` runs it on Linux, macOS and
  Windows for each pull request and each push to `main`, and a fourth job runs `cargo xtask patched` on Linux (the build on
  the patched wgpu-hal, below); a change is done when those pass. Do not run `ci`, clippy or the
  test suites locally: the workflow does. Run `cargo fmt` before a commit, and build what you need to try the change.
- Window tests run in a virtual display on Linux (`xvfb-run`) and in the session of the runner elsewhere. The
  Windows job runs each test program one at a time (`test-threads` in its matrix entry): WARP, the software adapter
  there, crashes when several devices compile at once, which the renderer's tests do by making a device in each
  test thread. A runner has one adapter, so the workflow sets `ELG_ONE_ADAPTER=1` and `ci` skips its second run
  of the renderer and app tests on the software adapter.
- `App::run()` must be called on the process's main thread (winit requires it); off it the call returns a `Usage`
  error and does not panic. A test that runs an app is a program of its own (`harness = false`).
- `cargo xtask wasm-check` builds the layers an app is made of for `wasm32-unknown-unknown`. It is not in `ci`: run it
  (and `cargo clippy --target wasm32-unknown-unknown -p elg-platform -p elg-app -- -D warnings`) when a change could
  bring in what the web has not: a thread to wait on, `Instant`, a desktop-only library. The web build has no
  unwinding: a panic ends it.
- `cargo elegance web [-p PACKAGE] [--bin NAME | --example NAME] [--release] [--no-webgl] [--serve [PORT]]`
  (`crates/cargo-elegance`) builds any Elegance app for the browser into `<target>/web/<name>/`, reading fonts and
  default colours from the app's `elg-ui` dependency via `cargo metadata`, passing the wasm stack size and `web` size
  profile via Cargo `--config`, copying optional app `assets` and `icon` from `[package.metadata.web]` (or
  `[package.metadata.web.<target>]`), and checking that `cargo-elegance` matches the app's Elegance version and
  `wasm-bindgen` CLI matches `Cargo.lock`. `cargo xtask web [EXAMPLE] ...` and `cargo xtask web-perf` call the same
  implementation for `examples/`, and `cargo xtask web-external` tests a standalone app outside this workspace. An app
  is written once and `App::run()` starts it on every platform; no example is written for the web. The build writes
  `index.html` itself (`crates/cargo-elegance/src/web/page.rs`, `loader.js`; there is no template), `gpu/` (WebGPU)
  and `webgl/` (unless `--no-webgl`), `assets/` and `fonts/` that the page fetches, compressed copies, `manifest.json`,
  `_headers` and a `Caddyfile`. The page runs the loop a turn at a time (`SteppedRun`). Image decoders are features of
  `elg-media` (`image-jpeg`, `image-gif`, ...; PNG is always built): a crate takes `elg-media` without its defaults,
  and an example names the `eleganceui` features its page has (`features = [...]` in its
  `[package.metadata.web.<example>]`). `cargo xtask web-perf` loads the page on a slowed network and CPU and prints
  marks and zones (needs Node and a Chromium; its numbers compare one change with the next). The window follows the
  system's colour scheme (`Window::dark_mode`, `Event::DarkModeChanged`) and `WindowHandle::set_title` sets the tab's
  title. To try a change in a browser without a GUI, drive headless Chromium over its debugging port and take a
  screenshot.
- On Linux the build links with `ld.lld` (Debian package `lld`), on Windows with `rust-lld`, as `.cargo/config.toml`
  says; debug builds keep only line tables.
- Generated files, never edited by hand: `cargo xtask design-tokens` writes
  `crates/elg-ui/src/styles/tokens/default_tokens.rs` from `assets/tokens/`; change the JSON and run the task.

## The crates, from the bottom up

A crate depends only on those above it in this list; the dependency graph is the layering, so a
cycle or an upward dependency is a design error to fix, not to work around.

| Crate | What it holds |
|---|---|
| `elg-core` | errors, logging, UI tasks, app-code panic handling, which OS this is (`Os`) |
| `elg-geometry` | points, rectangles, transforms, paths |
| `elg-reactive` | state, bindings, computed values, effects, scopes, timers |
| `elg-animation` | frame clock, curves, springs, `Animated`, transactions |
| `elg-paint` | colours, gradients, shape styles, filters |
| `elg-text` | fonts, shaping, layout of text, glyph fields and the atlas |
| `elg-render` | `display`, the display list that a frame is drawn from; `gpu`, the wgpu renderer; and at its root the frame plans and the render thread |
| `elg-net` | HTTP fetching and the HTTP cache |
| `elg-media` | sound: decoding, mixing, players, streams, recording; the feeds that frames of video are pushed to |
| `elg-platform` | the platform: the interface of windows and input, `desktop` (file dialogs, notifications, badge and progress, tray icon, behind a `DesktopBackend`), `storage` (what an app saves, with secrets, cookies and databases, behind a `StorageBackend`), and with the `system` feature what talks to each system: `windowing` (winit), `desktop::native`, `storage::native` and `media` (cameras and video, behind `elg-media`'s `MediaBackend`) |
| `elg-ui` | elements, layout, events, focus, views, styles, accessibility |
| `elg-app` | the app, windows and the run loop |
| `elg-test` | headless testing helpers for views and apps without a display (`TestWindow`, `TestClock`, `FakeClipboard`, `FakeDesktop`, `FakeStorage`, `FakePlatform`, `AppHarness`, optional offscreen pixels); re-exported behind `eleganceui`'s `test-utils` feature |
| `eleganceui-wgpu` | a companion of the facade, above `eleganceui`: shows what an app draws with wgpu in a `GpuImageView`, through memory that the app's device and the renderer's share. A core that knows no graphics API, and a backend for each (Vulkan, Metal, DX12) that makes the shareable image and the payload that the importers of `elg-platform`'s `gpu_image` take |

`eleganceui-macros` depends on no crate of this workspace, so any crate may use its attributes: `elg-ui` marks its
builders with `#[crate::dot_helpers]`, which makes the typed helpers (`__elg_dot_<method>_<index>`) that `elg!` asks for
the type of a leading-dot argument, and the families of modifiers with `#[crate::modifier_family(add_layout)]`, which
makes them too (see "Modifiers" below). `crates/eleganceui-macros/tests/helper_coverage.rs` checks what they need.

Beside them, `eleganceui` is the facade that apps use, `eleganceui-macros` holds its macros, and `examples/` is a
package of apps (`counter`, `hotpatch`, and the ports of the examples repository, such as `wgpu-direct`) for the tests and the tools; nothing depends on it, which `dx` needs.
Hot reload is hot patching: an app built with the `hotreload` feature of `elg-app` is patched while it runs
by `dx serve --hot-patch` (`subsecond`), and there is no module that is loaded again.

Anything that is specific to an operating system lives in `elg-platform`, except `elg_core::Os`,
which says which system this is for the crates below the platform (menu words and shortcuts,
where files are kept), and the local date of `elg_core::Date::today`, which a clock of the tests stands in for and which has
one small function for each system in `elg-core`'s `date.rs`. Do not write `cfg!(target_os = ...)` or `#[cfg(windows)]` anywhere else.
The web is the one other case, and `target_arch = "wasm32"` is written only where the web differs and
nothing else can say so: in `elg-platform` (the `web` module and the seam of `system`), in the clock and log
seams of `elg-core` (and its check that unwinding is on, which the web has not), in `elg-net` (which has no
`ureq` there, and takes what the page fetched first), in the async start of the GPU context, in the source of the built-in icon fonts in `elg-ui`'s
`graphics/icons.rs` (embedded everywhere but the web, where they are fetched unless `embedded-icons` is on) and of the
extended Inter and JetBrains Mono in `text/bundled.rs` (fetched on the web, where the system has no fonts for them; the Latin fonts there are the ones without outlines), and in
`elg-app`, where `lib.rs` leaves out the modules of the desktop (`native`, `fonts`) and `web.rs` is the page's.
`eleganceui-wgpu`, the producer side of what `elg-platform`'s `gpu_image` imports, is the one other crate that names an operating
system, in one file: `backends/mod.rs` says which of its backends (one module for each graphics API) are built for which target,
and everything else in the crate follows the API of the adapter at run time. `elg-platform`'s `gpu_image/mod.rs` does the same for
the importers.

## Decisions that are settled

Do not reopen these in a change; if one is in the way, say so and ask.

- No C API. Rust is the only public surface.
- Windowing is winit 0.30, with small per-OS crates for menus, tray, notifications and dialogs.
  Accessibility goes through AccessKit's adapter of each system (`accesskit_macos`, `accesskit_windows`,
  `accesskit_unix`), which `elg-platform`'s `windowing/access_adapter` drives with the window and events of winit, so
  that no version of winit is asked for by them: `accesskit_winit` held winit at 0.30. Its winit is not the one of
  crates.io: the dependency is the package `eleganceui-winit` (`winit = { package = "eleganceui-winit", version = "0.30" }`
  in `elg-platform`; its library is still named `winit`), our fork of winit 0.30.13 at
  https://github.com/EleganceUI/elegance-winit, branch `elegance-0.30`: the published 0.30.13, unchanged in its first
  commit, and the changes on top, each a commit of its own (`git log` there), marked `(Elegance)` in the code. Today
  there are four: on Wayland a window can be an `xdg_popup` of another
  (`WindowAttributesExtWayland::with_popup`, moved with `WindowExtWayland::set_popup_rect`, and
  `ActiveEventLoopExtWayland::supports_popups` says whether the compositor has them), which 0.30 has no way to make; it
  follows the popups of winit 0.31. On Windows, `WindowExtWindows::is_in_size_move` says whether the window is in the
  modal loop of a move or a resize, which winit keeps and did not say. And on X11 a window takes part in the window
  manager's sync of a resize (`_NET_WM_SYNC_REQUEST` and its XSync counter, as winit 0.31 has it), except that the
  counter is set when the program says the size is drawn (`WindowExtX11::ack_sync_request`), not when the request
  comes. And on Wayland files that another program drags onto a window are told as on X11 (`HoveredFile`,
  `HoveredFileCancelled`, `DroppedFile`, with `CursorMoved` for where the drag is), through the `wl_data_device` of
  each seat (`wayland/seat/dnd.rs`), which 0.30 does not use. The crate's version is its own (0.30.13 is winit 0.30.13 and these changes); a change goes in the fork, is published as a
  new version of `eleganceui-winit`, and `Cargo.lock` takes it here. To take another winit 0.30, replay the changes on it in
  the fork, or drop those that it has itself.
- Text is pure Rust: `rustybuzz` shapes, `ttf-parser` reads fonts, and `fdsm` makes the
  multi-channel distance fields of glyphs. No HarfBuzz, FreeType or msdfgen.
- Every app bundles the Latin part of Inter (upright and italic) and JetBrains Mono (subsets of the variable fonts,
  `crates/elg-ui/assets/fonts/`): they are what text falls back to for a glyph or a font that is not there. Greek,
  Cyrillic and the rest are two more files that are not in the program, fetched on the web when a text first has such
  a character. On the web the program has the three Latin fonts without their outlines (`assets/fonts/metrics/`,
  made by `metrics.sh`: the character map, the advances and the shaping tables, so text is laid out as it will be) and
  the page fetches the complete files while the program loads (`register_described_without_outlines`,
  `provide_outlines`); a desktop has the complete fonts in the program. `Font::platform` is the default font, Inter
  on the web and the system's on a desktop; there is no `Font::system`.
- Rendering is wgpu, pinned to exactly `=31.0.1`: GPU image interop uses wgpu-hal hooks that semver
  does not cover. What is built is the wgpu-hal of crates.io, so that the crates build for an app that depends on them:
  a `[patch]` of this workspace does not reach an app, and no feature can switch one. `third_party/wgpu-hal` is a
  patched copy that a build can opt into: the published 31.0.1, unchanged in the first commit that has it, and the
  changes of this repository on top, each a commit of its own (`git log -- third_party/wgpu-hal`), marked `(Elegance)`
  in the code (`third_party` is excluded from the workspace, so it is not formatted, linted or tested as ours).
  `patches/wgpu-hal.toml` is that patch as a cargo config: `cargo --config patches/wgpu-hal.toml ...` builds on it
  (after the subcommand for `clippy`, which does not pass the option on to the cargo it runs), together with the feature
  `patched-wgpu-hal` of `eleganceui`, `elg-app`, `elg-render` or `elg-platform`; an app takes it with a `[patch.crates-io]`
  of `wgpu-hal` whose `path` is that folder of a clone of this repository (a `git` source was not tried), and the feature. The feature says that the patch is there:
  without the patch, the test `resize_smoke` of a build with the feature fails on Linux, and the Windows build does not
  compile. `cargo xtask ci` runs on the wgpu-hal of crates.io; `cargo xtask patched` runs what only the patched build
  can show (clippy with the feature, `resize_smoke`, and on Windows the tests of the compiled shaders): a job of CI runs
  it on Linux, and the Windows tests are left to a run of it on a Windows machine. A build with
  the patch changes the `wgpu-hal` entry of `Cargo.lock` (its source and checksum), and one without it changes it back, so
  a build with `--locked` and the patch fails. Today the patch has three changes: a swapchain that a surface replaces is
  retired and destroyed once the GPU is past it, as Dawn does, and the device is not waited for (`vkDeviceWaitIdle`
  took a refresh for every size of a window being resized); the DX12 swapchain of a window shows an image that is not
  the window's size at its own size (`DXGI_SCALING_NONE`), where it was stretched; and a DX12 device keeps the shaders
  it compiled for an app to save and give back to a device of a later run (`Device::stored_shaders`,
  `add_stored_shaders`), as wgpu keeps no pipeline cache there, each under all that its bytecode was made from, the
  compiler and whether it compiled for debugging included. What the feature changes in this code: only with it does
  the Windows importer call those two functions to persist compiled shaders between runs, and does the renderer make the
  surface of a DX12 window larger than its image. Without the patch a Vulkan window that is resized waits for the device
  at each size, a DX12 window that is resized shows an image that is stretched, and DX12 shaders are compiled on first
  use. The `dxc` feature of `eleganceui`
  compiles with DXC linked in (wgpu's `static-dxc`: the crate `mach-dxcompiler-rs`, which wgpu-hal names, downloads it as
  it is built, and it needs the "C++ ATL" component of Visual Studio 2022 17.11 or later, which is why it is not on by
  default). To take another wgpu, extract its wgpu-hal into `third_party/wgpu-hal` and make the changes again, or drop
  those that it has itself. Do not change what is in `third_party` for anything else without the maintainer's
  agreement.
- Databases (`elg-platform`'s `storage::database`) are SQLite on a desktop, through `rusqlite` with its `bundled`
  SQLite and never that of the system, and IndexedDB on the web, both behind the feature `database`: an app without it
  builds no C. Neither sorts values: `storage/database` makes keys and records into bytes whose order is that of the
  values, and a backend keeps rows of bytes, so the results are the same everywhere. `storage/database/checks.rs` is the
  one set of checks that every backend passes: the tests run it on SQLite and on `FakeStorage`, and the example
  `database-checks` in a browser (`cargo xtask web database-checks --serve`), which CI does not. A change to
  the bytes of a key or a record makes the databases that people have unreadable.
- HTTP is `ureq`, blocking, on worker threads; redirects, limits and the cache are done by `elg-net`.
- The build is `panic = "unwind"`. Panics from app code are caught at the boundary and reported, and
  that depends on unwinding.
- New dependencies and system packages need the maintainer's agreement. Say what is needed and why.

## How the view layer works

Most work happens in `elg-ui`. The things below are easy to break and are not obvious from one file.

- **Elements.** Elements live in an arena (`tree/mod.rs`) and are addressed by `ElementId`. An
  `ElementKind` gets taken out of its slot while one of its methods runs, so a method that needs the
  tree goes through the `Layout` or the `TreeRef` it is given. A view is lowered into elements by
  `ViewNode::lower`, inside the scope of its mount.
- **Layout does not mount.** Layout borrows the tree, so it cannot make or remove elements. An
  element that makes or ends children as it is laid out uses `request_sync` and `register_sync`; the
  tree runs the syncs after the pass and lays out again (`place_settled`).
- **Effects wait.** Effects are deferred while events are dispatched and while a layout runs.
  Removal of an element during dispatch is deferred too. End a `Scope` before removing the elements
  it made.
- **Two frames.** An element has the frame it was placed to be at (`target_of`) and the frame it is
  drawn at (`frame_of`), which differs while an animated layout runs. Paint and hit testing use the
  drawn frame; `arrange` is given the target. Code that saves bounds in `arrange` and uses them to
  paint or hit test is wrong while something moves.
- **Leaving elements.** What is going away in an animated change (`If`, `ForEach`, popups) stays
  under its parent as an exiting child: layouts skip it, painting draws it, and a registered sync
  removes it when its animation is over.
- **The menu bar.** `App::menu_bar` (`elg-ui`'s `MenuBar`) is the system's menu where it has one
  (`Platform::shows_menus`: macOS screen menu, per-window on Windows; `Event::MenuChosen` says what was chosen) and a
  bar at the top of the window elsewhere. On macOS the standard menus (`menus/standard.rs`) are added to;
  `App::standard_menus(false)` turns them off, and only then is an app with no menus left with none. An item the system
  does by itself (hiding, minimizing, full screen) is left to it where the app gives no action.
- **Floating content.** Popovers, tooltips and menus are windows of their own when the environment has a host of popups
  (`PopupHostKey`; `elg-app`'s `run/popups.rs`, `run/menus.rs`), and panels of the window's floating layer where it has
  none (X11 without a compositing manager, Wayland `xdg_wm_base` older than 3, `ELG_POPUP_WINDOWS=0`). Both paths must
  keep working. What makes a window a popup is `elg-platform`'s `windowing/popup_window` (on Wayland an `xdg_popup` of
  its parent, see winit above: the app gives its place in the parent's points, `Platform::set_popup_frame`; the
  compositor places it and `usable_area` is none; on macOS a window that never becomes key and is a child of its parent
  once shown, with winit's answer replaced; on Windows one owned by its parent that a click does not activate). Never ask
  winit whether a popup is maximized: on macOS it gives a window without a frame a title bar for a moment, which moved
  the popup and lost the release of a press in it. A popup's windows are its panel and 14 points of room around it. Dismissal only sets the binding false.
  A menu at the pointer keeps its place in what it was opened on (`floating/opened_at.rs`), and floating
  content closes when what it is for is scrolled out of sight (`FloatingDismiss::out_of_sight`).
  The side of its view that content is on is chosen as it opens and then kept (`FloatingSide`, in both paths): as the
  view moves or the content grows it stops at the edge of the area. Only `FloatingOverflow::Flip` lets it change.
  A popup is never given the keyboard: the app routes keys and text to the deepest popup. A popup that a press outside
  closes is modal: the pointer in the app's other windows is not delivered to what is under it (that it left a window
  is), and a press there closes it. Content for a popup is made in `EnvironmentValues::for_popup()`.
- **Pages of a router.** The URL is the one source of navigation (`router/`); tabs, links and split views only read and
  set it. A `Slot` keeps the pages that Back returns to under it as covered children (`router/slot`): they are mounted
  and keep their state, and are not laid out, drawn, focused or in the accessibility tree. What a covered page reads of its
  `Navigator` stays as it was when it was covered, so its effects do not run on each navigation, and its guards are not
  asked. The router and its slots follow the URL in priority effects (`start_effect`), so a page that is left is covered
  before the effects in it run. A page that comes back must be at rest (`transition_to_rest`), since the transition that took it out ended elsewhere.
- **Updating in place.** A row of a list whose item changed is kept where the view it makes now is the same as the
  one it made (`ViewNode::same_as`), and else updated in place (`ViewNode::update`, `View::update`): a component runs
  its body again, and `State::new` gives back the states it made, known by where in the source they are made
  (`elg-reactive`'s `KeptStates`, so a state made in an `if` takes no other's place); a view gives the properties
  it bound by name (`LowerContext::bind_as`) the new props (`rebind`); and a child that cannot be updated is made
  again alone, in a scope that its element owns. What else a body makes is made again on each run, in a scope that
  ends when the next run's view is shown. A view that does not implement `update` is made again, which is always
  right; one that does must keep in step with what its `lower` binds. The kinds that do not yet are marked
  `TODO(update)`, with what their update would do.
- **Modifiers.** They are in ten families in `ext/` (`LayoutExt`, `StyleExt`, ...), each a trait whose modifiers are all
  made of one method (`add_layout`), and in `Placement`, what a view says to the one it is in. A component has the
  families it derives, and `Placement` always; the views of the framework have all of them, through `BasicView`. A new
  modifier is a method of a family, made of its `add_` method, with the types of its signature in `ext::types` and its
  name in `crates/eleganceui/tests/single_modifiers.rs`; a new view needs `impl BasicView` beside its `impl IntoView`;
  and a new family needs its derive and a place in `__private::traits` of the facade. `helper_coverage` fails where one
  is missing. A component is not a `BasicView`, and keeps its own type after a modifier (`Modified`, `Placed`), so do
  not turn it into a `View` in a modifier's return type.
- **Props and tracking.** A `Prop` read inside an effect or a computed value is tracked. Read what
  must not subscribe with `untrack` or `peek`. The body of a style is made once.
- **Reactive state.** `State`, `Computed`, `Binding` and `Signal` are `Copy` handles into an arena and live
  as long as the `Scope` that was current when they were made; do not `.clone()` them. A stale handle errors
  when read and ignores writes. State that views share but none owns (a cached image, a window's own flags)
  is made with `without_scope` and ended with `dispose` in a `Drop`. App actions are `FnMut` and go through
  `events/callback.rs`, which skips a call made while the action runs.
- **Accessibility.** Elements describe themselves with `accessibility`; settings from the
  `accessibility_*` modifiers travel down to the element they describe. Controls that take presses
  are lowered with `lower_control_with` and get the button role and click action.

## Style of the code

- Space the code by its steps. A blank line separates one phase of a function from the next, and in a
  test the setup, the action and the check. Keep functions short and give long ones named helpers.
  Prefer a few clear `let` bindings to one long chain; one statement to a line.
- A module that has child modules is a folder with a `mod.rs`: `foo/mod.rs` and `foo/bar.rs`, never `foo.rs` beside
  a `foo/` folder. Clippy enforces it (`self_named_module_files`).
- Fields of a struct and variants of an enum stay together, with no blank lines between them in a
  small one.
- Comment what the name and type do not say: a unit, a coordinate space, an invariant, why something
  exists, or a step that is not obvious. A field called `width` needs no comment.
- `clippy -D warnings` is part of CI. Factor a complex type into an alias; do not silence the lint.
- Library code does not panic on bad input from apps or from the outside world. Untrusted input
  (files, network, the clipboard, screen reader requests) is limited and checked.
- Write documentation so that it stays true: describe what the code does, not what it did in an
  earlier version.

## Tests

- Test the behaviour a person or an app sees, in the crate that owns it. Name a test for what it
  shows, in a sentence.
- GPU tests skip when there is no adapter; set `ELG_GPU_REQUIRED=1` to make that a failure. Real window tests (one
  program each, which `elg_platform::system_has_display()` lets run) are described under "Windows, resizing and frames".
- Some state is shared between tests. The UI task queue is global to the process, so a test that waits for pixels or a
  fetch takes the mutex of its file. Frame time and the reactive runtime belong to the thread; a test that moves the
  clock puts it back (`set_frame_time(0.0)` at its end).
- Drive the window the way the app does. In `elg-ui` tests, call `window.frame()` between pointer events when effects
  must run, and put an animated layout under `LayoutAnimationScope` as the run loop does.
- A test that cannot fail is not a test. When you add one for a bug, check that it fails without the fix.

### Running the app: switches

The perf overlay (F7 or Ctrl+F12) and these variables are for finding where time goes; the files named hold the details.

- `ELG_PERF_OVERLAY=1` shows the overlay from the start (`elg-app/src/perf_overlay/`): frame times, lows, stage costs
  (UI build, render submit and present, GPU time where there are timestamps), CPU, memory and the adapter.
- `ELG_PROFILE=1` prints, each second and for each thread, how often the zones (`elg_zone!`) ran, for how long and the
  longest; zones whose name begins with `count: ` are counters. It tells the UI thread from the render thread.
- `ELG_FRAME_CLOCK=legacy` turns the window's frame clock off (`elg-app`'s `run/gate.rs`). By default a window builds
  one frame for each tick of its display (Wayland: the compositor's frame callbacks; macOS CVDisplayLink; Windows
  `DwmFlush`; X11 Present, with 60 Hz where the server's refreshes are fake; an X server without Present has none and
  the app paces the window). A frame that shows nothing, or one of a window that is not shown, waits for no tick, and a
  tick that does not come is waited for a tenth of a second. See `elg-platform`'s `windowing/display_clock`.
- `ELG_FRAME_LATENCY=1|2|3` is how many frames the swapchain may hold ahead (default 2). `ELG_RESIZE_PACE=start` counts
  the wait after a frame of a new size from its start (`RESIZE_PACE` in `elg-render/src/thread.rs`).
- `ELG_GPU_CHECKPOINTS=1` waits for the GPU after each submit and reports a lost device; `ELG_SWAPCHAIN_RETIRE=0` makes
  a replaced Vulkan swapchain wait for the device to go idle, as wgpu-hal did before our patch (it has an effect only in the
  patched build: the wgpu-hal of crates.io always waits).
- `ELG_GLYPH_CACHE=<folder>|off` and `ELG_PIPELINE_CACHE=<folder>|off` (with `ELG_PIPELINE_CACHE_LIMIT`, 32 MiB) move or
  turn off the disk caches of glyph fields and compiled pipelines. Tests that run an app write to the default folders.
- One glyph atlas serves every window of the render thread (`elg-render`'s `SharedAtlas`; a window's renderer is a
  `Member`). A change to it must keep that: a notice for one window is not taken or forgotten when another looks at it.

### Windows, resizing and frames

How a window is shown is subtle and each system differs; read the code named before changing it.

- A window is never seen without its content: it is drawn while hidden and shown once its first frame is in what the
  window system shows; one that closes is hidden before the render thread lets go of its surface (`take_down` in
  `elg-app`'s `run/render_thread.rs`). X11 keeps nothing of an unmapped window, so `Window::show_unseen`
  (`windowing/cloak`) maps it see-through first. `Window::set_background` tells the system the window's colour. On
  Windows the first frame is held by the render thread (`Window::hands_first_frame_over`) and copied into the window
  as it is shown (Windows showed new and closing windows white without that). winit makes every window of one class and
  the last window's brush wins, so a see-through window has a class of its own.
- A window that the person resizes is shown in step with its size (`Window::frames_in_step`: AppKit's live resize on
  macOS, the modal loop on Windows, `windowing/live_resize`): the platform asks for the frame of each new size inside
  its handling of the change (`Host::frame_in_step`) and it is drawn and shown before that handling ends.
  Where the window system takes the image only from the window's thread (`Window::hands_frames_over`: macOS, Windows)
  the render thread holds the image (`WindowFrame::hand_over`, `HeldImage`) for that thread to present, and a draw it
  makes on its own (`redraw_unasked`) leaves the window alone meanwhile. An image of a DX12 or Vulkan swapchain must
  be presented once it is taken, or the swapchain does not get it back. On macOS the Metal layer presents in AppKit's
  transaction (`presentsWithTransaction`) while a resize lasts, and an image presented by a turn outside it is committed
  at once (`Platform::commit_shown`).
- Windows: DX12 swapchains are of the flip model and give no tie to the window's size, so images are shown in a
  DirectComposition visual (`windowing/composition`); in the modal loop each frame is drawn in step into a texture
  shared with Direct3D 11 (`StepTarget`) and copied into a copy-model swapchain; the first image presented through wgpu after the loop puts the visual back. See-through windows and popups are
  shown in a visual too and have a window class of their own. With the patched wgpu-hal the swapchain is made larger
  than the image in steps of 256 pixels, since each change of it waits for the GPU (without it the swapchain is the image's
  size: it would be stretched to the window). The renderer prefers DX12 over Vulkan there (`adapter_rank` in
  `elg-render`'s `gpu/context.rs`). The program's loop does not turn inside the modal loop, so the platform runs its
  turns there as events come.
- An image that is not the window's size is shown at its own size from the top left, never stretched
  (`contentsGravity` on macOS, `DXGI_SCALING_NONE` on Windows, with the patched wgpu-hal). After a frame is shown the platform waits for a refresh
  (`DisplayClock::pace_change`) so a drag gives one size per refresh, and a turn builds no frame of its own between
  them (`IN_STEP_QUIET`). On X11 a window takes part in the window manager's resize sync, answered once the frame is
  shown or at the end of the turn.
- Tests cover real windows under `xvfb-run` (scales 1 and 1.5) with Elegance's own synthetic input
  (`windowing::synthetic`: XTest, `SendInput`, Quartz); `ELG_INPUT_REQUIRED=1` makes a test that cannot make input fail,
  and a Wayland session takes none. Popups are windows of their own on X11 only with a compositing manager, so the
  tests set `ELG_POPUP_WINDOWS=1` (or `0` for panels). `menu_smoke` and `tooltip_smoke` look at the program's own
  windows on macOS and Windows (`ScreenView`).

## Commits and pull requests

- One logical change in a commit, with the tests that show it. A commit builds and is clippy-clean.
- Size is a recommendation: about 1000 changed lines is a good size, up to about 1400 when splitting would make the change
  harder to review. Do not count blank lines, generated files or lock files; a far larger change wants to be two.
- The subject is a short imperative line. The body says what changed and why it was built that way, in terms of the
  code, so a reader can check each statement against the diff.
- Work goes to `main` through a pull request from a branch; the checks of CI are the gate (see above).
- No attribution to an AI tool or a vendor in commit messages, pull requests or comments.
- Do not merge or close a pull request, push to `main`, or rewrite published history without the maintainer's
  permission. Permission for one action is not permission for another.

