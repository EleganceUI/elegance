# Controls & Styling

All built-in controls own their interaction model (pointer, keyboard, focus, accessibility, and reactive state) while delegating visuals to swappable `*Style` traits.

## Styling Controls: Direct `.style(...)` vs Subtree `.control_style(...)`

- **Per-control (compile-time checked):** Call the concrete control's inherent `.style(...)` method. Because it returns `Self`, you can chain control builders in any order and misplaced styles fail at compile time:

```rust
use eleganceui::prelude::*;

elg! {
    VStack(spacing: 12) {
        Button("Save", save).style(ProminentButtonStyle)
        Button("Cancel", cancel).style(BorderedButtonStyle)
        Slider(volume).style(KnobSliderStyle::new()).min(0.0).max(100.0)
        TextField("Search", query).style(PlainTextFieldStyle)
    }
}
```

- **Subtree-wide:** Apply `.control_style(...)` (`EnvironmentExt`) on any enclosing view. Built-in styles pass directly; custom styles wrap in `Any*Style::new(...)` (or implement `ControlStyle`):

```rust
use eleganceui::prelude::*;

elg! {
    HStack(spacing: 8) {
        Button("Back", back)
        Button("Next", next)
    }
    .control_style(BorderedButtonStyle)
}
```

See [Styling & Theming Contract](styling-and-theming.md) for the complete matrix of all 24 `*Style` traits, `Theme`, `Tokens`, and `TokenSet`.

## Core Controls

