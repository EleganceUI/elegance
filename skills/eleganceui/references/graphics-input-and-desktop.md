# Graphics, Modifiers, Animation, Input, Desktop & Accessibility

## High-Frequency View Modifiers

All view modifiers are re-exported in `eleganceui::prelude::*`:

- **Layout (`ViewExt`):** `.padding(16)` / `.padding(horizontal: 12, vertical: 8)`, `.frame(width: 240)` / `.frame(max_width: .infinity, alignment: .leading)`, `.safe_area_padding(...)`, `.ignores_safe_area(...)`, `.apply(|v| ...)`.
- **Decoration (`DecorationExt`, `BackdropExt`):** `.background(style)`, `.background_in(style, shape)`, `.background_view(v)`, `.overlay(v)`, `.border(style, width)`, `.hairline_border(style)`, `.border_in(style, width, shape)`, `.outline(style, width)`, `.mask(mask)`, `.backdrop_blur(radius)`.
- **Effects (`EffectsExt`):** `.opacity(a)`, `.corner_radius(r)`, `.continuous_corner_radius(r)` (G2 squircle), `.clip_shape(shape)`, `.clipped()`, `.shadow(...)`, `.inner_shadow(...)`, `.blur(r)`, `.offset(x, y)`, `.rotation_effect(deg)`, `.scale_effect(s)`, `.blend_mode(m)`, `.compositing_group()`, `.content_shape(shape)`, `.allows_hit_testing(bool)`, `.z_index(z)`, plus color filters (`.brightness`, `.contrast`, `.saturation`, `.grayscale`, `.hue_rotation`, `.sepia`, `.color_invert`, `.color_multiply`).
- **Typography (`FontExt`, `TextExt`):** `.font(f)`, `.font_weight(w)`, `.foreground_style(s)`, `.italic(bool)`, `.monospaced_digits(bool)`, `.line_spacing(pts)`, `.line_height(pts)`, `.tracking(pts)`, `.truncation_mode(m)`, `.line_limit(n)`, `.multiline_text_alignment(a)`, `.underline(...)`, `.strikethrough(...)`, `.text_shadow(...)`, `.text_stroke(...)`.

## Vector Shapes, 2D Canvas, Media & Direct `wgpu`

- **Shapes (`ShapeExt` on `IntoShape`):** `Rectangle`, `RoundedRectangle`, `Circle`, `Capsule`, `PathShape`, `CustomShape`. Chain `.fill(...)` (solid, `ThemeColor`, `LinearGradient`, `RadialGradient`, `AngularGradient`), `.stroke(paint, width)`, `.stroke_border(paint, width)`, `.stroke_alignment(...)`, `.dash_phase(...)`, `.paint_order(...)`, and `.trim(from, to)`.
- **2D `Canvas`:** Immediate-mode GPU drawing via `canvas(|ctx: &mut GraphicsContext| { ... })` supporting paths, fills, strokes, gradients, text, clips, and transforms.
- **Images, SVG, Icons & Media:**
  - `Image(arg)` dispatches on Rust type via `IntoImage`: `&str`/`String` = icon (`Image("trash")`, `Image::system("phosphor.house")`), `asset!("path")` = embedded `ImageSource`, `&Path`/`PathBuf` = file (`Image::file(...)`), `Arc<[u8]>`/`Vec<u8>` = bytes. Modifiers: `.resizable()`, `.content_mode(...)`, `.crop(...)`, `.playing(...)` (animated GIF/APNG/WebP).
  - Remote images: `async_image` / `async_image_with` with `AsyncImagePhase` (`Loading`, `Success(Image)`, `Failure(String)`).
  - Vector & fonts: `Svg`, bundled Inter + JetBrains Mono + Phosphor icons, `register_font_data`/`register_font_file`/`register_font_url`, `register_icon_set`.
  - Media (`elg-media`): `AudioPlayer`, `AudioStream`, `AudioRecorder`, `VideoView` / `VideoControls`, `CameraView`, `VideoFeedView` (`FeedSender` / `VideoFeed`).
- **Direct `wgpu` (`eleganceui-wgpu`):** Zero-copy GPU interop via `eleganceui_wgpu::Bridge::new(&adapter, config)` → pass `GpuImage` to `GpuImageView` and draw with `bridge.render(|frame| ...)`.

## Animation, Transitions & Keyframes

