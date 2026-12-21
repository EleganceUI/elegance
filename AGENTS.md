# Working in the Elegance rewrite

Elegance is a declarative, reactive, GPU-rendered UI framework. This repository is its Rust rewrite:
a Cargo workspace, one crate for each layer of the original C++ framework, with the goal of full
feature parity. These notes are for anyone, human or AI, who changes it. Read them before the first
change; they say what is settled, how the code is built, and how work gets checked in.

## Where things are

- The Rust workspace is this repository. The C++ original and the older Rust bindings to it, whose
  `elg!` macro and ergonomics the public API follows, are separate repositories; check them out
  next to this one when you need them.
- `cargo xtask ci` is the one gate: formatting, `clippy -D warnings`, every test, and the checks of
  the generated files. Before every commit run `cargo fmt` and `cargo clippy --workspace --all-targets -- -D warnings`
  (read the exit code of each); before every push run `cargo xtask ci` on the commit that is the tip, and push only
  when it exits 0. Read the exit code itself; do not trust the tail of the log. A commit in between is not tested
  on its own. A tip whose changes since the last tip that passed are only comments or markdown needs no new gate.
- `.github/workflows/ci.yml` runs the checks on GitHub for each push to `main` and each pull request: Linux, macOS and
  Windows run the same `cargo xtask ci` (Windows with the test threads of its matrix entry, see below), with no step
  of their own but the system packages of Linux. The window tests of `ci` run on all three: Linux in a virtual display
  (`xvfb-run`, left out with a line that says so where it is not installed), macOS and Windows in the session of the
  runner. A change that breaks one of them is not done, whatever passes here. The Windows job runs the tests of each
  program that has the test harness one at a time (`test-threads` of its matrix entry, which sets `RUST_TEST_THREADS`;
  a program with its own `main`, as the window tests have, is not affected): the shader compiler of WARP, the software
  adapter of that image, crashes in `d3d10warp.dll` when several devices compile at once in a process, which the test
  programs of the renderer do by making a device in each test thread (`quads` crashed in 28 runs of 100 in parallel
  and in none of 400 one test at a time). The renderer of an app has one device; a test program that makes devices in
  several threads must not run in parallel on WARP. A runner has one adapter (the software one, or the one GPU of
  macOS, which a request for the software adapter falls back to), so the workflow sets `ELG_ONE_ADAPTER=1`, and `ci`
  leaves out its steps that run the tests of the renderer and the app again on the software adapter, with a line that
  says so. What the dependencies build to is cached for each system (`Swatinem/rust-cache`), by the toolchain and
  `Cargo.lock`.
