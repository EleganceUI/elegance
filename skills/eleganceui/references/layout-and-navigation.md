# Layout, Scrolling, Split Views, Routing & Multi-Window

## Stacks, Flow, Grids & Lazy Lists

- **Stacks:** `VStack`, `HStack`, `ZStack`, and `Spacer()` (expands along the enclosing stack axis).
- **Flow:** `HFlow(spacing, line_spacing, alignment, line_alignment)` and `VFlow` wrap children onto new lines/columns.
- **Grids:**
  - `Grid` + `GridRow` aligns cells across columns; use `.grid_cell_columns(n)`, `.grid_cell_alignment(...)`, and `.grid_column_alignment(...)` (`GridExt`).
  - `VGrid` / `HGrid` lay out dynamic `ForEach` items along `GridItem` tracks (`Fixed`, `Flexible`, `Adaptive`).
- **Virtualized lists:** `LazyVStack` and `LazyHStack` mount only visible `ForEach` rows (plus overscan) inside a `ScrollView`, with optional `StackSeparators`.
- **Custom layouts:** Implement `ContainerLayout` (or `CachedLayout`), wrap with `container(...)` / `cached_container(...)`, and read per-child metadata passed via `.layout_value::<K>(value)` (`LayoutValueExt`).

## Scrolling & Responsive Geometry

- **`ScrollView`:** Supports `ScrollAxes::Vertical`, `Horizontal`, `Both`, programmatic `ScrollPosition`, and view-aligned snapping (`ScrollSnapBehavior::ViewAligned` + `.scroll_target()` on children).
- **`GeometryReader`:** Exposes a `GeometryProxy` with logical container size and frames in any `CoordinateSpace`.
- **`.on_geometry_change(space, action)` / `.on_geometry_change_of(space, transform, action)` / `.coordinate_space(name)` (`GeometryExt`):** Observe logical `Rect` changes across resizes, moves, and scroll without adding a wrapper.
- **`.on_size_change(action)` (`SizeObserverExt`):** Observes laid-out size in device pixels (ideal for `GpuImageView` / backing buffers).
- **`ViewThatFits`:** Selects the first candidate child that fits in the offered space.
- **Relative sizing (`ViewExt`):** `.relative_frame(...)`, `.container_relative_frame(...)`, `.fixed_size()`, `.fixed_size_axes(axes)`, `.aspect_ratio(ratio, mode)`, `.layout_priority(priority)`.

## Split Views (`HSplitView`, `VSplitView`, `NavigationSplitView`)

- `.pane_size(binding)` (`PaneExt`): persists/restores `Option<f32>` pane size (`None` = ideal size; double-click divider resets to ideal). Spare space goes to the pane with the highest `.layout_priority(...)` (and to the last among equals—give your primary pane higher priority if it is not last).
- `.pane_visible(binding)` (`PaneExt`): enables drag-past-min-size to close and drag-back to reopen, restoring pre-close size.
- `NavigationSplitView`: 2- or 3-column master/detail layout with `ColumnWidth` constraints and animated `sidebar_visible` (`Binding<bool>`).

```rust
use eleganceui::prelude::*;

#[component]
fn Workspace() -> impl IntoView {
    let sidebar_open = State::new(true);
    let sidebar_width = State::new(Some(220.0_f32));

    elg! {
        HSplitView {
            Text("Sidebar")
                .frame(min_width: 140, max_width: 360)
                .pane_size(sidebar_width)
                .pane_visible(sidebar_open)
            Text("Editor")
                .frame(min_width: 240, max_width: .infinity, max_height: .infinity)
        }
    }
}
```

## NavigationStack & URL-Path Router

### `NavigationStack`

Manages a `Binding<Vec<Route>>` with animated `PageTransition`s, `Alt+Left` and swipe-back gestures, and `NavigationStackStyle` (`PlainNavigationStackStyle`, `BarNavigationStackStyle`). Bridge to a URL router with `bind_navigation_stack`.

