# View Modifiers Reference

In Elegance, view modifiers live on extension traits implemented for every `IntoView` and re-exported by `eleganceui::prelude::*`. This page groups every modifier by task so you can find any modifier (such as `.on_appear`, `.padding`, or `.tooltip`) without remembering its trait name.

For styling an individual concrete control (such as `Button`, `TextField`, `Slider`, `Picker`, `TabView`, `Toggle`, `Checkbox`, `Progress`, `Table`, `NavigationStack`, or `Menu`), call its inherent `.style(...)` method directly. For styling all matching controls in a subtree, use `.control_style(...)`.

## Layout & Sizing (`ViewExt`)

- `.padding(length)` / `.padding_edges(edges, length)` / `.padding_insets(insets)` / `.padding_with(|p| ...)`
  In `elg!`: `.padding(16)`, `.padding(horizontal: 12, vertical: 8)`, `.padding(top: 4, leading: 8)`.
- `.frame(width, height)` / `.frame_size(size)` / `.frame_flexible(options)` / `.frame_with(|f| ...)`
  In `elg!`: `.frame(width: 240)`, `.frame(max_width: .infinity, alignment: .leading)`.
- `.relative_frame(...)` / `.container_relative_frame(...)`: sizes relative to parent or enclosing scroll/container bounds.
- `.fixed_size()` / `.fixed_size_axes(axes)`: opts out of parent size compression along one or both axes.
- `.aspect_ratio(ratio, mode)` / `.aspect_ratio_with(...)`: constrains width/height ratio (`ContentMode::Fit` or `Fill`).
- `.layout_priority(priority)`: higher priority children are offered space first in stacks.
- `.safe_area_padding(...)` / `.ignores_safe_area(...)`: respects or extends past display safe area insets.
- `.layout_modifier(modifier)`: attaches a custom `LayoutModifier`.
- `.apply(|view| ...)`: inline transformation helper in a modifier chain.

## Backgrounds, Overlays, Borders & Backdrop Blur (`DecorationExt`, `BackdropExt`)

- `.background(style)` / `.background_in(style, shape)`: fills behind the view with a `Color`, `ThemeColor`, gradient, or `ShapeStyle`.
- `.background_view(view)` / `.background_aligned(view, alignment)` / `.background_view_with(...)`: places any view behind this view.
- `.overlay(view)` / `.overlay_aligned(view, alignment)` / `.overlay_with(...)`: places any view in front of this view.
- `.border(style, width)` / `.hairline_border(style)` / `.border_in(style, width, shape)` / `.border_edges(...)` / `.border_styled(...)` / `.border_with(...)`: strokes borders around the view.
- `.outline(style, width)` / `.outline_with(...)` / `.outline_styled(...)`: draws an outer stroke outside the view bounds.
- `.mask(mask)` / `.mask_aligned(mask, alignment)` / `.mask_with(...)`: clips opacity to a shape or view mask.
- `.backdrop_blur(radius)` / `.backdrop_blur_in(radius, shape, options)` / `.backdrop_blur_with(radius, |b| ...)` (`BackdropExt`): frosted-glass blur of content behind the view.

## Visual Effects, Clipping & Transforms (`EffectsExt`)

- `.opacity(alpha)`: fades the view (`0.0..=1.0`).
- `.corner_radius(r)` / `.corner_radii(radii)` / `.continuous_corner_radius(r)` / `.clip_shape(shape)` / `.clipped()`: clips drawing and hit testing.
- `.shadow(shadow)` / `.shadow_with(...)` / `.inner_shadow(shadow)` / `.inner_shadow_with(...)`: drop and inner shadows.
- `.blur(radius)` / `.blur_with(...)`: Gaussian blur.
- `.offset(x, y)`: translates drawn position without moving layout position.
- `.rotation_effect(degrees)` / `.scale_effect(scale)` / `.scale_effect_xy(x, y)` / `.skew_effect(x, y)` / `.skew_x(deg)` / `.skew_y(deg)` / `.flip_horizontal()` / `.flip_vertical()` / `.transform_effect(transform)` / `.hit_test_transformed(bool)`: 2D transforms and optional transformed hit testing.
- `.color_filter(filter)` / `.brightness(v)` / `.contrast(v)` / `.saturation(v)` / `.grayscale(v)` / `.hue_rotation(deg)` / `.sepia(v)` / `.color_invert()` / `.color_multiply(color)` / `.luminance_to_alpha()`: GPU color filters.
- `.blend_mode(mode)` / `.compositing_group()`: offscreen layer blending.
- `.content_shape(shape)` / `.allows_hit_testing(bool)` / `.z_index(z)`: hit region, hit opt-out, and sibling draw order.