- `App::run()` is called on the process's main thread, which winit requires of its event loop on every system; off it
  the call returns a `Usage` error (`elg-platform`'s `windowing/main_thread.rs`) and does not panic. A test that runs an
  app is a program of its own (`harness = false`) for that reason.
- `cargo xtask wasm-check` builds the layers an app is made of for the browser (`wasm32-unknown-unknown`, which
  `rustup target add` installs). It is not in `ci`: run it when a change could bring in what the web has not
  (a thread to wait on, `Instant`, a library of the desktop). The web build has no unwinding: a panic ends it.
  Lint it too: `cargo clippy --target wasm32-unknown-unknown -p elg-platform -p elg-app -- -D warnings`.
- `cargo xtask web [EXAMPLE] [--release] [--no-webgl] [--serve [PORT]]` builds an example (default
  `counter`) for the browser. It is the same program as on a desktop: an app is written once, `App::run()`
  starts it on every platform (in a page it goes to the element `app`, which is made where there is none,
  and the call returns), and no example is written for the web. The task makes the modules with
  `wasm-bindgen` (the CLI, of the version `Cargo.lock` has for the library) and writes the folder that a host
  serves, `target/web/<example>/` (`dist`): `gpu/` (WebGPU alone) and `webgl/` (the `webgl` feature, about 0.8 MB
  more gzipped; `--no-webgl` leaves it out) with a hash of their content in their file names, `assets/` (fonts
  that the program fetches: the extended fonts), `fonts/` (the complete Latin fonts, with a hash of their content in
  their names and kept for a year like `gpu/`; the page fetches them at once, all three or the ones that `early-fonts` of
  the example names, see `outlines.rs`), `file.br` and `file.gz` copies (the `brotli` and `gzip` programs; the build says so
  when one is missing), `manifest.json`, `_headers` and a `Caddyfile` (the cache headers a host should send), and **`index.html`, which the build writes** (`xtask/src/web/page.rs`
  and `loader.js`; there is no template to edit): the title and language come from `[package.metadata.web.<example>]`
  in `examples/Cargo.toml`, the colours from `classic.color.background` of the token files, and the loader, inlined,
  loads the build that the browser can run (WebGL only where WebGPU gives no adapter). `--serve` serves that folder
  on `localhost` as a host would (compressed copies, cache headers, ETags). Both builds draw on a canvas with the
  one renderer (a CPU renderer for browsers with neither is not written). There is no thread, so the page runs the
  loop a turn at a time (`SteppedRun`, `NextTurn`). The window follows the system's colour scheme
  (`Window::dark_mode`, `Event::DarkModeChanged`) on every platform, and `WindowHandle::set_title` sets its title
  (the tab of the page on the web).
  The decoders of image files are features, because each is code that a page downloads: PNG is always built, and
  `image-jpeg`, `image-gif`, `image-webp`, `image-bmp`, `image-tiff` and `image-ico` of `elg-media` (forwarded by
  `elegance`, whose `image-formats` is in its `default`) are the rest. A crate takes `elg-media` without its defaults,
  or the formats would come back through it; a test that needs one names it in its dev-dependencies. An example
  names the features of `elegance` that its page has (`features = [...]` in `[package.metadata.web.<example>]`, the
  formats and `inspector`); `cargo xtask web` then builds with those and no others, and without the key with the defaults.
  To try a change in a browser without a GUI, drive headless Chromium over its debugging port and
  take a screenshot. `cargo xtask web-perf [EXAMPLE] [--webgl] [--cpu 4] [--kbps 1600] [--rtt 150]
  [--scheme dark]` loads the page cold and warm on a slowed network and CPU and prints the marks of the page, the
  time of each zone of work of the first frame (`elg_zone!`) and what came over the wire; it needs Node and a
  Chromium, is not in `ci`, and its numbers compare one change with the next, they are not a phone's.
- On Linux the build links with `ld.lld` (the Debian package `lld`), and on Windows with `rust-lld`, which the
  toolchain ships, as `.cargo/config.toml` says, and debug builds keep only line tables, which is what keeps a test
  binary small and its link fast.
- `cargo xtask dx12-shaders`, on Windows, compiles the renderer's shaders with FXC and writes them to
  `crates/elg-platform/src/gpu_image/dx12/shaders.bin`, which the program ships so that no device compiles them (for a
  debug and a release build of wgpu, which compile them differently). That file is generated: run the task when a
  shader, a layout of the renderer or wgpu changes. The test `dx12_built_in_shaders`, which it runs, fails on Windows
  (and in its CI) while a shader that the renderer makes is not in the file (`elg_render::gpu::make_every_pipeline`
  makes them all).
- `cargo xtask design-tokens` writes `crates/elg-ui/src/styles/tokens/default_tokens.rs` from the token
  files in `assets/tokens/`. That file is generated: change the JSON and run the task, never edit the
  table.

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
| `elg-platform` | the platform: the interface of windows and input, `desktop` (file dialogs, notifications, badge and progress, tray icon, behind a `DesktopBackend`), and with the `system` feature what talks to each system: `windowing` (winit), `desktop::native` and `media` (cameras and video, behind `elg-media`'s `MediaBackend`) |
| `elg-ui` | elements, layout, events, focus, views, styles, accessibility |
| `elg-app` | the app, windows and the run loop |
| `elegance-wgpu` | a companion of the facade, above `elegance`: shows what an app draws with wgpu in a `GpuImageView`, through memory that the app's device and the renderer's share. A core that knows no graphics API, and a backend for each (Vulkan, Metal, DX12) that makes the shareable image and the payload that the importers of `elg-platform`'s `gpu_image` take |

`elegance-macros` depends on no crate of this workspace, so any crate may use its attributes: `elg-ui` marks its
extension traits and builders with `#[crate::dot_helpers]`, which makes the typed helpers (`__elg_dot_<method>_<index>`)
that `elg!` asks for the type of a leading-dot argument; a new extension trait of `elg-ui` needs the attribute and a
place in `__private::traits` of the facade (`crates/elegance-macros/tests/helper_coverage.rs` checks both).

Beside them, `elegance` is the facade that apps use, `elegance-macros` holds its macros, and `examples/` is a
package of apps (`counter`, `hotpatch`, and the ports of the examples repository, such as `wgpu-direct`) for the tests and the tools; nothing depends on it, which `dx` needs.
Hot reload is hot patching: an app built with the `hotreload` feature of `elg-app` is patched while it runs
by `dx serve --hot-patch` (`subsecond`), and there is no module that is loaded again.

Anything that is specific to an operating system lives in `elg-platform`, except `elg_core::Os`,
which says which system this is for the crates below the platform (menu words and shortcuts,
where files are kept). Do not write `cfg!(target_os = ...)` or `#[cfg(windows)]` anywhere else.
The web is the one other case, and `target_arch = "wasm32"` is written only where the web differs and
nothing else can say so: in `elg-platform` (the `web` module and the seam of `system`), in the clock and log
seams of `elg-core` (and its check that unwinding is on, which the web has not), in `elg-net` (which has no
`ureq` there, and takes what the page fetched first), in the async start of the GPU context, in the source of the built-in icon fonts in `elg-ui`'s
`graphics/icons.rs` (embedded everywhere but the web, where they are fetched unless `embedded-icons` is on) and of the
extended Inter and JetBrains Mono in `text/bundled.rs` (fetched on the web, where the system has no fonts for them; the Latin fonts there are the ones without outlines), and in
`elg-app`, where `lib.rs` leaves out the modules of the desktop (`native`, `fonts`) and `web.rs` is the page's.
`elegance-wgpu`, the producer side of what `elg-platform`'s `gpu_image` imports, is the one other crate that names an operating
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
  crates.io but `third_party/winit`, as wgpu-hal is (below): the published 0.30.13, unchanged in the first commit that
  has it, and the changes of this repository on top, each a commit of its own (`git log -- third_party/winit`),
  marked `(Elegance)` in the code. Today there are four: on Wayland a window can be an `xdg_popup` of another
  (`WindowAttributesExtWayland::with_popup`, moved with `WindowExtWayland::set_popup_rect`, and
  `ActiveEventLoopExtWayland::supports_popups` says whether the compositor has them), which 0.30 has no way to make; it
  follows the popups of winit 0.31. On Windows, `WindowExtWindows::is_in_size_move` says whether the window is in the
  modal loop of a move or a resize, which winit keeps and did not say. And on X11 a window takes part in the window
  manager's sync of a resize (`_NET_WM_SYNC_REQUEST` and its XSync counter, as winit 0.31 has it), except that the
  counter is set when the program says the size is drawn (`WindowExtX11::ack_sync_request`), not when the request
  comes. And on Wayland files that another program drags onto a window are told as on X11 (`HoveredFile`,
  `HoveredFileCancelled`, `DroppedFile`, with `CursorMoved` for where the drag is), through the `wl_data_device` of
  each seat (`wayland/seat/dnd.rs`), which 0.30 does not use. The version stays 0.30.13. To take another winit 0.30, extract it into `third_party/winit` and make the
  changes again, or drop those that it has itself.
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
  does not cover. Its wgpu-hal is not the one of crates.io but `third_party/wgpu-hal` (`[patch.crates-io]` in the
  root `Cargo.toml`; `third_party` is excluded from the workspace, so it is not formatted, linted or tested as
  ours): the published 31.0.1, unchanged in the first commit that has it, and the changes of this repository on top,
  each a commit of its own (`git log -- third_party/wgpu-hal`). They are marked `(Elegance)` in the code. Today there
  are three: a swapchain that a surface replaces is retired and destroyed once the GPU is past it, as Dawn does, and the
  device is not waited for (`vkDeviceWaitIdle` took a refresh for every size of a window being resized); the DX12
  swapchain of a window shows an image that is not the window's size at its own size (`DXGI_SCALING_NONE`), where
  it was stretched; and a DX12 device keeps the shaders it compiled for an app to save and give back to a device of a
  later run (`Device::stored_shaders`, `add_stored_shaders`), as wgpu keeps no pipeline cache there, each under all
  that its bytecode was made from, the compiler and whether it compiled for debugging included. On Windows the shaders
  are compiled with FXC, the compiler that Windows has, which took a second over the renderer's main shader: the
  renderer's own come compiled in the program (`elg-platform`'s `gpu_image/dx12/shaders.bin`, given to each device as
  it is made), and the `dxc` feature of `elegance` compiles the rest with DXC linked in (wgpu's `static-dxc`: the crate
  `mach-dxcompiler-rs`, which wgpu-hal names, downloads it as it is built, and it needs the "C++ ATL" component of
  Visual Studio 2022 17.11 or later, which is why it is not on by default). To take another wgpu, extract its wgpu-hal
  into `third_party/wgpu-hal` and make the changes again,
  or drop those that it has itself. Do not change what is in `third_party` for anything else, wgpu-hal or winit,
  without the maintainer's agreement.
- HTTP is `ureq`, blocking, on worker threads; redirects, limits and the cache are done by `elg-net`.
- The build is `panic = "unwind"`. Panics from app code are caught at the boundary and reported, and
  that depends on unwinding.
- New dependencies and system packages need the maintainer's agreement. Say what is needed and why.

## Porting from the C++

The C++ is the reference for what Elegance does. Port its intent and what it does that people can
see, in Rust that reads like Rust.

- Port behaviour, not code. Do not carry over the C++ shape of a function, its argument-order
  accidents, `std::min` and `std::max` semantics, or what it happens to do with NaN. Non-finite
  numbers get an ordinary fallback (treat as zero, ignore, or snap), and never a panic or a hang.
- The C++ tests say what is meant. Port their intent; skip an assertion that only pins down an
  accident of the C++.
- Where the C++ is plainly wrong or surprising, say so in the commit and do the sensible thing.
- Ask for a description of the C++ behaviour before guessing at it, when you can: where it lives,
  what is observable, which tests cover it.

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
- **The menu bar.** The app's menus (`App::menu_bar`, `elg-ui`'s `MenuBar`) are shown by the system where it has
  menus of its own (`Platform::shows_menus`: the menu bar of the screen on macOS, of each window on Windows, in
  `elg-platform`'s `windowing/native_menus`), which says what was chosen (`Event::MenuChosen`), and are a bar drawn at
  the top of the window elsewhere. On macOS they start as the standard menus of a Mac app (the app menu, File, Edit,
  View, Window and Help, `menus/standard.rs`), which the app's are added to; `App::standard_menus(false)` turns them
  off, and only then is an app with no menus of its own left with none. An item that the system does by itself
  (hiding the app, minimizing, full screen) is left to it where the app gives it no action.
- **Floating content.** Popovers, tooltips and menus are asked of the host of popups in the
  environment (`PopupHostKey`) when there is one, and then they are windows of their own
  (`elg-app`'s `run/popups.rs`: `open_popup`, `fit_popup`, and `run/menus.rs`, the modal menu stack); where there is none (X11
  without a compositing manager, a Wayland compositor with `xdg_wm_base` older than 3, `ELG_POPUP_WINDOWS=0`), they
  are panels of the window's floating layer. Both paths must keep working. What makes a window a popup on each system
  is `elg-platform`'s `windowing/popup_window`: on macOS a window that never becomes the key window (winit's class has
  its answer replaced for popups), a child window of its parent once it is shown; on Windows one owned by its parent
  that a click does not activate. winit is never asked whether a popup is maximized: on macOS it answers for a window
  without a frame by giving it a title bar for a moment, which moved the popup and lost the release of a press in it. On Wayland a popup window is an
  `xdg_popup` of its parent (see winit, above): the app gives its place in the parent's points
  (`Platform::set_popup_frame`), the compositor moves it onto the screen if it would be off it and does not flip it,
  it has no grab, and where it is on the screen is not known (`usable_area` is none). Dismissal
  only sets the binding false. A popup is never given the keyboard: the app routes keys and text to
  the deepest popup, and the windows of a popup are made of its panel and 14 points of room around
  it. A popup that a press outside closes is modal: while one is open the pointer in the app's other
  windows is not delivered to what is under it (but that the pointer left a window is, so what was hovered is not
  left hovered, and is not hovered again from where the pointer was as the window is laid out anew), and a press there
  closes it. Content for a popup is made in `EnvironmentValues::for_popup()`, which leaves what belongs to
  the opener's window behind.