### `Router`, `Slot`, `#[derive(Route)]` & `Navigator`

Runs identically on desktop (in-memory history, Back/Forward mouse buttons, `Alt+Left/Right` / `Cmd+[/]`, `App::on_open_urls` deep links) and web (`HistoryMode::Path` with `base_path`, or `HistoryMode::Hash`).

```rust
use eleganceui::prelude::*;

#[derive(Clone, PartialEq, Route)]
#[layout(AppShell)]
enum AppRoute {
    #[route("/", view: HomePage, title: "Home")]
    Home,

    #[route("/docs/:slug", view: DocPage)]
    Doc {
        slug: String,
        #[query(default)]
        page: u32,
        #[hash]
        section: Option<String>,
    },

    #[layout(none)]
    #[route("/print/:id", view: PrintPage)]
    Print { id: u64 },

    #[route("/old")]
    #[redirect(AppRoute::Home)]
    Old,

    #[fallback]
    #[route("/..rest", view: NotFoundPage)]
    NotFound { rest: Vec<String> },
}
```

Supported attributes: `#[route("...", view: ..., title: ...)]`, `#[nest("/prefix")]`, `#[child]`, `#[layout(...)]`, `#[layout(none)]`, `#[layout(reset_to: ...)]`, `#[query]` / `#[query(default)]` / `#[query("name")]` / `Vec<T>`, `#[hash]`, `#[title(...)]`, `#[redirect(...)]`, `#[fallback]`.

Parent layouts remain mounted across sibling routes and render `Slot()` where child views swap in:

```rust
#[component]
fn AppShell() -> impl IntoView {
    elg! {
        HStack {
            VStack(spacing: 8) {
                Link("Home", to: AppRoute::Home)
                Link("Guide", to: AppRoute::Doc {
                    slug: "intro".into(),
                    page: 1,
                    section: None,
                })
            }
            .padding(12)
            Slot()
                .transition_for(|dir| match dir {
                    NavigationDirection::Forward => Transition::slide_to(Edges::TRAILING),
                    NavigationDirection::Back => Transition::slide_to(Edges::LEADING),
                    NavigationDirection::Replace => Transition::opacity(),
                })
        }
    }
}
```

- **Programmatic navigation:** Read `Navigator` from `Environment::<RouterKey>::new().get()` for `.push(route)`, `.replace(route)`, `.back()`, `.forward()`, `.current()`, `.can_go_back()`, `.can_go_forward()`, `.is_active(&route)`, and in-place query helpers (`.replace_query`, `.push_query`, `.remove_query`, `.query`, `.query_all`).
- **Guards:** `.on_before_navigate(|req| ...)` returns `NavigateAnswer::Proceed`, `NavigateAnswer::Stay` (call `req.proceed()` after async confirmation), or `NavigateAnswer::Redirect(...)`.

## Multi-Window Applications

- Initial windows: `App::new().window(WindowDesc::new(...), RootView)`.
- Dynamic windows: Read `AppHandle` from `Environment<AppKey>` and call `app.open_window(WindowDesc::new(...), || view)` → returns `WindowHandle` (`set_title`, `focus`, `close`, `minimize`, `toggle_maximized`).
- Share reactive state across windows via `Arc`, channels, or UI-thread `State` created inside `without_scope`. Each window can own an independent `Router` and menu bar.

## Upstream Documentation

- [Layout & Navigation](https://github.com/EleganceUI/elegance/blob/main/docs/layout-and-navigation.md)
- Examples: [router.rs](https://github.com/EleganceUI/elegance/blob/main/examples/router.rs), [split-view/main.rs](https://github.com/EleganceUI/elegance/blob/main/examples/split-view/main.rs), [multi-window.rs](https://github.com/EleganceUI/elegance/blob/main/examples/multi-window.rs), [grids/main.rs](https://github.com/EleganceUI/elegance/blob/main/examples/grids/main.rs)
