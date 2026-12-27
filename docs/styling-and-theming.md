# Styling and Theming Contract (v1.0)

Elegance separates control behavior from appearance across three composable layers:
**Design Tokens**, **Semantic Themes**, and **Control Style Traits**.

All types described below are re-exported from `eleganceui` and `eleganceui::prelude::*`.

## 1. Design Tokens (`Tokens`, `TokenSet`, `TokensKey`)

Design tokens are named values resolved against the current `ColorScheme` (`Light` or `Dark`).

- **Token kinds (`TokenKind`)**: `Colour`, `Fill`, `Opacity`, `Length`, `FontSize`, `FontWeight`,
  and `Shadow`.
- **Reading tokens**: `EnvironmentValues::token_colour`, `token_opacity`, `token_length`,
  `token_font_size`, `token_font_weight`, and `token_shadow` perform tracked reads against both
  `TokensKey` and `ColorSchemeKey`.
- **Overriding tokens**: Apply `.tokens(set)` on any view subtree to layer a `TokenSet` over the
  outer tokens.
  - Built-in tokens must retain their `TokenKind` when overridden.
  - Application-specific tokens must start with the `app.` prefix (for example `app.brand.card`).
  - Use scheme helpers (`colour_schemes`, `opacity_schemes`, `length_schemes`, `fill_schemes`,
    `shadow_schemes`, or `token_schemes`) to define separate light and dark values.
- **v1.0 stability**: Shipped token names keep their `TokenKind` across minor versions.

## 2. Semantic Themes (`Theme`, `ThemeColors`, `BlurTokens`, `ColorScheme`)

`Theme` maps semantic UI roles (`ThemeColor` and `ThemeBlur`) for both `Light` and `Dark` schemes.

- `Theme::default()` derives a theme from `Tokens::shipped()`.
- `Theme::classic()` provides the built-in classic palette and blur radii.
- `Theme::from_tokens(&tokens)` builds a `Theme` from any `Tokens` layer.
- All fields on `Theme`, `ThemeColors`, and `BlurTokens` are public and `Copy`, allowing
  downstream crates to derive variants with struct update syntax.
- Subtree modifiers:
  - `.theme(theme)` sets `ThemeKey` (accepts static values or reactive `IntoProp<Theme>`).
  - `.color_scheme(scheme)` sets `ColorSchemeKey` (`.light` / `.dark` in `elg!`).
  - `.tint(color)` sets `TintKey` (active accent color for controls).
  - `.focus_ring(style)` / `.focus_ring_with(|s| ...)` merges `FocusRingStyle` overrides onto
    `FocusRingKey` (accepts static values or reactive closures).

## 3. Control Style Traits (`*Style` & `*Configuration`)

Every styleable control follows one uniform extension contract:

1. **Trait (`*Style: 'static`)**: Builds the control's visual body (`make_body`, or
   `make_track` / `make_fill` / `make_thumb` for sliders). Built-in controls own pointer handling,
   keyboard shortcuts, focus, accessibility, and state transitions; styles only draw.
2. **Configuration (`*Configuration: Clone`)**: Passed to the style method with public accessors
   for sub-views (`label()`, `content()`, `field()`, `items()`, etc.) and tracked state readers
   (`is_enabled()`, `is_hovered()`, `is_pressed()`, `is_focused()`, `is_open()`, `selected()`,
   etc.).
3. **Single-build rule**: `make_body` is called once per mount (or per popup open for floating
   panels) with the control's environment active. Always read reactive state inside `Prop`
   closures or reactive modifiers so only affected properties update when state changes.
4. **Installation**:
   - **Per-control**: Call the concrete control's inherent `.style(...)` builder (for example
     `Button("Save", save).style(BorderedButtonStyle)` or `TextField("Name", name).style(PlainTextFieldStyle)`).
     Because `.style(...)` is an inherent method returning `Self`, misplaced styles fail at compile
     time and control builders can be chained in any order. On `MenuButton`, use `.button_style(...)`
     for the trigger button and `.menu_style(...)` for the popup menu.
   - **Per-overlay / per-selection**: Pass `.style(...)` on `AlertOptions`, `PopoverOptions`,
     `SheetOptions`, `TooltipOptions`, or `ContextMenuOptions`, and `.row_style(...)` on
     `SelectionOptions`.
   - **Subtree-wide**: Apply `.control_style(...)` (from `ControlStyleExt`) on any view subtree.
     Pass any built-in style struct directly (for example `.control_style(BorderedButtonStyle)` or
     `.control_style(PlainRowStyle)`), or wrap a custom style in its `Any*Style` wrapper (for
     example `.control_style(AnyButtonStyle::new(MyButtonStyle))`), or set the `*StyleKey` directly
     via `.environment::<*StyleKey>(...)`.
   - **App-level menu bar**: `MenuBarStyle` is installed via `App::menu_bar_style` or
     `MenuBar::set_style`.