- **Updating in place.** A row of a list whose item changed is kept where the view it makes now is the same as the
  one it made (`ViewNode::same_as`), and else updated in place (`ViewNode::update`, `View::update`): a component runs
  its body again, and `State::new` gives back the states it made, known by where in the source they are made
  (`elg-reactive`'s `KeptStates`, so a state made in an `if` takes no other's place); a view gives the properties
  it bound by name (`LowerContext::bind_as`) the new props (`rebind`); and a child that cannot be updated is made
  again alone, in a scope that its element owns. What else a body makes is made again on each run, in a scope that
  ends when the next run's view is shown. A view that does not implement `update` is made again, which is always
  right; one that does must keep in step with what its `lower` binds. The kinds that do not yet are marked
  `TODO(update)`, with what their update would do.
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
- GPU tests skip when there is no adapter; set `ELG_GPU_REQUIRED=1` to make that a failure. Real
  window tests (one program each, which `elg_platform::system_has_display()` lets run) run on every system: under
  `xvfb-run` on the software adapter at scales 1 and 1.5 on Linux, in the session of the user elsewhere;
  `cargo xtask ci` does that. The real input that they make is Elegance's own (`elg-platform`'s
  `windowing::synthetic`: XTest on X11, `SendInput` on Windows, Quartz events on macOS): no test needs a tool of
  another system, and `ELG_INPUT_REQUIRED=1` makes a test that cannot make input fail. A Wayland session takes
  no input from a program, and there those tests say so and end well. Popups are windows of their own on X11 only
  where a compositing manager runs, and the virtual display has none: the tests set `ELG_POPUP_WINDOWS=1` (`0` forces
  panels in the window). On macOS and Windows popups are windows of their own, and `menu_smoke` and `tooltip_smoke` look at
  the program's own windows there (`ScreenView`: the window server's list on macOS, the windows of the top level on
  Windows).