## Lifecycle, Tasks & Identity (`LifecycleExt`)

- `.on_appear(action)`: runs once after the view mounts.
- `.on_disappear(action)`: runs once when the view unmounts.
- `.on_change(value, action)` / `.on_change_with(value, action, options)`: fires when a reactive value changes.
- `.task(future_fn)` / `.task_id(id, future_fn)`: runs a scoped async background task cancelled automatically on unmount or ID change.
- `.id(key)`: resets mounted identity and local state whenever `key` changes.

## Events, Gestures & Input (`EventExt`)

- **Pointer & clicks:** `.on_click(action)`, `.on_click_with(...)`, `.on_double_click(action)`, `.on_activate(action)`, `.on_pointer(handler)`, `.on_pointer_capture(handler)`, `.on_scroll(handler)`, `.on_scroll_capture(handler)`.
- **Hover:** `.on_hover_change(action)`, `.hovered(binding)`, `.on_hover_position(action)`, `.on_pointer_enter(action)`, `.on_pointer_leave(action)`, `.hover_delay(delay)`, `.hover_delay_with(...)`.
- **Keyboard & commands:** `.on_key(handler)`, `.on_key_capture(handler)`, `.on_key_press(key, action)`, `.on_key_press_capture(...)`, `.on_text_input(handler)`, `.on_text_input_capture(...)`, `.on_command(id, action)`, `.on_commands(handlers)`, `.key_context(ctx)`, `.plain_shortcuts(bool)`.
- **Gestures:** `.on_drag(...)`, `.on_long_press(...)`, `.on_magnify(...)`, `.on_rotate(...)`, `.on_two_finger_double_tap(...)`, `.recognize(gesture)`, `.recognize_with(...)`.
- **State & cursor:** `.disabled(bool)`, `.focusable(bool)`, `.focused(binding)`, `.pointer_style(style)`, `.window_drag_area()`, `.with_handler(handler)`.

## Focus & Focus Rings (`FocusExt`)

- `.focus_scope()` / `.focus_scope_with(|o| ...)`: creates a focus scope (`FocusScopeKey`) that restores prior focus on unmount.
- `.focus_trap()` / `.focus_trap_with(|o| ...)`: keeps Tab traversal inside a modal or panel.
- `.focus_visible(binding)`: observes keyboard focus visibility.
- `.focus_ring(style)` / `.focus_ring_with(|r| ...)`: customizes the focus ring for the subtree.

## Animation, Transitions & Matched Geometry

- `.transition(transition)` (`TransitionExt`): enter/exit transition inside `with_animation`, `If`, `ForEach`, or `Slot`.
- `.animation(animation, watching)` (`ImplicitAnimationExt`): implicitly animates layout moves and animatable properties when `watching` changes.
- `.animates_layout(bool)` (`LayoutAnimationExt`): opts a subtree out of enclosing layout animations.
- `.keyframe_animator(timeline)` / `.keyframe_animator_with(...)` / `.keyframe_animator_on(...)` / `.keyframe_animator_when(...)` (`KeyframeAnimatorExt`): multi-track keyframe timelines.
- `.matched_geometry(id, namespace)` / `.matched_geometry_with(...)` (`MatchedGeometryExt`): shared-element geometry morphing across views.

## Typography & Fonts (`FontExt`, `TextExt`)

- **`FontExt`:** `.font(font)`, `.font_weight(weight)`, `.foreground_style(style)`, `.italic(bool)`, `.monospaced_digits(bool)`, `.font_feature(feature)`, `.font_features(features)`.
- **`TextExt`:** `.line_spacing(pts)`, `.line_height(pts)`, `.line_height_multiple(mult)`, `.tracking(pts)`, `.truncation_mode(mode)`, `.line_limit(n)`, `.multiline_text_alignment(align)`, `.underline(...)`, `.strikethrough(...)`, `.dynamic_type_scale(scale)`, `.text_scale(scale)`, `.text_shadow(...)`, `.text_stroke(...)`, `.text_outline(...)`.

## Styling, Theming & Environment

