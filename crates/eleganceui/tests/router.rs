//! End-to-end integration tests for URL-path routing using only the public `eleganceui` facade:
//! `#[derive(Route)]`, `#[component]`, `elg!`, `Router`, `Slot`, `Navigator`, `RouterKey`,
//! `Link::to` / `Link("...", to: ...)`, stacked layouts, `#[layout(none)]`, `#[layout(reset_to: ...)]`,
//! `#[nest]` + `#[child]`, `#[query]` / `#[query(default)]` / `Vec<T>`, `#[hash]`, `#[title]`,
//! `#[redirect]`, `#[fallback]`, catch-all `/..rest`, transitions, guards, and `UntypedRoute`.

use eleganceui::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

thread_local! {
    static COUNTERS: RefCell<Counters> = RefCell::new(Counters::default());
}

#[derive(Default, Clone)]
struct Counters {
    root_mounts: Rc<Cell<usize>>,
    workspace_mounts: Rc<Cell<usize>>,
    settings_mounts: Rc<Cell<usize>>,
    channel_mounts: Rc<Cell<usize>>,
    root_state: Rc<RefCell<Option<State<i32>>>>,
    workspace_state: Rc<RefCell<Option<State<i32>>>>,
    channel_state: Rc<RefCell<Option<State<i32>>>>,
    last_nav: Rc<RefCell<Option<Navigator>>>,
}

fn reset_counters() -> Counters {
    let counters = Counters::default();
    COUNTERS.with(|c| *c.borrow_mut() = counters.clone());
    counters
}

fn counters() -> Counters {
    COUNTERS.with(|c| c.borrow().clone())
}

#[component]
fn RootLayout() -> impl IntoView {
    let c = counters();
    c.root_mounts.set(c.root_mounts.get() + 1);
    let count = State::new(0);
    if c.root_state.borrow().is_none() {
        *c.root_state.borrow_mut() = Some(count);
    }

    let nav = Environment::<RouterKey>::new().get();
    *c.last_nav.borrow_mut() = Some(nav);

    elg! {
        VStack {
            Text("root:{count}")
            Link("Home", to: AppRoute::Home)
            Slot()
        }
    }
}

#[component]
fn WorkspaceLayout(workspace: String) -> impl IntoView {
    let c = counters();
    c.workspace_mounts.set(c.workspace_mounts.get() + 1);
    let local = State::new(5);
    if c.workspace_state.borrow().is_none() {
        *c.workspace_state.borrow_mut() = Some(local);
    }

    elg! {
        VStack {
            Text("ws:{workspace}:{local}")
            Slot().transition(Transition::slide()).animation(Animation::linear(0.25))
        }
    }
}

#[component]
fn SettingsLayout() -> impl IntoView {
    let c = counters();
    c.settings_mounts.set(c.settings_mounts.get() + 1);

    elg! {
        VStack {
            Text("settings-layout")
            Slot()
        }
    }
}

#[component]
fn MinimalLayout() -> impl IntoView {
    elg! {
        VStack {
            Text("minimal-layout")
            Slot()
        }
    }
}

#[component]
fn HomeView() -> impl IntoView {
    elg! { Text("view:home") }
}

#[component]
fn ChannelView(
    guild: String,
    channel: u64,
    q: String,
    tag: Vec<String>,
    section: Option<String>,
) -> impl IntoView {
    let c = counters();
    c.channel_mounts.set(c.channel_mounts.get() + 1);
    let local = State::new(7);
    if c.channel_state.borrow().is_none() {
        *c.channel_state.borrow_mut() = Some(local);
    }

    let tags = tag.join(",");
    let hash = section.unwrap_or_default();

    elg! {
        VStack {
            Text("channel:{guild}/{channel}?q={q}&tag={tags}#{hash}")
            Text("channel-local:{local}")
        }
    }
}

#[component]
fn SettingsGeneralView() -> impl IntoView {
    elg! { Text("settings:general") }
}

#[component]
fn SettingsProfileView() -> impl IntoView {
    elg! { Text("settings:profile") }
}

#[component]
fn SettingsPrintView() -> impl IntoView {
    elg! { Text("settings:print") }
}

#[component]
fn SettingsFocusView() -> impl IntoView {
    elg! { Text("settings:focus") }
}

#[component]
fn FilesView(rest: Vec<String>) -> impl IntoView {
    let joined = rest.join("/");
    elg! { Text("files:{joined}") }
}

#[component]
fn NotFoundView(path: String) -> impl IntoView {
    elg! { Text("not-found:{path}") }
}

#[derive(Route, Clone, PartialEq, Debug)]
#[layout(SettingsLayout)]
enum SettingsRoute {
    #[route("/general", view: SettingsGeneralView)]
    #[title("General Settings")]
    General,

