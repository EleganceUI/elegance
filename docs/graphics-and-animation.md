# Graphics, Animation & Media

## Vector Shapes & Strokes

Built-in shapes implement `IntoShape` and `ShapeExt`:

- `Rectangle`, `RoundedRectangle`, `Circle`, `Capsule`, `PathShape` (custom vector `Path`), and `CustomShape`.
- Fill with solid colors, semantic `ThemeColor`, `LinearGradient`, `RadialGradient`, or `AngularGradient` via `.fill(...)`.
- Stroke with `.stroke(paint, width)`, `.stroke_border(paint, width)`, `.stroke_with(paint, |o| ...)`, `.stroke_alignment(...)` (center, inside, outside), dashed patterns + `.dash_phase(...)`, `.paint_order(...)` (fill-over-stroke or stroke-over-fill), and `.trim(from, to)` for animated path drawing.

## Visual Effects & 2D Canvas

- **Surface effects:** `.background_in(...)`, `.border(...)` (in a shape, along some `edges`, or in dashes), `.outline(...)`, `.corner_radius(...)` (with `style: .continuous` for G2-smooth squircles), `.shadow(...)`, `.inner_shadow(...)`, `.blur(...)`, `.backdrop_blur(...)`, `.blend_mode(...)`, `.compositing_group()`, `.mask(...)`, and GPU color filters (`.brightness`, `.contrast`, `.saturation`, `.grayscale`, `.hue_rotation`, `.sepia`, `.color_invert`, `.color_multiply`).
- **2D `Canvas`:** Immediate-mode GPU drawing via `canvas(|ctx: &mut GraphicsContext| { ... })` supporting fills, strokes, paths, rounded rects, gradients, text, clips, and transforms.

## Images, SVG, Icons & Media

- **`Image` & `IntoImage`:** Inside `elg!`, `Image(arg)` dispatches purely on the Rust type via `IntoImage`: `&str` / `String` resolves an icon (`Image::system("phosphor.house")` or `Image("trash")`), a closure or a `State<String>` one whose name follows state (`Image(move || if open.get() { "caret-down" } else { "caret-right" })`), `asset!("images/logo.png")` (`ImageSource`) embeds an asset at compile time, `&Path` / `PathBuf` loads a file (`Image::file(...)`), and `Arc<[u8]>` / `Vec<u8>` decodes bytes in memory. Supports `.resizable()`, `.content_mode(...)`, `.crop(...)`, `ImageInterpolation`, `ImageRenderingMode` (`Original` / `Template`), and animated GIF/APNG/WebP playback (`.playing(...)`).
- **Remote images (`async_image` / `async_image_with`):** Fetches remote HTTP/HTTPS images off the UI thread through `elg-net` with caching and `AsyncImagePhase` (`Loading`, `Success(Image)`, `Failure(String)`).
- **`Svg`:** Renders vector SVG documents cleanly at any scale factor.
- **Bundled typography & icons:** Inter (upright + italic), JetBrains Mono, and Phosphor icon sets are built in, with custom font registration via `register_font_data` / `register_font_file` / `register_font_url` and `register_icon_set`.
- **Audio, Video & Camera (`elg-media`):** `AudioPlayer`, `AudioStream`, `AudioRecorder`, `VideoView` / `VideoControls`, `CameraView`, and custom `VideoFeedView` (`FeedSender` / `VideoFeed`).

## Direct `wgpu` Rendering (`eleganceui-wgpu`)

To embed custom 3D or compute `wgpu` rendering directly inside an Elegance view without CPU pixel readback, use the companion `eleganceui-wgpu` crate:

- `eleganceui_wgpu::Bridge::new(&adapter, config)` opens a producer device sharing GPU memory with Elegance's renderer (Vulkan FD on Linux, IOSurface on macOS, DX12 shared handles on Windows).
- Pass the returned `GpuImage` to `GpuImageView` in your view tree, and call `bridge.render(|frame| ...)` from your render thread (see `examples/wgpu-direct/`).

## Animation, Transitions, Keyframes & Timelines

- **Explicit animations (`with_animation`):** Wrap state updates in `with_animation(Animation::smooth(0.3), || { ... })` to animate layout moves, property glides, and enter/exit transitions. Curves include `linear`, `ease_in`, `ease_out`, `ease_in_out`, `cubic_bezier`, `smooth`, `snappy`, `bouncy`, and physics `Spring` presets.
- **Implicit animations (`.animation(anim, watching)`):** Automatically glides layout and animatable properties whenever `watching` changes.
- **Transitions (`.transition(...)`):** `Transition::opacity()`, `scale(...)`, `offset(...)`, `slide_to(edge)`, `page_slide()`, `combined(...)`, and `asymmetric(insertion, removal)` animate views entering and leaving `If`, `ForEach`, popups, and `Router` `Slot`s.
- **Transitions of your own:** say how the view looks while it is away: `.transition(opacity: 0, rotation: -8, blur: 6, anchor: .top)`, or `Transition::new(|away| ...)` where it is a value. There are `opacity`, `scale`, `rotation`, `blur`, `brightness`, `x` and `y` in points, `slide_x` and `slide_y` in sizes of the view, and `z_index` for which of two views is in front while they change.
- **Shared-element morphing (`.matched_geometry(id, namespace)`):** Morphs frames/positions smoothly between matching views across branches, tabs, or routes.
- **Keyframe timelines (`.keyframe_animator(...)`):** Drives multi-track `MoveKeyframe`, `LinearKeyframe`, `CubicKeyframe`, and `SpringKeyframe` tracks (repeating, autoreversing, or triggered on state changes).
- **Continuous & phase-driven animation:** `TimelineView` (frame-synced or periodic schedules), `PhaseAnimator`, and `ValueKeyframeAnimator` (respecting `ReducedMotionKey` policies).