- F7 (or Ctrl+F12, which some desktops take) shows or hides the performance overlay in every window of an app (`elg-app/src/perf_overlay/`): a graph of the
  last frame times, the rate, the median, 1 % and 0.1 % lows, the worst frame, the jitter and the late frames, frames built
  against shown, what each stage took (the UI build, the render thread's submit and present, and the GPU's drawing of
  the frame where the device has timestamps: `elg-render`'s `gpu/timer.rs`, a span from a mark before the drawing to
  one after it, read back a frame or two later without waiting), the process's CPU and memory (Linux, macOS and
  Windows), and the adapter. The render thread stamps each image it shows with its times (`FrameResult::timings`). The
  numbers and their text change four times a second, and are shaped once for each change, not for each frame.
  `ELG_PERF_OVERLAY=1` has it on from the start.
- `ELG_PROFILE=1` makes a desktop app say on stderr, each second and for each thread, how often its zones (`elg_zone!`:
  `turn`, `build frame`, `layout`, `paint`, `render round`, `present`, ...) ran and for how long in all, and the longest.
  Zones are inclusive. It is how to tell the UI thread from the render thread when something is slow. Each second a thread's line shows its eight longest zones and, after them, every zone whose name begins with
  `count: `: those are counters (`elg_zone!("count: ...")` where something happens, however short), as the gate of a
  window that its display's clock paces counts what let each frame through.
