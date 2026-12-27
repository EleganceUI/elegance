# Controls, Overlays, Design Tokens, Themes & Style Traits

## Core Controls

- **`Button`:** Takes `IntoLabel` (text, reactive string, or view) + action. Built-in styles: `ProminentButtonStyle` (default), `BorderedButtonStyle`, `PlainButtonStyle`.
- **`Link`:** `Link::new(label, action)`, `Link::url(label, "https://...")` (interceptable via `.open_url_handler(...)`), and `Link::to(label, route)` for `Router` navigation (`LinkConfiguration::is_active()`). Styles: `DefaultLinkStyle`, `PlainLinkStyle`.
- **`Toggle` & `Checkbox`:** Bound to `Binding<bool>`. `Checkbox` supports `.mixed(bool)` for indeterminate state.
- **`Slider` & `RangeSlider`:** `f32` or `RangeInclusive<f32>` / `(f32, f32)` with keyboard navigation and `.on_editing_changed`.
- **`Stepper` & `NumberInput`:** Discrete/typed/scrubbed numeric controls (`f64`, `f32`, `i32`) with `.min()`, `.max()`, `.step()`, wrap, and custom formatter/parser.
- **`Picker`:** Typed option selection (`SegmentedPickerStyle`, `RadioPickerStyle`, `MenuPickerStyle`).
- **`ComboBox`:** Editable field paired with a filterable popup option list.
- **`ColorPicker`:** Swatch button with HSV square, hue/opacity sliders, and hex input.
- **`Progress`:** Determinate (`0.0..=1.0`) or indeterminate (`DefaultProgressStyle`, `LinearProgressStyle`, `CircularProgressStyle` with `.size`, `.line_width`, `.sweep`, `.period`).
- **`DisclosureGroup`:** Collapsible section (`Binding<bool>` or uncontrolled); collapsed body is not mounted until expanded.
- **`TabView`:** Tabs with `TabPlacement` (`Top`, `Bottom`, `Leading`, `Trailing`). Matches tabs by value across updates (preserving state/scroll/focus) and scrolls overflowing strips.
- **`Table`:** Virtualized multi-column table with sorting, draggable column resizing, and row selection.
- **`TextField` & `TextArea`:** Bound to `Binding<String>`. Supports `.line_limit(n)`, `.secure(true)`, `.read_only(true)`, `.max_length(n)`, `.selection(Binding<TextSelection>)`, `.on_submit(...)`, `.on_key(...)`, `.on_input_filter(...)`, and `.styler(|text| Vec<TextSpan>)`. Styles: `RoundedBorderTextFieldStyle`, `PlainTextFieldStyle`.
- **`Separator` & `WindowControls`:** Dividers and platform-matched custom titlebar buttons.

## Menus, Selectable Lists & Overlays

- **Menus (`Menu`, `MenuButton`, `MenuItem`, `Submenu`, `MenuBar`):** `MenuItem` and `Submenu` accept any `IntoLabel` view; custom item views can read `MenuItemHighlightedKey` and `MenuItemDestructiveKey` from the environment. `MenuButton` takes `.button_style(...)` and `.menu_style(...)`.
- **Selectable lists (`SelectionExt`):** Attach `.selection(binding)` / `.selection_with(binding, |o| ...)` to `VStack` or `LazyVStack` over `ForEach` for single (`State<Option<K>>`) or multi (`State<BTreeSet<K>>`) selection, keyboard nav, `on_activate`, `row_style(...)`, and `RowSelectedKey`.
- **Field-driven selection (`SelectionController`):** Pair `TextField::selection_controller(ctrl)` with `SelectionOptions::controller(ctrl)` for command palettes and search pickers. Caret stays in the field while Up/Down/PageUp/PageDown/Enter drive list selection, auto-scrolls `LazyVStack` rows, and exposes `active_descendant` (`aria-activedescendant`).
- **Floating overlays:**
  - `.popover(shown, content)` / `.popover_with(..., |o| ...)` (`PopoverExt`)
  - `.sheet(shown, content)` / `.sheet_with(..., |o| ...)` (`SheetExt`)
  - `.alert(shown, title, message, actions)` / `.alert_with(...)` (`AlertExt`, `AlertAction::new`/`cancel`/`destructive`)
  - `.tooltip(text)` / `.tooltip_with(...)` / `.tooltip_view(...)` (`TooltipExt`)
  - `.context_menu(menu)` / `.context_menu_with(..., |o| o.style(...))` (`ContextMenuExt`)
  - `.floating(shown, content, options)` (`FloatingExt`) and `.floating_container()` (`FloatingContainerExt`).

## Styling Architecture: Tokens, Theme & Control Styles

### 1. Design Tokens (`Tokens`, `TokenSet`, `TokensKey`)

- Kinds (`TokenKind`): `Colour`, `Fill`, `Opacity`, `Length`, `FontSize`, `FontWeight`, `Shadow`.
- Override on any subtree via `.tokens(set)`. Built-in overrides must preserve `TokenKind`; app-specific tokens must start with `app.` (e.g., `app.brand.card`).
- Use `colour_schemes`, `opacity_schemes`, `length_schemes`, `fill_schemes`, `shadow_schemes`, or `token_schemes` for light/dark variants.
- Read with `EnvironmentValues::token_colour`, `token_opacity`, `token_length`, `token_font_size`, `token_font_weight`, `token_shadow`.