- **Explicit:** `with_animation(Animation::smooth(0.3), || { ... })`. Presets: `linear`, `ease_in`, `ease_out`, `ease_in_out`, `cubic_bezier`, `smooth`, `snappy`, `bouncy`, `Spring`.
- **Implicit:** `.animation(animation, watching)` (`ImplicitAnimationExt`); opt out of parent layout animation with `.animates_layout(false)`.
- **Transitions:** `.transition(Transition::opacity() | scale(...) | offset(...) | slide_to(edge) | combined(...) | asymmetric(ins, rem))` inside `If`, `ForEach`, popups, and `Router` `Slot`.
- **Shared-element morphing:** `.matched_geometry(id, namespace)` (`MatchedGeometryExt`).
- **Timelines & keyframes:** `.keyframe_animator(...)` (`MoveKeyframe`, `LinearKeyframe`, `CubicKeyframe`, `SpringKeyframe`), `TimelineView`, `PhaseAnimator`, `ValueKeyframeAnimator`.

## Input, Drag & Drop, Desktop Services & Accessibility

- **Pointer, keyboard & gestures (`EventExt`):** `.on_click`, `.on_double_click`, `.on_activate`, `.on_hover_change`, `.hovered(binding)`, `.on_pointer` / `.on_pointer_capture`, `.on_scroll`, `.pointer_style(...)`, `.on_key` / `.on_key_press`, `.on_text_input`, declarative `Keymap` (`.key_context(...)`, `.on_command(id, action)`), `.on_drag`, `.on_long_press`, `.on_magnify`, `.on_rotate`, `.recognize(...)`, `.disabled(bool)`, `.window_drag_area()`.
- **In-app drag & drop (`DraggableExt`, `DropDestinationExt`):** `.draggable(payload)` and `.drop_destination(|payload: T, _at| -> bool { ... })`.
- **OS file & text drops (`DropExt`):** `.on_drop(...)` / `.on_drop_with(|o| ...)`. Always read dropped files with `eleganceui::desktop::read_file(&path)` for desktop + web compatibility.
- **Desktop services (`eleganceui::desktop`):**
  - Clipboard: `Environment::<ClipboardKey>::new().get()` (plain text, HTML, RGBA `ClipboardImage`, file lists).
  - Dialogs & OS: `desktop::choose_files`, `choose_folders`, `choose_save_file`, `notify`, `set_badge`, `set_progress`, `TrayIcon`, `open_url`, `open_path`, `reveal_in_file_manager`, and `App::on_open_urls`.
- **Focus (`FocusExt`, `EventExt`):** `.focusable(true)`, `.focused(binding)`, `.focus_scope()` (`FocusScopeKey`), `.focus_trap()` (for modals/sheets), `.focus_visible(binding)`, `.focus_ring(...)`.
- **Accessibility (`AccessibilityExt`) & Adaptive Keys:**
  - `.accessibility_label`, `.accessibility_value`, `.accessibility_hint`, `.accessibility_role`, `.accessibility_hidden`, `.accessibility_element`, `.accessibility_action`.
  - Live regions: `.accessibility_live_region(.polite | .assertive)` for status/toast/error announcements without moving focus.
  - Adaptive environment: `.layout_direction(.right_to_left)` (`LayoutDirectionKey`), `.reduced_motion(bool)` (`ReducedMotionKey`), `.dynamic_type_scale(...)` / `.text_scale(...)`, `.safe_area_padding(...)`.

## Upstream Documentation

- [View Modifiers Reference](https://github.com/EleganceUI/elegance/blob/main/docs/modifiers.md)
- [Graphics, Animation & Media](https://github.com/EleganceUI/elegance/blob/main/docs/graphics-and-animation.md)
- [Input, Desktop & Accessibility](https://github.com/EleganceUI/elegance/blob/main/docs/input-desktop-and-accessibility.md)
- Examples: [effects-gallery/main.rs](https://github.com/EleganceUI/elegance/blob/main/examples/effects-gallery/main.rs), [motion.rs](https://github.com/EleganceUI/elegance/blob/main/examples/motion.rs), [task-board.rs](https://github.com/EleganceUI/elegance/blob/main/examples/task-board.rs), [file-drop.rs](https://github.com/EleganceUI/elegance/blob/main/examples/file-drop.rs), [wgpu-direct/main.rs](https://github.com/EleganceUI/elegance/blob/main/examples/wgpu-direct/main.rs)