- `ELG_FRAME_CLOCK=legacy` turns the window's clock off. By default a window that has one is built once for each tick
  of its display, and not when the app's own timer says (`elg-app`'s `run/gate.rs`); a frame that shows nothing, or the
  frame of a window that is not shown, waits for no tick, and a tick that does not come is waited for a tenth of a
  second. The clock is the window system's where it has one (Wayland: the frame callbacks of the compositor, asked for
  with winit's `pre_present_notify` and told by `RedrawRequested`), and elsewhere the display's (`elg-platform`'s
  `windowing/display_clock`: a source of the system that ticks at each refresh, on a thread of its own, and runs only
  while a window waits; each system's source is a file of its own there). macOS has one (CVDisplayLink), Windows
  (a thread that waits for each composition of the desktop window manager, `DwmFlush`), and X11 (a thread that the
  server tells of each vertical blank, with Present; a server whose refreshes are fake, as Xvfb's, is not asked after a
  few slow answers, and the thread ticks at 60 Hz). An X server without Present has none, and a window there is paced
  by the app, with `RESIZE_PACE` while it is resized.
- A window is never seen without its content. It is drawn in while it is hidden and shown once its first frame is in
  what the window system shows (two refreshes of the display after it is drawn), so that it comes up with its content
  in the window system's animation of a window that opens; a window that closes is hidden, in the animation of one that
  closes, before the render thread lets go of its surface (`take_down` in `elg-app`'s `run/render_thread.rs`). X11
  keeps nothing that is drawn in a window that is not mapped: there `Window::show_unseen`, which the app calls before
  the first frame, maps the window and has the compositing manager draw it see-through until it is shown
  (`elg-platform`'s `windowing/cloak`); elsewhere it does nothing. The window system is told the colour of the window's
  frames (`Window::set_background`, `windowing/background`: the class's brush on Windows, `backgroundColor` on macOS,
  the background pixel on X11), which it shows where the window has no frame. On Windows, which shows the window's own
  surface and not the visual of its frames as it composes a window it opens, the first frame is held by the render
  thread (`Window::hands_first_frame_over`) and copied into that surface as the window is shown (the copy of the modal
  loop, below). Without that, Windows showed a new window and one that closed white.
- A window that the person resizes is shown in step with its size: while the window system changes the window and waits
  (`Window::frames_in_step`: AppKit's live resize on macOS, the modal loop of a move or a resize on Windows, in
  `elg-platform`'s `windowing/live_resize`), the platform asks for the frame of each new size inside its handling of the
  change (`Host::frame_in_step`), and the frame is drawn and shown before the handling ends, so that the size and the
  image are committed together. The render thread presents it, and the thread of the window waits for that; only where
  the window system takes the image with the change from the thread of the window alone (`Window::hands_frames_over`)
  does the render thread hold the image (`WindowFrame::hand_over`, `HeldImage`) for that thread to present. That is
  macOS, whose Metal layer presents in AppKit's transaction (`presentsWithTransaction`) for as long as the resize lasts,
  and an image presented by a turn outside the transaction is committed at once (`Platform::commit_shown`); and Windows,
  where a swapchain of the flip model (DX12's only kind) gives its images to the desktop window manager when it likes,
  with nothing that ties them to the window's size. There a window's images are shown in a visual of DirectComposition
  that the platform lays over the window (`elg-platform`'s `windowing/composition`), and in the modal loop the render
  thread draws each frame in step into a texture shared with Direct3D 11 (`StepTarget`, which the window's handles carry
  to the presenter) and the window's thread copies it into a swapchain of the copy model of the window, which the window
  manager shows with the size the window had, and takes the visual away; the first image presented through wgpu after
  the loop puts it back. A see-through window (and a popup) is shown in a visual too, as only a swapchain
  made for composition is blended by its alpha (one of the window showed what is clear as black), but it has no surface
  of its own to copy into, and its frames are never copied; it is of a window class of its own, which no background
  brush is set on (winit makes every window of one class, whose brush the last window set). An image of a DX12 or
  Vulkan swapchain must be presented once it is taken, or the swapchain does not get it back: one held and dropped there
  froze the window. A held image stays until that thread takes it: a draw that the render thread makes on its own
  (`redraw_unasked`: tiles of a scroll view drawn ahead, glyphs that arrived) leaves the window alone meanwhile, as it
  would let go of the image and might have none to give. After the frame is shown, the platform holds the window system
  until a refresh of the display came since the last change went on (where it has a clock: `DisplayClock::pace_change`),
  at once where one did, so that a drag gives one size for each refresh and not one for each move of the pointer, and a
  change that was late is not held for one more refresh (which halved the rate); and a turn builds no frame of its own
  between them (`IN_STEP_QUIET`). An image that still is not the window's size is shown at its own size from the top
  left corner, never stretched (`contentsGravity` on macOS, `DXGI_SCALING_NONE` on Windows); a DX12 swapchain is made
  larger than the image, in steps of 256 pixels, and what is past the image is the window's background, so that a window
  that grows faster than its frames shows its background there and not black, and the swapchain (each change of which
  DX12 waits for the GPU) changes size only at a step. On Windows the renderer draws with DX12 where the driver has
  Vulkan too: of one GPU, the graphics API of the system is chosen first (`adapter_rank` in `elg-render`'s
  `gpu/context.rs`), as the importers of GPU images there are DX12's. The loop of the program does not turn inside
  Windows' modal loop, so the platform runs its turns there as what winit delivers comes (a tick of the display, a wake,
  a redraw), and what animates goes on while a window is moved or resized. On X11 a window takes part in the window
  manager's sync of a resize: while a request waits, the frame of the new size is shown in step, and the request is
  answered once it is, or at the end of the turn at the latest, so that the window manager never waits on one that no
  frame answers. Checked on macOS by dragging a real window with synthetic input and measuring the screenshots: none
  stretched, where 25 of 40 were, and about 100 frames a second on a display of 120 Hz, all of them of a size the window
  had; and the components example at its smallest height, its right edge dragged fast while its scroll view overflows,
  laid out for its size in each of 40 screenshots; on Windows the first run froze (fixed since) and showed black where
  the image was smaller, the second (the stepped swapchain) showed fewer bars of black and white at the edges, and the
  copy of the modal loop and X11 are built from the documented behaviour and not yet run.
- `ELG_FRAME_LATENCY=1|2|3` is how many frames the swapchain may hold ahead (default 2): fewer is less time from
  drawing to the screen; the overlay's `event to present` line (from the event to the image handed to the window system: not the time it
  then waits in the compositor) shows what it comes to.
- `ELG_RESIZE_PACE=start` counts the wait after a frame of a new size from when the frame began, not from when it was
  shown (see `RESIZE_PACE` in `elg-render/src/thread.rs`); for comparing the two with `ELG_PROFILE=1`.
- `ELG_GPU_CHECKPOINTS=1` makes the renderer wait for the GPU after each piece of work it submits and say on
  stderr whether the device is lost, to find the work that loses it (run the test with `--nocapture`).
- `ELG_SWAPCHAIN_RETIRE=0` makes every Vulkan swapchain that is replaced wait for the device to go idle, as wgpu-hal
  did before `third_party/wgpu-hal` was changed: for comparing the two on a driver (some have been reported to stop
  giving images when a swapchain is made from another). The change is in the Vulkan backend only.
- `ELG_GLYPH_CACHE=<folder>|off` moves the disk cache of glyph fields (by default `$XDG_CACHE_HOME/elegance/glyphs` or
  `~/.cache/elegance/glyphs`, `~/Library/Caches/Elegance/GlyphCache`, `%LOCALAPPDATA%\Elegance\GlyphCache`) or turns it
  off. An app reads it when it starts; the tests that run an app write to the default folder like the app does, and
  the render thread's own tests do not use a cache unless they are given one.
- `ELG_PIPELINE_CACHE=<folder>|off` moves the cache of compiled pipelines (by default the program's own folder under
  the system's cache folder: `elg-render`'s `gpu/pipeline_settings.rs`) or turns it off, and `ELG_PIPELINE_CACHE_LIMIT`
  limits it (32 MiB by default). An app keeps it from its first frame (`RenderCommand::SetPipelineCache`); what is in it
  depends on the graphics API: wgpu's pipeline cache on Vulkan, and on DX12, of which wgpu keeps none, the device's
  compiled shaders, which `elg-platform`'s backend of DX12 reads out and gives back (`ExternalBackend::keeps_shaders`,
  `stored_shaders`). Metal and the browsers keep their own caches of compiled shaders, and there it is not used.
- One glyph atlas serves every window of the render thread (`elg-render`'s `SharedAtlas`): a window's renderer is a
  `Member`, told of what arrives for it on its own. A change to the atlas must keep that: a notice for one window is
  not taken or forgotten when another looks at the atlas or starts the page over.
- Some state is shared between tests. The UI task queue is global to the process, so a test that
  waits for pixels or a fetch takes the mutex of its file. Frame time and the reactive runtime belong
  to the thread; a test that moves the clock puts it back (`set_frame_time(0.0)` at its end).
- Drive the window the way the app does. In `elg-ui` tests, call `window.frame()` between pointer
  events when effects must run, and put an animated layout under `LayoutAnimationScope` the way the
  run loop does.
- A test that cannot fail is not a test. When you add one for a bug, check that it fails without the
  fix.

## Commits

- One logical change in a commit, with the tests that show it. A commit builds and is clippy-clean; the tests pass at
  the tip that is pushed (see the gate above).
- Size is a recommendation: about 1000 changed lines is a good size, and up to about 1400 is fine when
  splitting would make the change harder to review. Do not count blank lines, generated files or lock
  files. A change that is far larger than that usually wants to be two.
- The subject is a short imperative line. The body says what changed and why it was built that way, in
  terms of the code, so a reader can check each statement against the diff.
- No attribution to an AI tool or a vendor in commit messages, pull requests or comments.
- Do not push, open, merge or close a pull request, or rewrite published history without the
  maintainer's permission. Permission for one action is not permission for another.