### 2. Semantic Themes (`Theme`, `ThemeColors`, `BlurTokens`, `ColorScheme`)

- `Theme::default()` (from `Tokens::shipped()`), `Theme::classic()`, `Theme::from_tokens(&tokens)`. All fields are public and `Copy`.
- Subtree modifiers: `.theme(theme)`, `.color_scheme(.light | .dark)`, `.tint(color)`, `.focus_ring(style)` / `.focus_ring_with(|s| ...)`, `.redacted(bool)` / `.unredacted()`.

### 3. Direct `.style(...)` vs. Subtree `.control_style(...)`

- **Per-control:** Call inherent `.style(...)` directly on concrete controls (`Button("Save", save).style(ProminentButtonStyle)`). Returns `Self`; misplaced styles fail at compile time.
- **Subtree-wide:** Call `.control_style(...)` (`ControlStyleExt`) on a parent view. Built-in styles pass directly (`.control_style(BorderedButtonStyle)`); custom styles wrap in `Any*Style::new(MyStyle)` or use `.environment::<*StyleKey>(...)`.
- **Single-build rule:** `make_body` runs once per mount. Always read `cfg.is_enabled()`, `cfg.is_hovered()`, `cfg.is_pressed()`, `cfg.is_focused()`, etc. inside reactive closures/`Prop`s.

### Public Style Trait Matrix

| Control / Surface | Style Trait | Direct Setter | Subtree Wrapper / Key |
| --- | --- | --- | --- |
| `Button` | `ButtonStyle` | `Button::style` / `MenuButton::button_style` | `AnyButtonStyle` / `ButtonStyleKey` |
| `Checkbox` | `CheckboxStyle` | `Checkbox::style` | `AnyCheckboxStyle` / `CheckboxStyleKey` |
| `ColorPicker` | `ColorPickerStyle` | `ColorPicker::style` | `AnyColorPickerStyle` / `ColorPickerStyleKey` |
| `ComboBox` | `ComboBoxStyle` | `ComboBox::style` | `AnyComboBoxStyle` / `ComboBoxStyleKey` |
| `DisclosureGroup` | `DisclosureGroupStyle` | `DisclosureGroup::style` | `AnyDisclosureGroupStyle` / `DisclosureGroupStyleKey` |
| `Link` | `LinkStyle` | `Link::style` | `AnyLinkStyle` / `LinkStyleKey` |
| `NumberInput` | `NumberInputStyle` | `NumberInput::style` | `AnyNumberInputStyle` / `NumberInputStyleKey` |
| `Picker` | `PickerStyle` | `Picker::style` | `AnyPickerStyle` / `PickerStyleKey` |
| `Progress` | `ProgressStyle` | `Progress::style` | `AnyProgressStyle` / `ProgressStyleKey` |
| `RangeSlider` | `RangeSliderStyle` | `RangeSlider::style` | `AnyRangeSliderStyle` / `RangeSliderStyleKey` |
| Selectable rows | `RowStyle` | `SelectionOptions::row_style` | `AnyRowStyle` / `RowStyleKey` |
| `Slider` | `SliderStyle` | `Slider::style` | `AnySliderStyle` / `SliderStyleKey` |
| `Stepper` | `StepperStyle` | `Stepper::style` | `AnyStepperStyle` / `StepperStyleKey` |
| `Table` | `TableStyle` | `Table::style` | `AnyTableStyle` / `TableStyleKey` |
| `TabView` | `TabViewStyle` | `TabView::style` | `AnyTabViewStyle` / `TabViewStyleKey` |
| `Toggle` | `ToggleStyle` | `Toggle::style` | `AnyToggleStyle` / `ToggleStyleKey` |
| `TextField` / `TextArea` | `TextFieldStyle` | `TextField::style` / `TextArea::style` | `AnyTextFieldStyle` / `TextFieldStyleKey` |
| `Alert` | `AlertStyle` | `AlertOptions::style` | `AnyAlertStyle` / `AlertStyleKey` |
| `Popover` | `PopoverStyle` | `PopoverOptions::style` | `AnyPopoverStyle` / `PopoverStyleKey` |
| `Sheet` | `SheetStyle` | `SheetOptions::style` | `AnySheetStyle` / `SheetStyleKey` |
| `Tooltip` | `TooltipStyle` | `TooltipOptions::style` | `AnyTooltipStyle` / `TooltipStyleKey` |
| `Menu` / `MenuButton` / context menu | `MenuStyle` | `Menu::style` / `MenuButton::menu_style` / `ContextMenuOptions::style` | `AnyMenuStyle` / `MenuStyleKey` |
| `MenuBar` / `MenuBarView` | `MenuBarStyle` | `App::menu_bar_style` / `MenuBar::set_style` | App-level |
| `NavigationStack` | `NavigationStackStyle` | `NavigationStack::style` | `AnyNavigationStackStyle` / `NavigationStackStyleKey` |

## Upstream Documentation

- [Controls & Styling](https://github.com/EleganceUI/elegance/blob/main/docs/controls-and-styling.md)
- [Styling & Theming Contract](https://github.com/EleganceUI/elegance/blob/main/docs/styling-and-theming.md)
- Examples: [core-elements.rs](https://github.com/EleganceUI/elegance/blob/main/examples/core-elements.rs), [command-palette.rs](https://github.com/EleganceUI/elegance/blob/main/examples/command-palette.rs), [popover/main.rs](https://github.com/EleganceUI/elegance/blob/main/examples/popover/main.rs)
