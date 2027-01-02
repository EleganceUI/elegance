# View Modifiers Reference

View modifiers are in families, each a trait that `eleganceui::prelude::*` re-exports. The views of the framework (`Text`, `VStack`, `Button`, a `View`, ...) have all of them. Your own components have the ones you give them, as the next section says. The rest of the page groups every modifier by task, with the family it is in.

For styling an individual concrete control (such as `Button`, `TextField`, `Slider`, `Picker`, `TabView`, `Toggle`, `Checkbox`, `Progress`, `Table`, or `Menu`), call its inherent `.style(...)` method directly. For styling all matching controls in a subtree, use `.control_style(...)`.

## Modifiers of Your Components

A component has the modifiers that it derives. On a function, write the derive under `#[component]`:

```rust
use eleganceui::prelude::*;

// Every modifier.
#[component]
#[derive(ViewExt)]
fn Badge(text: String) -> impl IntoView {
    elg! { Text(text) }
}

// Two families, and nothing else.
#[component]
#[derive(LayoutExt, EventExt)]
fn Avatar(size: f32) -> impl IntoView {
    elg! { Circle().frame(size, size) }
}
```

| To give a component | Write |
|---|---|
| Every modifier | `#[derive(ViewExt)]` |
| Some families | `#[derive(LayoutExt, EventExt)]` |
| All but some families | `#[derive(ViewExt)]` `#[ext(except(EventExt))]` |
| Single modifiers | `#[derive(ViewExt)]` `#[ext(only(padding, on_click))]` |

The families are `LayoutExt`, `StyleExt`, `TextExt`, `EventExt`, `OverlayExt`, `AnimationExt`, `EnvironmentExt`, `LifecycleExt`, `AccessibilityExt` and `ModifierExt`. A modifier that a component does not have is a compile error that names the family to derive, wherever in the chain it is.

What a component says to the view it is in (`Placement`: its cell in a grid, its pane, its `.id(...)`, ...) is not derived. Every component has it. It can come before or after the modifiers of a family, but after the single modifiers of `#[ext(only(...))]`, which are methods of the component itself: `Avatar().padding(8).grid_cell_columns(2)`.

### Where They Go

Modifiers go around the component. To put them somewhere else, take them as a `ViewModifiers` and give them to a view with `.modifiers(...)`. `#[ext(...)]` on one names the families it takes, and one without takes the others:

```rust
use eleganceui::prelude::*;

#[component]
#[derive(ViewExt)]
fn Field(
    label: String,
    modifiers: ViewModifiers,
    #[ext(EventExt)] input: ViewModifiers,
) -> impl IntoView {
    elg! {
        VStack(alignment: .leading, spacing: 4) {
            Text(label)
            // `.on_click(...)` on a `Field` is for the box alone.
            RoundedRectangle(6).frame(height: 28).modifiers(input)
        }
        .modifiers(modifiers)
    }
}
```

A family that no `ViewModifiers` takes is an error, and so is an `#[ext(...)]` that names a family the component does not have. A `ViewModifiers` that the body forgets drops its modifiers. In a function the compiler warns of the unused variable; in a struct nothing does.

### Structs

A struct that implements `Component` takes the same derives, on the struct, with the `ViewModifiers` in its fields. A family can be written by hand too: it is one method, and all of the modifiers of the family come with it.

```rust
use eleganceui::prelude::*;

#[derive(Default)]
struct Field {
    input: ViewModifiers,
}

impl EventExt for Field {
    fn add_event(mut self, modifier: impl ModifierFn) -> Self {
        self.input.push(modifier);

        self
    }
}

impl Component for Field {
    fn body(&self) -> impl IntoView {
        elg! { RoundedRectangle(6).frame(height: 28).modifiers(self.input.clone()) }
    }
}
```

### Functions and Shared Looks

A function whose callers use modifiers on what it returns has `View` as its return type (`-> View`, with `.into_view()` at the end). On an `impl IntoView` nothing but `.into_view()` can be called.

A look that several views share is a value:

```rust
use eleganceui::prelude::*;

fn members() -> View {
    let panel = ViewModifiers::new().padding(16.0).background(Color::hex(0xF4F4F5));

    elg! {
        VStack(spacing: 12) {
            Text("Ada").modifiers(panel.clone())
            Text("Grace").modifiers(panel)
        }
    }
    .into_view()
}
```