    #[route("/profile", view: SettingsProfileView)]
    #[title("Profile Settings")]
    Profile,

    #[route("/print", view: SettingsPrintView)]
    #[layout(none)]
    #[title("Print Settings")]
    Print,

    #[route("/focus", view: SettingsFocusView)]
    #[layout(reset_to: MinimalLayout)]
    #[title("Focus Settings")]
    Focus,
}

#[derive(Route, Clone, PartialEq, Debug)]
#[layout(RootLayout)]
enum AppRoute {
    #[route("/", view: HomeView)]
    #[title("Home")]
    Home,

    #[route("/channels/:guild/:channel", view: ChannelView)]
    #[title(format!("Channel #{channel}"))]
    Channel {
        guild: String,
        channel: u64,
        #[query(default)]
        q: String,
        #[query]
        tag: Vec<String>,
        #[hash]
        section: Option<String>,
    },

    #[nest("/workspace/:workspace")]
    #[layout(WorkspaceLayout(workspace))]
    Workspace {
        workspace: String,
        #[child]
        route: SettingsRoute,
    },

    #[route("/legacy")]
    #[redirect(AppRoute::Home)]
    Legacy,

    #[route("/files/..rest", view: FilesView)]
    Files { rest: Vec<String> },

    #[fallback]
    #[route("/..path", view: NotFoundView)]
    NotFound { path: String },
}

struct RecordingWindow(RefCell<Vec<String>>);

impl WindowHost for RecordingWindow {
    fn close(&self) {}
    fn minimize(&self) {}
    fn toggle_maximized(&self) {}
    fn is_maximized(&self) -> bool {
        false
    }
    fn is_active(&self) -> bool {
        true
    }
    fn title_bar(&self) -> TitleBar {
        TitleBar::System
    }
    fn set_title(&self, title: &str) {
        self.0.borrow_mut().push(title.to_owned());
    }
}

fn labels_of(tree: &TreeRef, root: ElementId) -> Vec<String> {
    let access = build_accessibility_tree(tree, root, "App", Size::new(600.0, 400.0), None);
    access
        .nodes
        .into_iter()
        .filter(|n| !n.info.label.is_empty() && n.info.role != AccessRole::Window)
        .map(|n| n.info.label)
        .collect()
}

fn step_frame(tree: &TreeRef, root: ElementId) {
    flush_effects();
    let _anim = LayoutAnimationScope::new(take_flush_animation());
    let _ = build_frame(tree, root, Size::new(600.0, 400.0), 1.0, Color::WHITE);
}

#[test]
fn derive_route_round_trips_nested_params_queries_repeated_vecs_hash_and_rest() {
    let parsed = AppRoute::from_url(&UrlPath::parse(
        "/channels/rust/42?q=hello+world&tag=ui&tag=router#bottom",
    ))
    .expect("channel route parses");

    assert_eq!(
        parsed,
        AppRoute::Channel {
            guild: "rust".into(),
            channel: 42,
            q: "hello world".into(),
            tag: vec!["ui".into(), "router".into()],
            section: Some("bottom".into()),
        }
    );
    assert_eq!(
        parsed.to_url().to_string(),
        "/channels/rust/42?q=hello+world&tag=ui&tag=router#bottom"
    );
    assert_eq!(parsed.title().as_deref(), Some("Channel #42"));

    // Nested child route with parent param.
    let nested = AppRoute::from_url(&UrlPath::parse("/workspace/acme/profile")).unwrap();
    assert_eq!(
        nested,
        AppRoute::Workspace {
            workspace: "acme".into(),
            route: SettingsRoute::Profile,
        }
    );
    assert_eq!(nested.to_url().to_string(), "/workspace/acme/profile");
    assert_eq!(nested.title().as_deref(), Some("Profile Settings"));

    // Deep nested route with #[layout(none)] still parses nested URL and params.
    let print = AppRoute::from_url(&UrlPath::parse("/workspace/acme/print")).unwrap();
    assert_eq!(
        print,
        AppRoute::Workspace {
            workspace: "acme".into(),
            route: SettingsRoute::Print,
        }
    );
    let stack = print.layout_stack();
    assert!(stack.reset);
    assert!(stack.layers.is_empty());

    // Catch-all `/..rest`.
    let files = AppRoute::from_url(&UrlPath::parse("/files/docs/2026/spec.md")).unwrap();
    assert_eq!(
        files,
        AppRoute::Files {
            rest: vec!["docs".into(), "2026".into(), "spec.md".into()],
        }
    );
    assert_eq!(files.to_url().to_string(), "/files/docs/2026/spec.md");

    // Redirect target.
    let legacy = AppRoute::from_url(&UrlPath::parse("/legacy")).unwrap();
    assert_eq!(legacy.redirect(), Some(UrlPath::root()));
}