- `.control_style(style)` (`ControlStyleExt`): sets a built-in style or `Any*Style` for all matching controls in the subtree.
- `.theme(theme)` / `.color_scheme(scheme)` / `.environment::<K>(val)` / `.environment_modifier(m)` / `.reduced_motion(bool)` / `.layout_direction(dir)` / `.safe_area_insets(insets)` (`EnvironmentExt`).
- `.tint(color)` (`TintExt`): accent color for controls inside the subtree.
- `.tokens(token_set)` (`TokensExt`): layers design token overrides.
- `.redacted(bool)` / `.unredacted()` / `.redaction_style(fill)` (`RedactedExt`): skeleton loading placeholders.

## Overlays, Popups & Menus

- `.popover(is_presented, content)` / `.popover_with(..., |o| ...)` (`PopoverExt`)
- `.sheet(is_presented, content)` / `.sheet_with(..., |o| ...)` (`SheetExt`)
- `.alert(is_presented, title, message, actions)` / `.alert_with(..., |o| ...)` (`AlertExt`)
- `.tooltip(text)` / `.tooltip_with(text, |o| ...)` / `.tooltip_view(content, |o| ...)` (`TooltipExt`)
- `.context_menu(menu)` / `.context_menu_with(menu, |o| ...)` (`ContextMenuExt`)
- `.floating(is_presented, content, options)` / `.floating_with(...)` (`FloatingExt`)
- `.floating_container()` (`FloatingContainerExt`): bounds floating content within this view rather than the whole window.

## Drag & Drop

- **In-app (`DraggableExt`, `DropDestinationExt`):** `.draggable(payload)` / `.draggable_with(...)` / `.draggable_from(...)`, `.drop_destination(on_drop)` / `.drop_destination_with(...)`.
- **OS files & text (`DropExt`):** `.on_drop(options)` / `.on_drop_with(|o| ...)`.

## Lists, Grids, Split Views & Scroll Children

- `.selection(binding)` / `.selection_with(binding, |o| ...)` (`SelectionExt`): row selection, `on_activate`, `row_style`, and `SelectionController`.
- `.grid_cell_columns(n)` / `.grid_cell_alignment(align)` / `.grid_column_alignment(align)` (`GridExt`).
- `.pane_size(binding)` / `.pane_visible(binding)` (`PaneExt`): split-view pane sizing and drag-to-close visibility.
- `.scroll_target()` (`ScrollExt`): snap boundary for `ScrollSnapBehavior::ViewAligned`.
- `.layout_value::<K>(value)` (`LayoutValueExt`): passes custom data to a `ContainerLayout`.

## Geometry & Size Observation

- `.on_size_change(action)` (`SizeObserverExt`): observes laid-out size in device pixels.
- `.coordinate_space(name)` / `.on_geometry_change(space, action)` / `.on_geometry_change_of(space, transform, action)` (`GeometryExt`): observes logical `Rect` across layout moves, resizes, and scroll.

## Accessibility (`AccessibilityExt`)

- `.accessibility_label(text)`
- `.accessibility_value(text)`
- `.accessibility_hint(text)`
- `.accessibility_role(role)`
- `.accessibility_live_region(live)` (`LiveRegion::Off`, `Polite`, `Assertive`; `.polite` / `.assertive` in `elg!`)
- `.accessibility_hidden(bool)`
- `.accessibility_element(...)`
- `.accessibility_action(kind, action)`

## Custom Modifiers & Link Handling

- `.modifier(view_modifier)` (`ViewModifierExt`)
- `.decoration_modifier(m)` / `.effect_modifier(m)` / `.event_modifier(m)` (`ModifierProtocolsExt`)
- `.open_url_handler(handler)` / `.open_in_new_window_handler(handler)` (`LinkExt`)

## Shape Modifiers (`ShapeExt` on `IntoShape`)

Shapes (`Rectangle`, `RoundedRectangle`, `Circle`, `Capsule`, `PathShape`, `CustomShape`) implement `ShapeExt`:

- `.fill(style)`
- `.stroke(paint, width)` / `.stroke_with(paint, |o| ...)` / `.stroke_styled(paint, stroke_style)`
- `.stroke_border(paint, width)` / `.stroke_border_styled(paint, stroke_style)`
- `.stroke_alignment(alignment)` / `.stroke_width(width)` / `.dash_phase(phase)` / `.paint_order(order)`
- `.trim(from, to)`
