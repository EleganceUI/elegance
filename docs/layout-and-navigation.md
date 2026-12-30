# Layout & Navigation

## Stacks, Flow, and Grids

- **Linear & layered stacks:** `VStack`, `HStack`, `ZStack`, and `Spacer` (which expands along its enclosing stack's axis). `separators` puts a view, such as a `Separator`, in each space between the children.
- **Wrapping flow layouts:** `HFlow(spacing, line_spacing, alignment, line_alignment)` and `VFlow` wrap children onto new lines or columns when they exceed the offered extent.
- **2D grids:**
  - `Grid` + `GridRow` aligns cells across columns; use `.grid_cell_columns(n)` and `.grid_cell_alignment(...)` (`Placement`) on any child cell.
  - `VGrid` and `HGrid` lay out dynamic `ForEach` items along `GridItem` tracks (`Fixed`, `Flexible`, `Adaptive`).
- **Virtualized lazy stacks:** `LazyVStack` and `LazyHStack` mount only visible `ForEach` items (plus overscan) inside a `ScrollView`, with any view between them as `separators`.
- **Custom layouts:** Implement `ContainerLayout` (or `CachedLayout`) and wrap children with `container(...)` / `cached_container(...)`, reading per-child metadata passed via `.layout_value::<K>(...)`. A layout can read state: when any that it read changes, the view is laid out again.

## How Large a View Is (`.frame`)

`.frame` gives a view a `width`, a `height`, or both. Each is a number of points or a `Length`:

- **`.fill`:** all that is offered.
- **`.hug`:** as long as the view would like to be, and no longer than there is room.
- **`.ideal`:** as long as the view would like to be, also where there is less room.
- **`.fraction(0.5)`:** that part of what is offered, and in a scroll view, along the axis that scrolls, of what shows of it.

A side without one is as long as the view makes itself in the room that it is offered.

`min_width`, `max_width`, `min_height` and `max_height` are limits, and only that: they make nothing fill. `ideal_width` and `ideal_height` take the place of what the view itself would like. All of these follow state. `alignment` says where a view sits in a frame that is larger than it, and is fixed.

```rust
use eleganceui::prelude::*;

#[component]
fn Results(rows: State<Vec<String>>, wide: State<f32>) -> impl IntoView {
    elg! {
        VStack(spacing: 8) {
            // All of the width, up to 600 points.
            Text("Results").frame(width: .fill, max_width: 600, alignment: .leading)

            // As high as its rows, and from 280 points on it scrolls.
            ScrollView {
                ForEach(rows, id: |row| row.clone()) { row in
                    Text(row.clone())
                }
            }
            .frame(height: .hug, max_height: 280)

            Rectangle().fill(.accent).frame(width: wide, height: 4)
        }
    }
}
```

In Rust the lengths are `Length::Fill`, `Length::Hug`, `Length::Ideal` and `Length::Fraction(0.5)`: `.frame(Length::Fill, 40)`, `.frame_with(|f| f.width(Length::Fill).max_width(600))`.

## Scrolling & Snap Behavior (`ScrollView`)

`ScrollView` supports vertical, horizontal, or two-axis scrolling (`ScrollAxes::Vertical`, `Horizontal`, `Both`), programmatic scroll control (`ScrollPosition`), metrics observation, and view-aligned snapping (`ScrollSnapBehavior::ViewAligned` + `.scroll_target()` on child views).

`fit` says how the view and content that is shorter than it share the room:

- **`.ideal`** (default): the view takes the room it is offered, and the content its ideal size.
- **`.fill`:** the content is offered all of the room, so a `Spacer()` in it can push what comes after it to the end. Content that is longer scrolls as ever.
- **`.hug`:** as `.fill`, and the view is only as long as its content until it runs out of room.

```rust
elg! {
    ScrollView(fit: .fill) {
        VStack {
            Text("At the top")
            Spacer()
            Text("At the bottom, or after the rest once it scrolls")
        }
    }
}
```

## Responsive & Geometry Primitives

- **`GeometryReader`:** Provides a `GeometryProxy` with the container's logical size and frames in any `CoordinateSpace`.
- **`.on_geometry_change(space, action)` & `.coordinate_space(name)` (`LayoutExt`):** Observe logical `Rect` changes across resizes, layout moves, and scrolling without inserting a sizing wrapper.
- **`.on_size_change(action)` (`LayoutExt`):** Observes laid-out size in device pixels (useful for backing buffers and `GpuImageView`).
- **`ViewThatFits`:** Picks the first candidate view that fits within the offered space.
- **`.container_relative_frame(axes)` (`LayoutExt`):** As long as what shows of the scroll view it is in, or a share of its columns: `.container_relative_frame(.horizontal, count: 3, spacing: 12)`.

## Split Views (`HSplitView`, `VSplitView`)

Draggable dividers between panes:

- **`.pane_size(binding)`** (`Placement`): persists and restores a pane's `Option<f32>` size (`None` uses its ideal size). Double-clicking a divider resets adjacent panes to their ideal sizes. Spare room goes to the pane with the highest `.layout_priority(...)`, and to the last of equals, so give your main pane a priority if it is not the last.
- **Limits:** `.pane_size(width, min: 140, max: 360)` is how far a divider can go. Both follow state, and count whatever the content can be. One that takes the room that is left has limits without a size of its own: `.pane_size(|| None, min: 480)`. A pane without them is no smaller than its content can be and grows only if its content fills. In a split view that has no room for the least of each, the panes give way in the order that they take spare room in, and a pane is cut off where its room ends.
- **`.pane_visible(binding)`** (`Placement`): makes a pane closable by dragging its divider well past its minimum size, reopens it if dragged back during the same drag, and restores its pre-close size when reopened. A change of the binding in `with_animation(...)` slides the pane out or in. A pane that is not visible stays mounted, with its state.

The shell of an app with a sidebar is an `HSplitView` with a list of `Link`s in one pane and the router's `Slot()` in the other (see `examples/split-view`).

```rust
use eleganceui::prelude::*;

#[component]
fn Workspace() -> impl IntoView {
    let sidebar_open = State::new(true);
    let sidebar_width = State::new(Some(220.0_f32));

    elg! {
        HSplitView {
            Text("Sidebar")
                .pane_size(sidebar_width, min: 140, max: 360)
                .pane_visible(sidebar_open)
            Text("Editor")
                .frame(width: .fill, height: .fill, min_width: 240)
        }
    }
}
```

## URL-Path Router (`Router`, `Slot`, `#[derive(Route)]`, `Navigator`)

The router is how an app navigates: its URL says which page is shown, and links, tabs, Back and deep links all go through it. It runs identically on desktop (in-memory history, mouse Back/Forward, `Alt+Left/Right` / `Cmd+[/]`, and `App::on_open_urls` deep links) and web (`HistoryMode::Path` with `base_path` or `HistoryMode::Hash` synced via `pushState` / `replaceState` / `popstate`).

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

- **Navigating programmatically:** Read the `Navigator` from `Environment::<RouterKey>::new().get()` (or pass a `Navigator` handle) for `.push(route)`, `.replace(route)`, `.back()`, `.forward()`, tracked `.current()`, `.can_go_back()`, `.can_go_forward()`, and query helpers (`.replace_query` and `.push_query`, which take one value, several or `None`, and `.query` and `.query_all`) that update the active view in place without remounting.
- **Guards:** Attach `.on_before_navigate(|req| ...)` returning `NavigateAnswer::Proceed`, `NavigateAnswer::Stay` (with `req.proceed()` for async confirmation), or `NavigateAnswer::Redirect(...)`. A guard is asked when the path changes, not when only the query or the hash does.

### Links & Active State

`Link("Projects", to: AppRoute::Projects { .. })` goes to a route, and its style can show that it is the current one (`LinkConfiguration::is_active()`). A link is active while the current page has its path and what it names of the query and the hash: a link to `/projects` is active on `/projects?q=x`. With `section: true` it is active on the pages below its own as well, such as `/projects/42`, which is what a sidebar wants. `Navigator` answers the same for your own views: `.is_active(&route)`, `.is_path_active(&route)` and `.is_section_active(&route)`.

### Tabs & Controls in the URL

A control can be bound to a query parameter, so that its value is in the URL, and reloading, sharing and deep links keep it:

```rust
use eleganceui::prelude::*;

#[derive(RouteParam, Clone, Copy, PartialEq, Default)]
enum SettingsTab {
    #[default]
    General,
    Audio,
}

#[component]
fn SettingsPage() -> impl IntoView {
    let nav = Environment::<RouterKey>::new().get();
    let tab = nav.query_binding::<SettingsTab>("tab");

    elg! {
        TabView(tab) {
            Tab(SettingsTab::General, "General") { Text("General") }
            Tab(SettingsTab::Audio, "Audio") { Text("Audio") }
        }
    }
}
```

- `nav.query_binding::<T>("key")` works for any control that takes a binding: tabs, pickers, toggles, search fields. The default of `T` leaves the parameter out of the URL. A change takes the place of the current history entry; `nav.push_query_binding` adds one, for Back to undo it. The page stays mounted.
- `#[derive(RouteParam)]` lets an enum of your own be a value in a URL, as a `#[query]` field, a path parameter or a query binding. A variant is its name in kebab-case, or what `#[param("...")]` says. (`#[derive(Route)]` is for the enum of the pages themselves.)
- Tabs that are pages of their own are a `TabBar` of `TabItem(to: route)` in a layout, above its `Slot()`. The bar stays mounted while the page changes. See [Controls & Styling](controls-and-styling.md).

### Back, Kept Pages & Swiping

- **Kept pages:** each `Slot` keeps the pages that Back returns to, with their state, and the scroll position of the scroll views in them. `Router::keep_pages(n)` says how many (default 10; 0 makes every page again). A page that is covered is not drawn, takes no input and is not in the accessibility tree. `nav.is_page_shown()` lets a page rest what it runs meanwhile, such as a video.
- **Swipe back:** two fingers to the right on a touch pad drag the page away and show the one below. The page goes on as fast as the fingers were when they are lifted. `Router::swipe_back(false)` turns it off.
- **Page slide:** `.transition(.page_slide)` on the `Router` or a `Slot` slides a page in over the one before, and out on Back. Outside of a router it is a transition like the others: `Transition::page_slide()` on the way there, and `.reversed()` of it back.
- **Where pages slide:** across all that is free around the `Slot`: over the padding around it, as far as the views beside it, such as a bar above it, and to the edge of the scroll view that it is in. A swipe back can begin anywhere there, also where the page has nothing. The `Slot` goes from the size of one page to that of the other on the way.
- **`Router::local("/")`:** a router for the steps inside a sheet, a popover or an inspector. Its history is its own: it is not in the address bar, sets no window title and takes no deep links.
- **`nav.title()`:** the title of the current route, for a title bar of your own.

## Multi-Window Applications

Desktop apps can open and manage multiple windows at runtime using `AppHandle` (read from `Environment<AppKey>` or inside `App` callbacks):

- `App::new().window(WindowDesc::new(...), RootView)` creates initial windows.
- `WindowDesc::new("Settings").size(520, 400).min_size(400.0, 300.0).max_size(720.0, f32::INFINITY)` limits how small and how large the user can make a window. An infinite length is no limit on that axis.
- `app.open_window(WindowDesc::new(...), || view)` opens additional windows dynamically and returns a `WindowHandle` (`set_title`, `focus`, `close`, `minimize`, `toggle_maximized`).
- Shared state (`Arc` / channels / UI-thread `State` created with `without_scope`) stays synchronized across windows, and each window can maintain its own `Router` and menu bar (see `examples/multi-window.rs`).