#[test]
fn derive_route_mounts_in_zero_boilerplate_router_with_stacked_layouts_and_resets() {
    let c = reset_counters();
    let history = MemoryHistory::new("/workspace/acme/general");
    let window = Rc::new(RecordingWindow(RefCell::new(Vec::new())));
    let mut env = EnvironmentValues::new();
    env.set::<WindowKey>(WindowRef::new(window.clone()));

    let tree = TreeRef::new();
    let view = elg! {
        Router::<AppRoute>()
            .history(Rc::new(history.clone()))
    }
    .into_view();
    let mount = Mount::new(&tree, &view, env);
    let root = mount.root();
    step_frame(&tree, root);

    // 3-level stacked layouts: RootLayout -> WorkspaceLayout -> SettingsLayout -> SettingsGeneralView.
    let labels = labels_of(&tree, root);
    assert!(labels.contains(&"root:0".to_owned()), "{labels:?}");
    assert!(labels.contains(&"ws:acme:5".to_owned()), "{labels:?}");
    assert!(labels.contains(&"settings-layout".to_owned()), "{labels:?}");
    assert!(
        labels.contains(&"settings:general".to_owned()),
        "{labels:?}"
    );
    assert_eq!(
        window.0.borrow().last().map(String::as_str),
        Some("General Settings")
    );

    // Mutate state in parent layouts, then swap sibling child route.
    c.root_state.borrow().unwrap().set(11);
    c.workspace_state.borrow().unwrap().set(22);
    step_frame(&tree, root);

    let nav = c.last_nav.borrow().clone().unwrap();
    nav.push(AppRoute::Workspace {
        workspace: "acme".into(),
        route: SettingsRoute::Profile,
    });
    step_frame(&tree, root);

    let labels = labels_of(&tree, root);
    assert!(labels.contains(&"root:11".to_owned()), "{labels:?}");
    assert!(labels.contains(&"ws:acme:22".to_owned()), "{labels:?}");
    assert!(
        labels.contains(&"settings:profile".to_owned()),
        "{labels:?}"
    );
    assert_eq!(c.root_mounts.get(), 1);
    assert_eq!(c.workspace_mounts.get(), 1);
    assert_eq!(c.settings_mounts.get(), 1);
    assert_eq!(
        window.0.borrow().last().map(String::as_str),
        Some("Profile Settings")
    );

    // Navigate to nested `#[layout(none)]` route: clears all 3 ancestor layouts!
    nav.push(AppRoute::Workspace {
        workspace: "acme".into(),
        route: SettingsRoute::Print,
    });
    step_frame(&tree, root);

    let labels = labels_of(&tree, root);
    assert_eq!(labels, vec!["settings:print".to_owned()]);
    assert_eq!(
        window.0.borrow().last().map(String::as_str),
        Some("Print Settings")
    );

    // Navigate to `#[layout(reset_to: MinimalLayout)]`: starts a fresh layout stack!
    nav.push(AppRoute::Workspace {
        workspace: "acme".into(),
        route: SettingsRoute::Focus,
    });
    step_frame(&tree, root);

    let labels = labels_of(&tree, root);
    assert!(labels.contains(&"minimal-layout".to_owned()), "{labels:?}");
    assert!(labels.contains(&"settings:focus".to_owned()), "{labels:?}");
    assert!(
        !labels.contains(&"settings-layout".to_owned()),
        "{labels:?}"
    );

    // Navigate to typed query route and update query params in place without remounting!
    nav.push(AppRoute::Channel {
        guild: "rust".into(),
        channel: 9,
        q: "first".into(),
        tag: vec!["a".into()],
        section: Some("top".into()),
    });
    step_frame(&tree, root);

    c.channel_state.borrow().unwrap().set(55);
    step_frame(&tree, root);

    // The layout that is shown now is another than the one that the resets covered.
    let nav = c.last_nav.borrow().clone().unwrap();

    nav.replace_query("q", "second");
    nav.replace_query_all("tag", ["x", "y"]);
    step_frame(&tree, root);

    let labels = labels_of(&tree, root);
    assert!(
        labels.contains(&"channel:rust/9?q=second&tag=x,y#top".to_owned()),
        "{labels:?}"
    );
    assert!(
        labels.contains(&"channel-local:55".to_owned()),
        "ChannelView state must persist across query update: {labels:?}"
    );
}