- **`Button`:** Takes any `IntoLabel` (string, reactive string, or arbitrary view) and an action. Built-in styles: `ProminentButtonStyle` (default), `BorderedButtonStyle`, `PlainButtonStyle`.
- **`Link`:** Clickable link with `AccessRole::Link`. Supports `Link::new(label, action)`, `Link::url(label, "https://...")` (interceptable via `.open_url_handler(...)`), and `Link::to(label, route)` for URL `Router` navigation (exposing `LinkConfiguration::is_active()` for active link styling; `.section(true)` counts the pages below as well). Built-in styles: `DefaultLinkStyle`, `PlainLinkStyle`.
- **`Toggle` & `Checkbox`:** Bound to `Binding<bool>`. `Checkbox` also supports `.mixed(bool)` for indeterminate state.
- **`Slider` & `RangeSlider`:** Continuous or stepped sliders of a number of any type, or a `RangeInclusive` or pair of them, with keyboard navigation and `.on_editing_changed`. `axis: .vertical` turns them, with the smallest value at the bottom.
- **`Stepper` & `NumberInput`:** Discrete stepping and typed/scrubbed numeric fields of a number of any type with min/max/step/wrap and custom formatter/parser support.
- **`Picker`:** Selection among typed options (`SegmentedPickerStyle`, `RadioPickerStyle`, `MenuPickerStyle`).
- **`ComboBox`:** Editable text field paired with a filterable popup option list, which scrolls over its `max_height` (`240` unless set).
- **`ColorPicker`:** Swatch button with HSV square, hue/opacity sliders, and hex input.
- **`DatePicker`:** A day (`Date`, or `Option<Date>`, which can be cleared) on a button that opens a calendar, or the calendar in place (`CalendarDatePickerStyle`). `range` says which days it offers: `Date::today()..`, or a closure that follows state. `first_weekday`, `format` and `placeholder` adapt it to the language of the app.
- **`DateRangePicker`:** The first and the last day of a range (`RangeInclusive<Date>` or `(Date, Date)`, or an `Option` of them), chosen by its two ends in either order in the same calendar, with the options and the styles of `DatePicker`.
- **`Progress`:** Determinate (`0.0..=1.0`) or indeterminate progress indicator (`DefaultProgressStyle`, `LinearProgressStyle`, `CircularProgressStyle` with `.size`, `.line_width`, `.sweep`, `.period`).
- **`DisclosureGroup`:** Collapsible section (controlled via `Binding<bool>` or uncontrolled); collapsed content is not mounted until expanded.
- **`TabView`:** A bar of tabs with the content of the selected one, on any side (`TabPlacement`: `Top`, `Bottom`, `Leading`, `Trailing`). Matches tabs by value across updates so the open tab preserves its state, scroll position, and focus when other tabs are added, removed, or reordered. See [Tabs](#tabs-tabview-tabbar).
- **`TabBar` & `TabItem`:** The bar by itself, with any views in it and in its tabs.
- **`Table`:** Virtualized multi-column data table with sortable columns, draggable column resizing, and optional row selection. A `TableColumn` takes the lengths of a frame: `width: 110`, `.fraction(0.25)` of the table or `.fill` (the default, an even share of the rest), with `min_width` and `max_width` as the limits, also of a drag.
- **`Separator` & `WindowControls`:** Horizontal/vertical dividers and platform-matched custom titlebar buttons (`WindowControlsStyle`).

## Tabs (`TabView`, `TabBar`)

`TabView(selection) { Tab(value, "Label") { content } }` is the short form. It is made of a `TabBar`, which you can use by itself for tabs of your own:

```rust
use eleganceui::prelude::*;

#[derive(Clone, PartialEq)]
struct Doc {
    id: u32,
    title: String,
}

#[component]
fn DocTabs(docs: State<Vec<Doc>>, open: State<u32>) -> impl IntoView {
    let close = move |id: u32| docs.update(|docs| docs.retain(|doc| doc.id != id));
    let add = move || {
        docs.update(|docs| {
            let id = docs.iter().map(|doc| doc.id).max().map_or(1, |last| last + 1);

            docs.push(Doc { id, title: format!("Untitled {id}") });
        });
    };

    elg! {
        TabBar(open, spacing: 4, style: CardTabStyle) {
            ForEach(docs, id: |doc| doc.id) { doc in
                TabItem(doc.id, on_close: { let id = doc.id; move || close(id) }) {
                    Image("file-text")
                    Text(doc.title.clone())
                }
            }
            Button("+", add).style(PlainButtonStyle)
        }
    }
}
```

- **What is in it:** `TabBar` takes any views in any order: tabs, a `ForEach` of them, buttons, fields and spacers. It is as long as what is in it until it runs out of room, and scrolls then; a `Spacer()` makes it as long as it is offered. A button beside the bar, not in it, stays in sight while the tabs scroll.
- **How long it is:** `fit`, as in a [`ScrollView`](layout-and-navigation.md#scrolling--snap-behavior-scrollview). `TabBar` is `.hug` by default; `.fill` makes it as long as it is offered, for a style with a background or a line under all of the bar. The bar of a `TabView` is `.fill` by default; `.hug` makes it only as long as its tabs.
- **How wide a tab is:** as wide as what is in it. `min_tab_width: 80` and `max_tab_width: 200`, on a `TabBar` or a `TabView`, are limits for all of its tabs; a label that does not fit ends in an ellipsis.
- **What is in a tab:** any views. A button in a tab takes the presses on it, and the rest of the tab selects it. With `on_close`, a middle click and the Delete key close a tab too.
- **Keys:** the arrows, Home and End go from tab to tab.
- **What it selects:** a `State` or a `Binding`, a query parameter (`nav.query_binding`), or routes: `TabBar { TabItem(to: route) { .. } }` without a selection. See [Tabs & Controls in the URL](layout-and-navigation.md#tabs--controls-in-the-url).
- **How it looks:** `UnderlineTabStyle` (default), `PillTabStyle`, `CardTabStyle`, or a `TabStyle` of your own. `make_body` draws one tab from its `TabConfiguration` (`is_selected`, `is_hovered`, `is_pressed`, `is_focused`, `is_enabled`, `is_closable`, `close`; where `is_limited`, the body has to fill the width it is offered), and `make_bar` what is around the tabs. A style can be set on the bar, on one tab, or for a subtree with `.control_style(...)`.

## Rich Text (`Text`)

A `Text` can hold other views, which are laid out as part of what is written. A `Text` and a `Link` flow and wrap with the sentence, in the style of the text around them but for what they set themselves. Any other view is in the line as one piece, at its own size, with its text on the line's; a line grows for a view that is higher.

```rust
Text {
    Text("Build ")
    Text("succeeded").bold().foreground_style(.success)
    Text(" by ")
    UserPill(user: ada)
    Text(". ")
    Link("Inspect output", open_log)
}
.selectable(true)
```

Where the text is one string, `.format(...)` says what is different about parts of it. The function is given a `TextFormat`, which reads as a `&str`, and ranges are in bytes of it. It runs again when the text changes, or state that it reads, and the same function formats what is shown and what is edited:

```rust
fn message_format(text: &TextFormat) {
    for bold in find_bold(text) {
        text.style(bold, |t| t.bold());
    }

    for mention in find_mentions(text) {
        text.replace(mention.range, elg! { UserPill(user: mention.user) });
    }
}

Text(message).format(message_format)
TextArea("Message", draft).format(message_format)
```

- **`text.style(range, |t| ...)`:** Takes the modifiers of `Text`: font, weight, italic, foreground, `.highlight(color)`, tracking, underline and strikethrough. Styles of ranges that overlap add up, and the later one wins.
- **`text.replace(range, view)`:** Shows a view in the place of the range. The text stays what it is: what is copied, and what the binding of an input holds. In an input the range is one piece, which the caret goes around and Backspace deletes whole.
- **Links:** Reached with the keyboard and read as links. In a text the default style underlines the letters; a style of your own that adds something around the label makes the link one piece (`LinkConfiguration::is_in_text()` tells).
- **Selection:** `.selectable(true)` selects the whole, with the views in it.

## Text Input (`TextField` & `TextArea`)

- **`TextField`:** Single-line (or bounded multi-line via `.line_limit(n)`) input bound to `Binding<String>` with full platform editing shortcuts, IME composition, undo/redo, `.secure(true)`, `.read_only(true)`, `.max_length(n)`, `.selection(Binding<TextSelection>)`, `.on_submit(...)`, `.on_key(...)`, `.on_input_filter(...)`, and `.format(...)` to style parts of the text and show views in the place of others (see [Rich Text](#rich-text-text)).
- **`.live(false)`:** Sets the binding once somebody is done, for a name that others refer to, or a text that is read as something else: on Enter, before `.on_submit(...)`, and when the field is left, before the press that leaves it is heard. Nothing is set if nothing was typed, so a field that only has focus follows its binding and never writes an old text over a newer one. Escape gives up what was typed. The field shows what the binding makes of the text, so a binding that ignores a text refuses it.
- **`TextArea`:** Multi-line scrolling text editor sharing the same editing capabilities and `TextFieldStyle` (`RoundedBorderTextFieldStyle`, `PlainTextFieldStyle`). It takes the height it is offered; with `TextArea("Message", draft, min_lines: 3).frame(height: .hug, max_height: 200)` it starts at three lines, grows with its text and scrolls from 200 points on. A `TextField` with a `line_limit` takes `min_lines` too.

- **`.popover_at(at, content)`:** Shows a panel at a place in the text, while `at` (a `State<Option<usize>>` with a byte offset) holds one: suggestions for a mention or a command, below its first character. The panel follows the place as the text wraps and scrolls, goes above the line where there is no room below, and the field keeps focus. A press outside, or Escape, sets `at` to `None`. Takes the options of `.popover`, as in `.popover_at(at, content, padded: false)`.

```rust
TextArea("Message", draft)
    .popover_at(at_sign, move || elg! { Suggestions(draft: draft) })
```

## Menus & Custom Menu Items

- **`.menu(open, menu)` / `.menu_with(..., |o| ...)`:** Shows a menu near any view while `open` is true, so a button, a shortcut or other code can open it. A press outside, Escape or choosing an item closes it. Takes `edge`, `alignment`, `overflow`, `spacing`, `offset`, `dismiss`, `motion` and `style`, as in `.menu(open, menu, alignment: .end)`. To screen readers a `Button` with a menu is a popup button.

```rust
use eleganceui::prelude::*;

#[component]
fn FileButton() -> impl IntoView {
    let open = State::new(false);

    elg! {
        Button("File", move || open.toggle())
            .menu(open, || elg! {
                Menu {
                    MenuItem("New", || {})
                    MenuItem("Open…", || {})
                }
            })
    }
}
```

- **`Menu(max_height: 300) { .. }`:** the items scroll where they need more, and the arrow keys bring theirs into sight. It is the same for a menu, a submenu and a context menu.
- **`Menu`, `MenuItem`, `Submenu`:** Both `MenuItem` and `Submenu` accept any `IntoLabel` view (text, icons, badges, keycaps, avatars, or full `HStack` rows).
- Views inside a custom menu item can read `MenuItemHighlightedKey` and `MenuItemDestructiveKey` from the environment so their colors react to selection and destructive styling.
- `Menu::style(...)` sets the menu panel style; `.menu_with(..., |o| o.style(...))` and `.context_menu_with(..., |o| o.style(...))` style individual menus.
- **`MenuBar`:** Native screen/window menu bar on macOS and Windows, in-window bar elsewhere (`App::menu_bar`, `MenuBarStyle`).

## Selectable Lists & Field-Driven Selection (`EventExt`)

Attach `.selection(binding)` (or `.selection_with(binding, |o| ...)`) to a `VStack` or `LazyVStack` over a `ForEach`:

- Supports single selection (`State<Option<K>>`) and multi-selection (`State<BTreeSet<K>>`), keyboard navigation (Up/Down/PageUp/PageDown/Shift/Ctrl+A), `on_activate`, and per-selection `row_style(...)` (plus `RowSelectedKey` for custom rows).
- **Field-driven selection (`SelectionController`):** Connect a `TextField` or `TextArea` via `.selection_controller(controller)` and `SelectionOptions::controller(controller)` for command palettes and search pickers. Focus and the text caret remain in the field while Up, Down, Page Up, Page Down, and Enter drive the list, external selection updates scroll rows into view (including unmaterialized `LazyVStack` rows), and screen readers receive `active_descendant` (`aria-activedescendant` on web).

## Floating Overlays (`Popover`, `Sheet`, `Alert`, `Tooltip`)

- **`.popover(shown, content)` / `.popover_with(..., |o| ...)`:** Anchored panel with placement edge, alignment, overflow behavior, motion, and per-instance `o.style(...)`. A press outside and Escape close it, and so does its view going out of sight; `dismiss` says otherwise, for a menu too: `dismiss: FloatingDismiss::default().outside_click(false)` keeps the rest of the window usable while it is open, and with `.never` only the app closes it.
- **`.sheet(shown, content)` / `.sheet_with(..., |o| ...)`:** Window-modal dialog over a dimmed scrim with Escape/scrim dismissal and `o.style(...)`.
- **How large they are:** a popover and a sheet take `width`, `min_width`, `max_width`, `height`, `min_height` and `max_height` for what they show, as `.frame` does: `.sheet(shown, content, width: 420, max_height: 500)`. The space that the style puts around it comes on top.
- **`.alert(shown, title, message, actions)` / `.alert_with(..., |o| ...)`:** Confirmation/notice dialog with `AlertAction::new`, `cancel`, and `destructive` roles and `o.style(...)`.
- **`.tooltip(text)` / `.tooltip_with(..., |o| ...)` / `.tooltip_view(...)`:** Delayed hover hint with `o.style(...)`. It does not show while its text is empty or `o.enabled(...)` is false. Text that was cut with an ellipsis shows all of itself in such a hint by itself, where no view around it has one (`.truncation_tooltip(false)` turns that off).
- On desktop platforms with popup window support, popovers, tooltips, and menus open in lightweight popup windows that can extend beyond the parent window bounds; elsewhere (or inside `.floating_container()`) they render in the in-window floating layer.
