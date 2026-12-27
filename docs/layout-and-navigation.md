# Layout & Navigation

## Stacks, Flow, and Grids

- **Linear & layered stacks:** `VStack`, `HStack`, `ZStack`, and `Spacer` (which expands along its enclosing stack's axis).
- **Wrapping flow layouts:** `HFlow(spacing, line_spacing, alignment, line_alignment)` and `VFlow` wrap children onto new lines or columns when they exceed the offered extent.
- **2D grids:**
  - `Grid` + `GridRow` aligns cells across columns; use `.grid_cell_columns(n)` and `.grid_cell_alignment(...)` (`GridExt`) on any child cell.
  - `VGrid` and `HGrid` lay out dynamic `ForEach` items along `GridItem` tracks (`Fixed`, `Flexible`, `Adaptive`).
- **Virtualized lazy stacks:** `LazyVStack` and `LazyHStack` mount only visible `ForEach` items (plus overscan) inside a `ScrollView`, with optional `StackSeparators`.
- **Custom layouts:** Implement `ContainerLayout` (or `CachedLayout`) and wrap children with `container(...)` / `cached_container(...)`, reading per-child metadata passed via `.layout_value::<K>(...)`.

## Scrolling & Snap Behavior (`ScrollView`)

`ScrollView` supports vertical, horizontal, or two-axis scrolling (`ScrollAxes::Vertical`, `Horizontal`, `Both`), programmatic scroll control (`ScrollPosition`), metrics observation, and view-aligned snapping (`ScrollSnapBehavior::ViewAligned` + `.scroll_target()` on child views).

## Responsive & Geometry Primitives

- **`GeometryReader`:** Provides a `GeometryProxy` with the container's logical size and frames in any `CoordinateSpace`.
- **`.on_geometry_change(space, action)` & `.coordinate_space(name)` (`GeometryExt`):** Observe logical `Rect` changes across resizes, layout moves, and scrolling without inserting a sizing wrapper.
- **`.on_size_change(action)` (`SizeObserverExt`):** Observes laid-out size in device pixels (useful for backing buffers and `GpuImageView`).
- **`ViewThatFits`:** Picks the first candidate view that fits within the offered space.
- **Relative sizing:** `.relative_frame(...)` and `.container_relative_frame(...)` (`ViewExt`).

## Split Views (`HSplitView`, `VSplitView`, `NavigationSplitView`)

- **`HSplitView` & `VSplitView`:** Place draggable dividers between panes.
  - `.pane_size(binding)` (`PaneExt`): persists and restores a pane's `Option<f32>` size (`None` uses its ideal size). Double-clicking a divider resets adjacent panes to their ideal sizes. Spare room goes to the pane with the highest `.layout_priority(...)`, and to the last of equals, so give your main pane a priority if it is not the last.
  - `.pane_visible(binding)` (`PaneExt`): makes a pane closable by dragging its divider well past its minimum size, reopens it if dragged back during the same drag, and restores its pre-close size when reopened.
- **`NavigationSplitView`:** Two- or three-column master/detail shell with `ColumnWidth` constraints, animated `sidebar_visible` (`Binding<bool>` with drag-to-close/reopen support), and sidebar transitions.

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

## Stack Navigation (`NavigationStack`)

`NavigationStack` manages a `Binding<Vec<Route>>` stack with animated push/pop transitions (`PageTransition`), `Alt+Left` and touchpad swipe-back gestures, and customizable `NavigationStackStyle` (`PlainNavigationStackStyle`, `BarNavigationStackStyle`).

## URL-Path Router (`Router`, `Slot`, `#[derive(Route)]`, `Navigator`)

Elegance includes a full URL-path router that runs identically on desktop (in-memory history, mouse Back/Forward, `Alt+Left/Right` / `Cmd+[/]`, and `App::on_open_urls` deep links) and web (`HistoryMode::Path` with `base_path` or `HistoryMode::Hash` synced via `pushState` / `replaceState` / `popstate`).

### Defining Routes with `#[derive(Route)]`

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

Supported attributes include `#[route("...", view: ..., title: ...)]`, `#[nest("/prefix")]`, `#[child]` nested route enums, stacked `#[layout(...)]`, `#[layout(none)]` (clears inherited ancestor layouts while keeping nested URL matching and params), `#[layout(reset_to: ...)]`, `#[query]` / `#[query(default)]` / `#[query("name")]` / `Vec<T>` repeated query params, `#[hash]`, `#[title(...)]`, `#[redirect(...)]`, and `#[fallback]`.

### Stacked Layouts & `Slot`

Parent layouts stay mounted across sibling navigation (preserving local `State`, scroll position, and animations) and render `Slot()` where the child route swaps in:

```rust
use eleganceui::prelude::*;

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

- **Navigating programmatically:** Read the `Navigator` from `Environment::<RouterKey>::new().get()` (or pass a `Navigator` handle) for `.push(route)`, `.replace(route)`, `.back()`, `.forward()`, tracked `.current()`, `.can_go_back()`, `.can_go_forward()`, `.is_active(&route)`, and query helpers (`.replace_query`, `.push_query`, `.remove_query`, `.query`, `.query_all`) that update the active view in place without remounting.
- **Guards:** Attach `.on_before_navigate(|req| ...)` returning `NavigateAnswer::Proceed`, `NavigateAnswer::Stay` (with `req.proceed()` for async confirmation), or `NavigateAnswer::Redirect(...)`.
- **`NavigationStack` bridge:** Use `bind_navigation_stack` to keep a `NavigationStack`'s `Binding<Vec<R>>` synchronized with a URL router.

## Multi-Window Applications

Desktop apps can open and manage multiple windows at runtime using `AppHandle` (read from `Environment<AppKey>` or inside `App` callbacks):

- `App::new().window(WindowDesc::new(...), RootView)` creates initial windows.
- `app.open_window(WindowDesc::new(...), || view)` opens additional windows dynamically and returns a `WindowHandle` (`set_title`, `focus`, `close`, `minimize`, `toggle_maximized`).
- Shared state (`Arc` / channels / UI-thread `State` created with `without_scope`) stays synchronized across windows, and each window can maintain its own `Router` and menu bar (see `examples/multi-window.rs`).