#[test]
fn render_block_router_and_untyped_router_work_in_elg_dsl() {
    let history = MemoryHistory::new("/files/a/b");
    let prefix = "custom";

    let tree = TreeRef::new();
    let view = elg! {
        Router::<AppRoute>()
            .history(Rc::new(history.clone()))
            .render(move |route| match route {
                AppRoute::Files { rest } => {
                    let path = rest.join("/");
                    elg! { Text("{prefix}:{path}") }
                }
                _ => elg! { Text("other") },
            })
    }
    .into_view();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    step_frame(&tree, mount.root());

    let labels = labels_of(&tree, mount.root());
    assert!(labels.contains(&"custom:a/b".to_owned()), "{labels:?}");

    // Untyped router escape hatch with `Router::<UntypedRoute> { route in ... }` block syntax!
    let untyped_history = MemoryHistory::new("/dynamic/42?mode=edit");
    let untyped_tree = TreeRef::new();
    let untyped_view = elg! {
        Router::<UntypedRoute> { route in
            Text(format!(
                "untyped:{}:{}",
                route.url().path(),
                route.url().query("mode").unwrap_or("")
            ))
        }
        .history(Rc::new(untyped_history.clone()))
    }
    .into_view();
    let untyped_mount = Mount::new(&untyped_tree, &untyped_view, EnvironmentValues::new());
    step_frame(&untyped_tree, untyped_mount.root());

    let untyped_labels = labels_of(&untyped_tree, untyped_mount.root());
    assert!(
        untyped_labels.contains(&"untyped:/dynamic/42:edit".to_owned()),
        "{untyped_labels:?}"
    );
}

#[derive(RouteParam, Clone, Copy, PartialEq, Debug, Default)]
enum Pane {
    #[default]
    General,
    DateAdded,
    #[param("hw")]
    Hardware,
}

#[derive(Route, Clone, PartialEq, Debug)]
#[layout(PagesLayout)]
enum PagesRoute {
    #[route("/pages/:pane", view: PaneView)]
    Page { pane: Pane },

    #[route("/settings", view: SettingsView)]
    Settings {
        #[query(default)]
        sort: Pane,
    },
}

/// A bar of tabs that are pages, over the page.
#[component]
fn PagesLayout() -> impl IntoView {
    elg! {
        VStack {
            TabBar(spacing: 4) {
                TabItem(to: PagesRoute::Page { pane: Pane::General }) { Text("General page") }
                TabItem(to: PagesRoute::Page { pane: Pane::Hardware }, replace: true) {
                    Text("Hardware page")
                }
                Spacer()
                Button("+", || {})
            }
            Slot()
        }
    }
}

#[component]
fn PaneView(pane: Pane) -> impl IntoView {
    elg! { Text(format!("{pane:?}")) }
}

/// Tabs whose selection is in the query.
#[component]
fn SettingsView(sort: Pane) -> impl IntoView {
    let _ = sort;
    let nav = Environment::<RouterKey>::new().get();

    elg! {
        TabView(nav.query_binding::<Pane>("pane")) {
            Tab(Pane::General, "General") { Text("general pane") }
            Tab(Pane::DateAdded, "Added") { Text("added pane") }
        }
    }
}

#[test]
fn an_enum_of_names_is_a_value_of_a_route() {
    let parse = |url: &str| PagesRoute::from_url(&UrlPath::parse(url));
    let hardware = PagesRoute::Page {
        pane: Pane::Hardware,
    };

    assert_eq!(parse("/pages/hw"), Some(hardware.clone()));
    assert_eq!(hardware.to_url().to_string(), "/pages/hw");
    assert_eq!(parse("/pages/hardware"), None);

    let sorted = PagesRoute::Settings {
        sort: Pane::DateAdded,
    };

    assert_eq!(sorted.to_url().to_string(), "/settings?sort=date-added");
    assert_eq!(parse("/settings?sort=date-added"), Some(sorted));

    // A default that is left out of a URL is read from one without it.
    let unsorted = PagesRoute::Settings {
        sort: Pane::General,
    };

    assert_eq!(unsorted.to_url().to_string(), "/settings");
    assert_eq!(parse("/settings"), Some(unsorted));
}

#[test]
fn tabs_are_pages_or_values_of_the_query() {
    let history = MemoryHistory::new("/pages/general");
    let tree = TreeRef::new();
    let view = elg! {
        Router::<PagesRoute>().history(Rc::new(history.clone()))
    }
    .into_view();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());

    step_frame(&tree, mount.root());

    let labels = labels_of(&tree, mount.root());

    assert!(labels.contains(&"Hardware page".to_owned()), "{labels:?}");
    assert!(labels.contains(&"General".to_owned()), "{labels:?}");

    history.simulate_external("/settings?pane=date-added", HistoryDirection::Forward);
    step_frame(&tree, mount.root());

    let labels = labels_of(&tree, mount.root());

    assert!(labels.contains(&"added pane".to_owned()), "{labels:?}");
    assert!(!labels.contains(&"general pane".to_owned()), "{labels:?}");
}