### Complete v1.0 Public Style Trait Matrix

| Control / Surface | Style Trait | Configuration Type(s) | Direct Setter | Subtree Key (`ControlStyle` / `.environment`) |
|---|---|---|---|---|
| `Button` | `ButtonStyle` | `ButtonConfiguration` | `Button::style` / `MenuButton::button_style` | `AnyButtonStyle` / `ButtonStyleKey` |
| `Checkbox` | `CheckboxStyle` | `CheckboxConfiguration` | `Checkbox::style` | `AnyCheckboxStyle` / `CheckboxStyleKey` |
| `ColorPicker` | `ColorPickerStyle` | `ColorPickerConfiguration` | `ColorPicker::style` | `AnyColorPickerStyle` / `ColorPickerStyleKey` |
| `ComboBox` | `ComboBoxStyle` | `ComboBoxConfiguration` | `ComboBox::style` | `AnyComboBoxStyle` / `ComboBoxStyleKey` |
| `DisclosureGroup` | `DisclosureGroupStyle` | `DisclosureGroupConfiguration` | `DisclosureGroup::style` | `AnyDisclosureGroupStyle` / `DisclosureGroupStyleKey` |
| `Link` | `LinkStyle` | `LinkConfiguration` | `Link::style` | `AnyLinkStyle` / `LinkStyleKey` |
| `NumberInput` | `NumberInputStyle` | `NumberInputConfiguration` | `NumberInput::style` | `AnyNumberInputStyle` / `NumberInputStyleKey` |
| `Picker` | `PickerStyle` | `PickerConfiguration` | `Picker::style` | `AnyPickerStyle` / `PickerStyleKey` |
| `Progress` | `ProgressStyle` | `ProgressConfiguration` | `Progress::style` | `AnyProgressStyle` / `ProgressStyleKey` |
| `RangeSlider` | `RangeSliderStyle` | `RangeSliderConfiguration` | `RangeSlider::style` | `AnyRangeSliderStyle` / `RangeSliderStyleKey` |
| Selectable rows | `RowStyle` | `RowConfiguration` | `SelectionOptions::row_style` | `AnyRowStyle` / `RowStyleKey` |
| `Slider` | `SliderStyle` | `SliderConfiguration` | `Slider::style` | `AnySliderStyle` / `SliderStyleKey` |
| `Stepper` | `StepperStyle` | `StepperConfiguration` | `Stepper::style` | `AnyStepperStyle` / `StepperStyleKey` |
| `Table` | `TableStyle` | `TableConfiguration` | `Table::style` | `AnyTableStyle` / `TableStyleKey` |
| `TabView` | `TabViewStyle` | `TabViewConfiguration` | `TabView::style` | `AnyTabViewStyle` / `TabViewStyleKey` |
| `Toggle` | `ToggleStyle` | `ToggleConfiguration` | `Toggle::style` | `AnyToggleStyle` / `ToggleStyleKey` |
| `TextField` / `TextArea` | `TextFieldStyle` | `TextFieldConfiguration` | `TextField::style` / `TextArea::style` | `AnyTextFieldStyle` / `TextFieldStyleKey` |
| `Alert` | `AlertStyle` | `AlertConfiguration` | `AlertOptions::style` | `AnyAlertStyle` / `AlertStyleKey` |
| `Popover` | `PopoverStyle` | `PopoverConfiguration` | `PopoverOptions::style` | `AnyPopoverStyle` / `PopoverStyleKey` |
| `Sheet` | `SheetStyle` | `SheetConfiguration` | `SheetOptions::style` | `AnySheetStyle` / `SheetStyleKey` |
| `Tooltip` | `TooltipStyle` | `TooltipConfiguration` | `TooltipOptions::style` | `AnyTooltipStyle` / `TooltipStyleKey` |
| `Menu` / `MenuButton` / context menu | `MenuStyle` | `MenuConfiguration`, `MenuItemConfiguration` | `Menu::style` / `MenuButton::menu_style` / `ContextMenuOptions::style` | `AnyMenuStyle` / `MenuStyleKey` |
| `MenuBar` / `MenuBarView` | `MenuBarStyle` | `MenuBarConfiguration`, `MenuBarTitleConfiguration` | `App::menu_bar_style` / `MenuBar::set_style` | (app-level) |
| `NavigationStack` | `NavigationStackStyle` | `NavigationStackConfiguration` | `NavigationStack::style` | `AnyNavigationStackStyle` / `NavigationStackStyleKey` |