## Layout & Sizing (`LayoutExt`)

- `.padding(length)` / `.padding_edges(edges, length)` / `.padding_insets(insets)` / `.padding_with(|p| ...)`
  In `elg!`: `.padding(16)`, `.padding(horizontal: 12, vertical: 8)`, `.padding(top: 4, leading: 8)`.
- `.frame(width, height)` / `.frame_with(|f| ...)`: how large a view is, as [How Large a View Is](layout-and-navigation.md#how-large-a-view-is-frame) says.
  In `elg!`: `.frame(width: 240)`, `.frame(width: .fill, alignment: .leading)`, `.frame(height: .hug, max_height: 280)`.
- `.pinned(.top)` / `.pinned(.bottom, inset: 8)`: stays in sight at an edge of the scroll view while the stack or `Section` that it is in is in sight. For a header, a sum below a list, or the first cell of a wide row. The rows of a lazy stack that do so are its `pinned_headers(|key| ...)`.
- `.container_relative_frame(...)`: a share of the columns or rows of a scroll view or container.
- `.aspect_ratio(ratio, mode)` / `.aspect_ratio_with(...)`: constrains width/height ratio (`ContentMode::Fit` or `Fill`).
- `.safe_area_padding(...)` / `.ignores_safe_area(...)`: respects or extends past display safe area insets.
- `.on_size_change(action)`: observes laid-out size in device pixels.
- `.coordinate_space(name)` / `.on_geometry_change(space, action)` / `.on_geometry_change_of(space, transform, action)`: observes logical `Rect` across layout moves, resizes, and scroll.

## Backgrounds, Overlays, Borders & Backdrop Blur (`StyleExt`)

- `.background(style)` / `.background_in(style, shape)`: fills behind the view with a `Color`, `ThemeColor`, gradient, or `ShapeStyle`.
- `.background_view(view)` / `.background_aligned(view, alignment)` / `.background_view_with(...)`: places any view behind this view.
- `.overlay(view)` / `.overlay_aligned(view, alignment)` / `.overlay_with(...)`: places any view in front of this view.
- `.border(style, width)` / `.border_with(style, width, |b| ...)`: strokes a border around the view, in a `shape`, along some `edges`, or in dashes. A width of `.hairline` is one pixel.
- `.outline(style, width)` / `.outline_with(...)`: draws an outer stroke outside the view bounds.
- `.mask(mask)` / `.mask_aligned(mask, alignment)` / `.mask_with(...)`: clips opacity to a shape or view mask.
- `.backdrop_blur(radius)` / `.backdrop_blur_in(radius, shape, options)` / `.backdrop_blur_with(radius, |b| ...)`: frosted-glass blur of content behind the view.

## Visual Effects, Clipping & Transforms (`StyleExt`)

- `.opacity(alpha)`: fades the view (`0.0..=1.0`).
- `.corner_radius(radii)` / `.corner_radius_with(radii, |c| ...)` (another radius for some corners, and `style: .continuous`) / `.clip_shape(shape)` / `.clipped()`: clips drawing and hit testing.
- `.shadow(shadow)` / `.shadow_with(...)` / `.inner_shadow(shadow)` / `.inner_shadow_with(...)`: drop and inner shadows.
- `.blur(radius)` / `.blur_with(...)`: Gaussian blur.
- `.offset(x, y)`: translates drawn position without moving layout position.
- `.rotation_effect(degrees)` / `.scale_effect(scale)` / `.scale_effect_xy(x, y)` / `.skew_effect(x, y)` / `.skew_x(deg)` / `.skew_y(deg)` / `.flip_horizontal()` / `.flip_vertical()` / `.transform_effect(transform)` / `.hit_test_transformed(bool)`: 2D transforms and optional transformed hit testing.
- `.color_filter(filter)` / `.brightness(v)` / `.contrast(v)` / `.saturation(v)` / `.grayscale(v)` / `.hue_rotation(deg)` / `.sepia(v)` / `.color_invert()` / `.color_invert_amount(v)` / `.color_multiply(color)` / `.luminance_to_alpha()`: GPU color filters.
- `.blend_mode(mode)` / `.compositing_group()`: offscreen layer blending.
- `.content_shape(shape)` / `.allows_hit_testing(bool)`: hit region and hit opt-out.
- `.tint(color)`: accent color for controls inside the subtree.
- `.redacted(bool)` / `.unredacted()` / `.redaction_style(fill)`: skeleton loading placeholders.

## Lifecycle & Tasks (`LifecycleExt`)

- `.on_appear(action)`: runs once after the view mounts.
- `.on_disappear(action)`: runs once when the view unmounts.
- `.on_change(value, action)` / `.on_change_with(value, action, options)`: fires when a reactive value changes.
- `.task(future_fn)` / `.task_id(id, future_fn)`: runs a scoped async background task cancelled automatically on unmount or ID change.

## Events, Gestures & Input (`EventExt`)

- **Pointer & clicks:** `.on_click(action)`, `.on_click_with(...)`, `.on_double_click(action)`, `.on_press(action)`, `.on_pointer(handler)`, `.on_pointer_capture(handler)`, `.on_scroll(handler)`, `.on_scroll_capture(handler)`.
- **Hover:** `.on_hover_change(action)`, `.hovered(binding)`, `.on_hover_position(action)`, `.on_pointer_enter(action)`, `.on_pointer_leave(action)`, `.hover_delay(delay)`, `.hover_delay_with(...)`.
- **Keyboard & commands:** `.on_key(handler)`, `.on_key_capture(handler)`, `.on_key_press(key, action)`, `.on_key_press_capture(...)`, `.on_text_input(handler)`, `.on_text_input_capture(...)`, `.on_command(id, action)`, `.on_commands(handlers)`, `.key_context(ctx)`, `.plain_shortcuts(bool)`.
- **Gestures:** `.on_drag(...)`, `.on_long_press(...)`, `.on_magnify(...)`, `.on_rotate(...)`, `.on_two_finger_double_tap(...)`, `.recognize(gesture)`, `.recognize_with(...)`.
- **State & cursor:** `.disabled(bool)`, `.focusable(bool)`, `.focused(binding)`, `.pointer_style(style)`, `.window_drag_area()`, `.with_handler(handler)`.

## Focus & Focus Rings (`EventExt`)

- `.focus_scope()` / `.focus_scope_with(|o| ...)`: creates a focus scope (`FocusScopeKey`) that restores prior focus on unmount, and keeps Tab traversal inside a modal or panel while `trap` is true.
- `.focus_visible(binding)`: observes keyboard focus visibility.
- `.focus_ring(style)` / `.focus_ring_with(|r| ...)`: customizes the focus ring for the subtree.

## Animation & Matched Geometry (`AnimationExt`)

- `.animation(animation, watching)`: implicitly animates layout moves and animatable properties when `watching` changes.
- `.animates_layout(bool)`: opts a subtree out of enclosing layout animations.
- `.keyframe_animator(timeline)` / `.keyframe_animator_with(timeline, |o| ...)`: multi-track keyframe timelines, played on mount, each time `trigger` changes, or while `active` is true.
- `.matched_geometry(id, namespace)` / `.matched_geometry_with(...)`: shared-element geometry morphing across views.

## Typography & Fonts (`TextExt`)

- **Font and color:** `.font(font)`, `.font_weight(weight)`, `.foreground_style(style)`, `.italic(bool)`, `.monospaced_digits(bool)`, `.font_feature(feature)`, `.font_features(features)`.
- **Lines and decoration:** `.line_spacing(pts)`, `.line_height(pts)`, `.line_height_multiple(mult)`, `.tracking(pts)`, `.truncation_mode(mode)`, `.truncation_tooltip(bool)` (text that was cut shows all of itself on hover, unless this is false), `.line_limit(n)`, `.multiline_text_alignment(align)`, `.underline(true, color: .danger, style: StrokeStyle::dashed(1.0, 3.0, 2.0))`, `.strikethrough(...)` with the same options, `.dynamic_type_scale(scale)`, `.text_scale(scale)`, `.text_shadow(...)`, `.text_stroke(...)`, `.text_outline(...)`.

## Styling, Theming & Environment (`EnvironmentExt`)

- `.control_style(style)`: sets a built-in style or `Any*Style` for all matching controls in the subtree.
- `.theme(theme)` / `.color_scheme(scheme)` / `.environment::<K>(val)` / `.environment_modifier(m)` / `.reduced_motion(bool)` / `.layout_direction(dir)` / `.safe_area_insets(insets)`.
- `.tokens(token_set)`: layers design token overrides.
- `.open_url_handler(handler)` / `.open_in_new_window_handler(handler)`: what links in the subtree do.

## Overlays, Popups & Menus (`OverlayExt`)

- `.popover(is_presented, content)` / `.popover_with(..., |o| ...)`
- `.menu(is_presented, menu)` / `.menu_with(..., |o| ...)`
- `.sheet(is_presented, content)` / `.sheet_with(..., |o| ...)`
- `.alert(is_presented, title, message, actions)` / `.alert_with(..., |o| ...)`
- `.tooltip(text)` / `.tooltip_with(text, |o| ...)` / `.tooltip_view(content, |o| ...)`
- `.context_menu(menu)` / `.context_menu_with(menu, |o| ...)`
- `.floating(is_presented, content, options)` / `.floating_with(...)`
- `.floating_container()`: bounds floating content within this view rather than the whole window.

## Drag & Drop (`EventExt`)

- **In-app:** `.draggable(payload)` / `.draggable_with(...)` / `.draggable_from(...)`, `.drop_destination(on_drop)` / `.drop_destination_with(...)`.
- **OS files & text:** `.on_drop(options)` / `.on_drop_with(|o| ...)`.

## Selection in Lists (`EventExt`)

- `.selection(binding)` / `.selection_with(binding, |o| ...)`: row selection, `on_activate`, `row_style`, and `SelectionController`.

## Placement in the Parent (`Placement`)

Every component has these, one that derives nothing included. On a component they stay around the modifiers that follow, so a `.padding(...)` after a `.layout_value(...)` does not hide it from the parent. Single modifiers, chosen with `#[ext(only(...))]`, are written before them.

- `.grid_cell_columns(n)` / `.grid_cell_alignment(align)` / `.grid_column_alignment(align)`: the cell of a `Grid`.
- `.pane_size(binding, min: .., max: ..)` / `.pane_visible(binding)`: split-view pane sizing within limits, and drag-to-close visibility.
- `.scroll_target()`: snap boundary for `ScrollSnapBehavior::ViewAligned`.
- `.layout_priority(priority)`: higher priority children are offered space first in stacks.
- `.layout_value::<K>(value)`: passes custom data to a `ContainerLayout`.
- `.z_index(z)`: sibling draw order.
- `.id(key)`: resets mounted identity and local state whenever `key` changes.
- `.transition(transition)`: enter/exit transition inside `with_animation`, `If`, `ForEach`, or `Slot`; `.transition(opacity: 0, rotation: -8, blur: 6)` is one of your own.

## Accessibility (`AccessibilityExt`)

- `.accessibility_label(text)`
- `.accessibility_value(text)`
- `.accessibility_hint(text)`
- `.accessibility_role(role)`
- `.accessibility_live_region(live)` (`LiveRegion::Off`, `Polite`, `Assertive`; `.polite` / `.assertive` in `elg!`)
- `.accessibility_hidden(bool)`
- `.accessibility_element(...)`
- `.accessibility_action(kind, action)`

## Custom Modifiers (`ModifierExt`)

- `.modifier(view_modifier)`: a `ViewModifier` of your own.
- `.modifiers(view_modifiers)`: a `ViewModifiers`, which is modifiers as a value.
- `.apply(|view| ...)`: inline transformation helper in a modifier chain.
- `.layout_modifier(modifier)`: a `LayoutModifier`, which takes part in layout. When state that it read changes, the view is laid out again.
- `.decoration_modifier(m)` / `.effect_modifier(m)` / `.event_modifier(m)`: one that adds a second view, changes how the view is drawn and hit, or handles its events.

A modifier with a name of its own, for every view, is a trait of your app that is implemented for all `V: IntoView`: its methods begin with `self.into_view()` and return a `View`.

## Shape Modifiers (`ShapeExt` on `IntoShape`)

Shapes (`Rectangle`, `RoundedRectangle`, `Circle`, `Capsule`, `PathShape`, `CustomShape`) implement `ShapeExt`:

- `.fill(style)`
- `.stroke(paint, width)` / `.stroke_with(paint, |o| ...)` / `.stroke_styled(paint, stroke_style)`
- `.stroke_border(paint, width)` / `.stroke_border_styled(paint, stroke_style)`
- `.stroke_alignment(alignment)` / `.stroke_width(width)` / `.dash_phase(phase)` / `.paint_order(order)`
- `.trim(from, to)`
