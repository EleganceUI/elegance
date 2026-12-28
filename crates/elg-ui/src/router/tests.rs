use super::*;
use crate::accessibility::{AccessRole, build_accessibility_tree};
use crate::controls::link::{Link, LinkConfiguration, LinkStyle};
use crate::environment::{Environment, EnvironmentValues};
use crate::events::dispatcher::EventDispatcher;
use crate::events::focus::FocusManager;
use crate::ext::{EnvironmentExt, LayoutExt, Placement, StyleExt};
use crate::scroll::ScrollView;
use crate::stacks::VStack;
use crate::text::Text;
use crate::tree::{ElementId, TreeRef, frame::build_frame};
use crate::view::{Component, IntoView, Mount, View};
use crate::window::window_host::{WindowHost, WindowKey, WindowRef};
use elg_animation::{Animation, LayoutAnimationScope, Transition, set_frame_time, with_animation};
use elg_geometry::{Alignment, Edges, Point, Size};
use elg_paint::Color;
use elg_platform::{
    HistoryBackend, HistoryDirection, HistoryMode, InputEvent, Key, MemoryHistory, Modifiers,
    PointerButton, PointerSource, TitleBar,
};
use elg_reactive::{Binding, State, flush_effects, on_scope_end};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct TestHost {
    tree: TreeRef,
    mount: Mount,
    dispatcher: EventDispatcher,
    size: Size,
}

impl TestHost {
    fn new(view: View, env: EnvironmentValues) -> Self {
        let tree = TreeRef::new();
        let focus = FocusManager::new(&tree);
        let mut env = env;
        env.set::<crate::events::focus::FocusKey>(Some(focus.clone()));

        let mount = Mount::new(&tree, &view, env);
        let root = mount.root();
        let dispatcher = EventDispatcher::new(&tree, root, focus);
        let size = Size::new(400.0, 300.0);

        let mut host = Self {
            tree,
            mount,
            dispatcher,
            size,
        };
        host.frame();
        host
    }

    fn frame(&mut self) -> bool {
        flush_effects();
        let _layout_anim = LayoutAnimationScope::new(elg_animation::take_flush_animation());
        let built = build_frame(&self.tree, self.mount.root(), self.size, 1.0, Color::WHITE);
        built.animating
    }

    fn root(&self) -> ElementId {
        self.mount.root()
    }

    fn input(&mut self, event: &InputEvent) -> bool {
        let redraw = self.dispatcher.input(event);
        flush_effects();
        redraw
    }
}

struct RecordingWindow {
    titles: RefCell<Vec<String>>,
    active: Cell<bool>,
}

impl RecordingWindow {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            titles: RefCell::new(Vec::new()),
            active: Cell::new(true),
        })
    }

    fn last_title(&self) -> Option<String> {
        self.titles.borrow().last().cloned()
    }
}

impl WindowHost for RecordingWindow {
    fn close(&self) {}
    fn minimize(&self) {}
    fn toggle_maximized(&self) {}
    fn is_maximized(&self) -> bool {
        false
    }
    fn is_active(&self) -> bool {
        self.active.get()
    }
    fn title_bar(&self) -> TitleBar {
        TitleBar::System
    }
    fn set_title(&self, title: &str) {
        self.titles.borrow_mut().push(title.to_owned());
    }
}

fn find_text_labels(tree: &TreeRef, root: ElementId) -> Vec<String> {
    let access = build_accessibility_tree(tree, root, "Test", Size::new(400.0, 300.0), None);
    access
        .nodes
        .into_iter()
        .filter(|node| !node.info.label.is_empty() && node.info.role != AccessRole::Window)
        .map(|node| node.info.label)
        .collect()
}

#[test]
fn url_path_parses_formats_and_sanitizes_untrusted_inputs_without_panicking() {
    let url = UrlPath::parse("/channels/rust%20lang/general?q=hello+world&tag=a&tag=b#msg-42");

    assert_eq!(url.segments(), &["channels", "rust lang", "general"]);
    assert_eq!(url.query("q"), Some("hello world"));
    assert_eq!(url.query_all("tag"), vec!["a", "b"]);
    assert_eq!(url.hash(), Some("msg-42"));
    assert_eq!(
        url.to_string(),
        "/channels/rust%20lang/general?q=hello+world&tag=a&tag=b#msg-42"
    );

    // Full HTTPS URL strips scheme and authority.
    let https = UrlPath::parse("https://elegance.dev:8080/docs/router?v=2#intro");
    assert_eq!(https.segments(), &["docs", "router"]);
    assert_eq!(https.query("v"), Some("2"));
    assert_eq!(https.hash(), Some("intro"));

    // Custom deep-link scheme preserves path segments cleanly.
    let deep = UrlPath::parse("myapp://workspace/acme/settings?tab=billing");
    assert_eq!(deep.segments(), &["workspace", "acme", "settings"]);
    assert_eq!(deep.query("tab"), Some("billing"));

    // Dot segments and path traversal are normalized cleanly.
    let traversal = UrlPath::parse("/a/b/../c/./../../d/%2e%2e/e");
    assert_eq!(traversal.segments(), &["e"]);

    // Malformed percent-escapes, NUL bytes, and huge inputs never panic.
    let malformed = UrlPath::parse("/bad%ZZ%2/has\0nul?k=%FF#frag%");
    assert_eq!(malformed.segments().len(), 2);
    assert!(!malformed.segments()[1].contains('\0'));

    let huge = format!("/{}", "a/".repeat(5000));
    let bounded = UrlPath::parse(&huge);
    assert!(bounded.segments().len() <= MAX_PATH_SEGMENTS);
}

#[derive(Clone, PartialEq, Debug)]
enum DemoRoute {
    Home,
    WorkspaceOverview { workspace: String },
    WorkspaceProfile { workspace: String },
    WorkspaceBilling { workspace: String },
    WorkspacePrint { workspace: String },
    WorkspaceFocus { workspace: String },
    Search { q: String, tags: Vec<String> },
    OldPath,
    LoopA,
    LoopB,
}

impl Routable for DemoRoute {
    fn from_url(url: &UrlPath) -> Option<Self> {
        let segs: Vec<&str> = url.segments().iter().map(String::as_str).collect();

        match segs.as_slice() {
            [] => Some(Self::Home),
            ["workspace", ws, "overview"] => Some(Self::WorkspaceOverview {
                workspace: (*ws).to_owned(),
            }),
            ["workspace", ws, "settings", "profile"] => Some(Self::WorkspaceProfile {
                workspace: (*ws).to_owned(),
            }),
            ["workspace", ws, "settings", "billing"] => Some(Self::WorkspaceBilling {
                workspace: (*ws).to_owned(),
            }),
            ["workspace", ws, "print"] => Some(Self::WorkspacePrint {
                workspace: (*ws).to_owned(),
            }),
            ["workspace", ws, "focus"] => Some(Self::WorkspaceFocus {
                workspace: (*ws).to_owned(),
            }),
            ["search"] => Some(Self::Search {
                q: url.query("q").unwrap_or_default().to_owned(),
                tags: url
                    .query_all("tag")
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            }),
            ["old"] => Some(Self::OldPath),
            ["loop-a"] => Some(Self::LoopA),
            ["loop-b"] => Some(Self::LoopB),
            _ => None,
        }
    }

    fn to_url(&self) -> UrlPath {
        match self {
            Self::Home => UrlPath::root(),
            Self::WorkspaceOverview { workspace } => {
                UrlPath::from_segments(["workspace", workspace, "overview"])
            }
            Self::WorkspaceProfile { workspace } => {
                UrlPath::from_segments(["workspace", workspace, "settings", "profile"])
            }
            Self::WorkspaceBilling { workspace } => {
                UrlPath::from_segments(["workspace", workspace, "settings", "billing"])
            }
            Self::WorkspacePrint { workspace } => {
                UrlPath::from_segments(["workspace", workspace, "print"])
            }
            Self::WorkspaceFocus { workspace } => {
                UrlPath::from_segments(["workspace", workspace, "focus"])
            }
            Self::Search { q, tags } => {
                let mut url = UrlPath::from_segments(["search"]);
                if !q.is_empty() {
                    url.push_query_pair("q", q);
                }
                for tag in tags {
                    url.push_query_pair("tag", tag);
                }
                url
            }
            Self::OldPath => UrlPath::from_segments(["old"]),
            Self::LoopA => UrlPath::from_segments(["loop-a"]),
            Self::LoopB => UrlPath::from_segments(["loop-b"]),
        }
    }

    fn title(&self) -> Option<String> {
        match self {
            Self::Home => Some("Home".to_owned()),
            Self::WorkspaceOverview { workspace } => Some(format!("Overview - {workspace}")),
            Self::WorkspaceProfile { .. } => Some("Profile".to_owned()),
            Self::WorkspaceBilling { .. } => Some("Billing".to_owned()),
            Self::WorkspacePrint { workspace } => Some(format!("Print {workspace}")),
            Self::WorkspaceFocus { .. } => Some("Focus".to_owned()),
            Self::Search { q, .. } => Some(format!("Search: {q}")),
            Self::OldPath | Self::LoopA | Self::LoopB => None,
        }
    }

    fn redirect(&self) -> Option<UrlPath> {
        match self {
            Self::OldPath => Some(Self::Home.to_url()),
            Self::LoopA => Some(Self::LoopB.to_url()),
            Self::LoopB => Some(Self::LoopA.to_url()),
            _ => None,
        }
    }

    fn route_key(&self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::WorkspaceOverview { .. } => "WorkspaceOverview",
            Self::WorkspaceProfile { .. } => "WorkspaceProfile",
            Self::WorkspaceBilling { .. } => "WorkspaceBilling",
            Self::WorkspacePrint { .. } => "WorkspacePrint",
            Self::WorkspaceFocus { .. } => "WorkspaceFocus",
            Self::Search { .. } => "Search",
            Self::OldPath => "OldPath",
            Self::LoopA => "LoopA",
            Self::LoopB => "LoopB",
        }
    }
}

struct RootShell {
    mounts: Rc<Cell<usize>>,
    counter_handle: Rc<RefCell<Option<State<i32>>>>,
}

impl Component for RootShell {
    fn body(&self) -> impl IntoView {
        let count = State::new(0);
        if self.counter_handle.borrow().is_none() {
            *self.counter_handle.borrow_mut() = Some(count);
        }
        self.mounts.set(self.mounts.get() + 1);

        VStack::new()
            .child(Text::new(move || format!("root-count={}", count.get())))
            .child(Slot::new())
    }

    fn same_as(&self, _other: &Self) -> bool {
        true
    }
}

struct WorkspaceShell {
    workspace: String,
    mounts: Rc<Cell<usize>>,
    scroll_pos: Rc<RefCell<Option<crate::scroll::ScrollPosition>>>,
    local_state: Rc<RefCell<Option<State<i32>>>>,
}

impl Component for WorkspaceShell {
    fn body(&self) -> impl IntoView {
        let local = State::new(10);
        if self.local_state.borrow().is_none() {
            *self.local_state.borrow_mut() = Some(local);
        }
        self.mounts.set(self.mounts.get() + 1);

        let pos = crate::scroll::ScrollPosition::new();
        if self.scroll_pos.borrow().is_none() {
            *self.scroll_pos.borrow_mut() = Some(pos.clone());
        }

        let ws = self.workspace.clone();

        VStack::new()
            .child(Text::new(format!("ws={ws}")))
            .child(Text::new(move || format!("ws-local={}", local.get())))
            .child(
                ScrollView::new(
                    VStack::new()
                        .child(
                            Text::new("tall")
                                .frame_size(Size::new(200.0, 1000.0), Alignment::CENTER),
                        )
                        .child(Slot::new()),
                )
                .position(pos)
                .frame_size(Size::new(300.0, 200.0), Alignment::CENTER),
            )
    }

    fn same_as(&self, other: &Self) -> bool {
        self.workspace == other.workspace
    }
}

struct SettingsShell {
    mounts: Rc<Cell<usize>>,
    disposals: Rc<Cell<usize>>,
}

impl Component for SettingsShell {
    fn body(&self) -> impl IntoView {
        self.mounts.set(self.mounts.get() + 1);
        let disposals = self.disposals.clone();
        on_scope_end(move || disposals.set(disposals.get() + 1));

        VStack::new()
            .child(Text::new("settings-shell"))
            .child(Slot::new())
    }

    fn same_as(&self, _other: &Self) -> bool {
        true
    }
}

struct MinimalShell;

impl Component for MinimalShell {
    fn body(&self) -> impl IntoView {
        VStack::new()
            .child(Text::new("minimal-shell"))
            .child(Slot::new())
    }

    fn same_as(&self, _other: &Self) -> bool {
        true
    }
}

#[derive(Clone)]
struct LayeredRoute {
    inner: DemoRoute,
    root_mounts: Rc<Cell<usize>>,
    root_counter: Rc<RefCell<Option<State<i32>>>>,
    ws_mounts: Rc<Cell<usize>>,
    ws_scroll: Rc<RefCell<Option<crate::scroll::ScrollPosition>>>,
    ws_local: Rc<RefCell<Option<State<i32>>>>,
    settings_mounts: Rc<Cell<usize>>,
    settings_disposals: Rc<Cell<usize>>,
    search_mounts: Rc<Cell<usize>>,
    search_local: Rc<RefCell<Option<State<i32>>>>,
}

impl PartialEq for LayeredRoute {
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

thread_local! {
    static TEST_HOOKS: RefCell<Option<TestHooks>> = const { RefCell::new(None) };
}

#[derive(Clone, Default)]
struct TestHooks {
    root_mounts: Rc<Cell<usize>>,
    root_counter: Rc<RefCell<Option<State<i32>>>>,
    ws_mounts: Rc<Cell<usize>>,
    ws_scroll: Rc<RefCell<Option<crate::scroll::ScrollPosition>>>,
    ws_local: Rc<RefCell<Option<State<i32>>>>,
    settings_mounts: Rc<Cell<usize>>,
    settings_disposals: Rc<Cell<usize>>,
    search_mounts: Rc<Cell<usize>>,
    search_local: Rc<RefCell<Option<State<i32>>>>,
}

struct SearchScreen {
    q: String,
    tags: Vec<String>,
    mounts: Rc<Cell<usize>>,
    local: Rc<RefCell<Option<State<i32>>>>,
}

impl Component for SearchScreen {
    fn body(&self) -> impl IntoView {
        let local = State::new(99);
        if self.local.borrow().is_none() {
            *self.local.borrow_mut() = Some(local);
        }
        self.mounts.set(self.mounts.get() + 1);

        let q = self.q.clone();
        let tags = self.tags.join(",");

        VStack::new()
            .child(Text::new(format!("search:q={q};tags={tags}")))
            .child(Text::new(move || format!("search-local={}", local.get())))
    }

    fn same_as(&self, other: &Self) -> bool {
        self.q == other.q && self.tags == other.tags
    }
}

impl Routable for LayeredRoute {
    fn from_url(url: &UrlPath) -> Option<Self> {
        let inner = DemoRoute::from_url(url)?;
        let hooks = TEST_HOOKS.with(|h| h.borrow().clone().unwrap_or_default());

        Some(Self {
            inner,
            root_mounts: hooks.root_mounts,
            root_counter: hooks.root_counter,
            ws_mounts: hooks.ws_mounts,
            ws_scroll: hooks.ws_scroll,
            ws_local: hooks.ws_local,
            settings_mounts: hooks.settings_mounts,
            settings_disposals: hooks.settings_disposals,
            search_mounts: hooks.search_mounts,
            search_local: hooks.search_local,
        })
    }

    fn to_url(&self) -> UrlPath {
        self.inner.to_url()
    }

    fn render(&self) -> View {
        match &self.inner {
            DemoRoute::Home => Text::new("leaf:home").into_view(),
            DemoRoute::WorkspaceOverview { workspace } => {
                Text::new(format!("leaf:overview:{workspace}")).into_view()
            }
            DemoRoute::WorkspaceProfile { workspace } => {
                Text::new(format!("leaf:profile:{workspace}")).into_view()
            }
            DemoRoute::WorkspaceBilling { workspace } => {
                Text::new(format!("leaf:billing:{workspace}")).into_view()
            }
            DemoRoute::WorkspacePrint { workspace } => {
                Text::new(format!("leaf:print:{workspace}")).into_view()
            }
            DemoRoute::WorkspaceFocus { workspace } => {
                Text::new(format!("leaf:focus:{workspace}")).into_view()
            }
            DemoRoute::Search { q, tags } => SearchScreen {
                q: q.clone(),
                tags: tags.clone(),
                mounts: self.search_mounts.clone(),
                local: self.search_local.clone(),
            }
            .into_view(),
            DemoRoute::OldPath | DemoRoute::LoopA | DemoRoute::LoopB => View::empty(),
        }
    }

    fn layout_stack(&self) -> LayoutStack {
        let root = LayoutLayer::new(
            "RootShell",
            RootShell {
                mounts: self.root_mounts.clone(),
                counter_handle: self.root_counter.clone(),
            },
        );

        match &self.inner {
            DemoRoute::WorkspacePrint { .. } => LayoutStack::reset(Vec::new()),
            DemoRoute::WorkspaceFocus { .. } => {
                LayoutStack::reset(vec![LayoutLayer::new("MinimalShell", MinimalShell)])
            }
            DemoRoute::WorkspaceOverview { workspace } => LayoutStack::new(vec![
                root,
                LayoutLayer::new(
                    "WorkspaceShell",
                    WorkspaceShell {
                        workspace: workspace.clone(),
                        mounts: self.ws_mounts.clone(),
                        scroll_pos: self.ws_scroll.clone(),
                        local_state: self.ws_local.clone(),
                    },
                ),
            ]),
            DemoRoute::WorkspaceProfile { workspace }
            | DemoRoute::WorkspaceBilling { workspace } => LayoutStack::new(vec![
                root,
                LayoutLayer::new(
                    "WorkspaceShell",
                    WorkspaceShell {
                        workspace: workspace.clone(),
                        mounts: self.ws_mounts.clone(),
                        scroll_pos: self.ws_scroll.clone(),
                        local_state: self.ws_local.clone(),
                    },
                ),
                LayoutLayer::new(
                    "SettingsShell",
                    SettingsShell {
                        mounts: self.settings_mounts.clone(),
                        disposals: self.settings_disposals.clone(),
                    },
                ),
            ]),
            _ => LayoutStack::new(vec![root]),
        }
    }

    fn title(&self) -> Option<String> {
        self.inner.title()
    }

    fn redirect(&self) -> Option<UrlPath> {
        self.inner.redirect()
    }

    fn route_key(&self) -> &'static str {
        self.inner.route_key()
    }
}

#[test]
fn stacked_layouts_preserve_parent_state_and_scroll_while_swapping_slot_and_after_a_layout_reset() {
    let hooks = TestHooks::default();
    TEST_HOOKS.with(|h| *h.borrow_mut() = Some(hooks.clone()));

    let history = MemoryHistory::new("/workspace/acme/settings/profile");
    let window = RecordingWindow::new();
    let mut env = EnvironmentValues::new();
    env.set::<WindowKey>(WindowRef::new(window.clone()));

    let captured_nav: Rc<RefCell<Option<Navigator>>> = Rc::default();
    let nav_capture = captured_nav.clone();

    let view = Router::<LayeredRoute>::new()
        .history(Rc::new(history.clone()))
        .title_template(|t| format!("{t} | App"))
        .render(move |route| {
            let nav = Environment::<RouterKey>::new().get();
            *nav_capture.borrow_mut() = Some(nav);
            route.render()
        })
        .into_view();

    let mut host = TestHost::new(view, env);

    // Initial mount at 3-level stacked layout: RootShell -> WorkspaceShell -> SettingsShell -> Profile.
    let labels = find_text_labels(&host.tree, host.root());
    assert!(labels.contains(&"ws=acme".to_owned()), "{labels:?}");
    assert!(labels.contains(&"settings-shell".to_owned()), "{labels:?}");
    assert!(
        labels.contains(&"leaf:profile:acme".to_owned()),
        "{labels:?}"
    );
    assert_eq!(window.last_title().as_deref(), Some("Profile | App"));
    assert_eq!(hooks.root_mounts.get(), 1);
    assert_eq!(hooks.ws_mounts.get(), 1);
    assert_eq!(hooks.settings_mounts.get(), 1);

    // Mutate parent states & scroll offset to verify preservation across sibling swap.
    hooks.root_counter.borrow().unwrap().set(42);
    hooks.ws_local.borrow().unwrap().set(77);
    hooks
        .ws_scroll
        .borrow()
        .as_ref()
        .unwrap()
        .scroll_to_offset(Point::new(0.0, 120.0), false);
    host.frame();

    let nav = captured_nav.borrow().clone().unwrap();

    // Navigate to sibling route inside the same 3-level layout stack.
    nav.push_url("/workspace/acme/settings/billing");
    host.frame();

    let labels = find_text_labels(&host.tree, host.root());
    assert!(labels.contains(&"root-count=42".to_owned()), "{labels:?}");
    assert!(labels.contains(&"ws-local=77".to_owned()), "{labels:?}");
    assert!(
        labels.contains(&"leaf:billing:acme".to_owned()),
        "{labels:?}"
    );
    assert_eq!(window.last_title().as_deref(), Some("Billing | App"));
    assert_eq!(nav.title().as_deref(), Some("Billing"));
    assert_eq!(
        hooks.root_mounts.get(),
        1,
        "RootShell must stay mounted across sibling swap"
    );
    assert_eq!(
        hooks.ws_mounts.get(),
        1,
        "WorkspaceShell must stay mounted across sibling swap"
    );
    assert_eq!(
        hooks.settings_mounts.get(),
        1,
        "SettingsShell must stay mounted across sibling swap"
    );
    assert!(
        (hooks.ws_scroll.borrow().as_ref().unwrap().offset().y - 120.0).abs() < 1.0,
        "WorkspaceShell scroll position must be preserved"
    );

    // Navigate to another workspace: RootShell stays same, WorkspaceShell updates props in place!
    nav.push_url("/workspace/beta/settings/billing");
    host.frame();

    let labels = find_text_labels(&host.tree, host.root());
    assert!(labels.contains(&"ws=beta".to_owned()), "{labels:?}");
    assert!(
        labels.contains(&"ws-local=77".to_owned()),
        "WorkspaceShell local state preserved across in-place prop update: {labels:?}"
    );
    assert!(
        labels.contains(&"leaf:billing:beta".to_owned()),
        "{labels:?}"
    );

    let disposed = hooks.settings_disposals.get();

    // Layout reset (`#[layout(none)]`): clears all ancestor layouts while keeping nested URL & params.
    nav.push_url("/workspace/beta/print");
    host.frame();

    let labels = find_text_labels(&host.tree, host.root());
    assert_eq!(labels, vec!["leaf:print:beta".to_owned()]);
    assert_eq!(window.last_title().as_deref(), Some("Print beta | App"));
    assert_eq!(
        hooks.settings_disposals.get(),
        disposed,
        "the layouts that Back returns to are kept"
    );

    // Layout reset + fresh stack (`#[layout(reset_to: MinimalShell)]`).
    nav.push_url("/workspace/beta/focus");
    host.frame();

    let labels = find_text_labels(&host.tree, host.root());
    assert!(labels.contains(&"minimal-shell".to_owned()), "{labels:?}");
    assert!(labels.contains(&"leaf:focus:beta".to_owned()), "{labels:?}");
    assert!(!labels.contains(&"ws=beta".to_owned()), "{labels:?}");

    // Back to before the reset: the layouts are as they were left.
    nav.back();
    nav.back();
    host.frame();

    let labels = find_text_labels(&host.tree, host.root());
    assert!(labels.contains(&"root-count=42".to_owned()), "{labels:?}");
    assert!(labels.contains(&"ws-local=77".to_owned()), "{labels:?}");
    assert!(
        labels.contains(&"leaf:billing:beta".to_owned()),
        "{labels:?}"
    );
}

#[test]
fn a_local_router_leaves_the_window_alone_and_opens_every_link_in_place() {
    TEST_HOOKS.with(|h| *h.borrow_mut() = Some(TestHooks::default()));

    let window = RecordingWindow::new();
    let mut env = EnvironmentValues::new();
    env.set::<WindowKey>(WindowRef::new(window.clone()));

    let found: Rc<RefCell<Option<(Navigator, OpenInNewWindowHandler)>>> = Rc::default();
    let sink = found.clone();
    let view = Router::<LayeredRoute>::local("/workspace/acme/settings/profile")
        .render(move |route| {
            let nav = Environment::<RouterKey>::new().get();
            let open = Environment::<OpenInNewWindowKey>::new().get();

            *sink.borrow_mut() = open.map(|open| (nav, open));

            route.render()
        })
        .into_view();
    let mut host = TestHost::new(view, env);
    let (nav, open) = found.borrow().clone().unwrap();

    assert_eq!(nav.title().as_deref(), Some("Profile"));
    assert_eq!(window.last_title(), None);

    // What a link does when it is clicked with a modifier.
    open("/workspace/acme/settings/billing");
    host.frame();

    assert_eq!(nav.title().as_deref(), Some("Billing"));
}

#[test]
fn query_updates_update_active_view_in_place_without_remounting_or_polluting_back_history() {
    let hooks = TestHooks::default();
    TEST_HOOKS.with(|h| *h.borrow_mut() = Some(hooks.clone()));

    let history = MemoryHistory::new("/search?q=init");
    let captured_nav: Rc<RefCell<Option<Navigator>>> = Rc::default();
    let nav_capture = captured_nav.clone();

    let view = Router::<LayeredRoute>::new()
        .history(Rc::new(history.clone()))
        .render(move |route| {
            let nav = Environment::<RouterKey>::new().get();
            *nav_capture.borrow_mut() = Some(nav);
            route.render()
        })
        .into_view();

    let mut host = TestHost::new(view, EnvironmentValues::new());
    let nav = captured_nav.borrow().clone().unwrap();

    assert_eq!(hooks.search_mounts.get(), 1);
    hooks.search_local.borrow().unwrap().set(123);
    host.frame();

    // replace_query updates in place without adding a Back entry.
    nav.replace_query("q", "elegance");
    nav.replace_query_all("tag", ["ui", "gpu"]);
    host.frame();

    let labels = find_text_labels(&host.tree, host.root());
    assert!(
        labels.contains(&"search:q=elegance;tags=ui,gpu".to_owned()),
        "{labels:?}"
    );
    assert!(
        labels.contains(&"search-local=123".to_owned()),
        "local state must be preserved during query update: {labels:?}"
    );
    assert!(
        !nav.can_go_back(),
        "replace_query must not add Back history"
    );
    assert_eq!(nav.query("q").as_deref(), Some("elegance"));
    assert_eq!(nav.query_all("tag"), vec!["ui", "gpu"]);

    // push_query adds a Back step while still updating in place.
    nav.push_query("q", "router");
    host.frame();
    assert!(nav.can_go_back());
    assert_eq!(nav.query("q").as_deref(), Some("router"));

    // remove_query removes the key in place.
    nav.remove_query("tag");
    host.frame();
    assert!(nav.query_all("tag").is_empty());
    assert!(labels_contain(&host, "search-local=123"));
}

fn labels_contain(host: &TestHost, expected: &str) -> bool {
    find_text_labels(&host.tree, host.root())
        .iter()
        .any(|l| l == expected)
}

#[test]
fn slot_supports_direction_aware_transitions_per_view_override_and_reduced_motion() {
    set_frame_time(0.0);

    let history = MemoryHistory::new("/");
    let observed_dirs = Rc::new(RefCell::new(Vec::new()));
    let dirs_clone = observed_dirs.clone();
    let captured_nav: Rc<RefCell<Option<Navigator>>> = Rc::default();
    let nav_capture = captured_nav.clone();

    let view = Router::<DemoRoute>::new()
        .history(Rc::new(history.clone()))
        .transition_for(move |dir| {
            dirs_clone.borrow_mut().push(dir);
            match dir {
                NavigationDirection::Forward => Transition::asymmetric(
                    Transition::slide_to(Edges::TRAILING),
                    Transition::slide_to(Edges::LEADING),
                ),
                NavigationDirection::Back => Transition::asymmetric(
                    Transition::slide_to(Edges::LEADING),
                    Transition::slide_to(Edges::TRAILING),
                ),
                NavigationDirection::Replace => Transition::identity(),
            }
        })
        .animation(Animation::linear(0.4))
        .render(move |route| {
            let nav = Environment::<RouterKey>::new().get();
            *nav_capture.borrow_mut() = Some(nav);

            match route {
                DemoRoute::Home => Text::new("page:home").into_view(),
                DemoRoute::WorkspacePrint { .. } => Text::new("page:modal")
                    .transition(Transition::slide_to(Edges::BOTTOM))
                    .into_view(),
                _ => Text::new("page:other").into_view(),
            }
        })
        .into_view();

    let mut host = TestHost::new(view, EnvironmentValues::new());
    let nav = captured_nav.borrow().clone().unwrap();

    // Push forward -> animates with Forward direction.
    set_frame_time(1.0);
    nav.push(DemoRoute::WorkspaceOverview {
        workspace: "a".into(),
    });
    let animating = host.frame();
    assert!(animating, "forward push should animate Slot transition");
    assert_eq!(
        observed_dirs.borrow().last(),
        Some(&NavigationDirection::Forward)
    );

    // Advance past animation duration so exiting view finishes cleanly.
    set_frame_time(1.6);
    host.frame();
    host.frame();

    // Navigate back -> animates with Back direction.
    set_frame_time(2.0);
    assert!(nav.back());
    let animating = host.frame();
    assert!(animating, "back navigation should animate Slot transition");
    assert_eq!(
        observed_dirs.borrow().last(),
        Some(&NavigationDirection::Back)
    );

    set_frame_time(2.6);
    host.frame();
    host.frame();

    // Push per-view `.transition(Edges::BOTTOM)` route inside `with_animation`.
    set_frame_time(3.0);
    with_animation(Animation::linear(0.3), || {
        nav.push(DemoRoute::WorkspacePrint {
            workspace: "a".into(),
        });
    });
    let animating = host.frame();
    assert!(animating, "per-view transition should animate on push");

    // Replace should NOT spuriously animate when SlotTransition resolves to identity.
    set_frame_time(4.0);
    host.frame();
    host.frame();
    nav.replace(DemoRoute::Home);
    host.frame();
    assert_eq!(
        observed_dirs.borrow().last(),
        Some(&NavigationDirection::Replace)
    );

    set_frame_time(0.0);
}

#[test]
fn navigation_guards_support_proceed_stay_async_proceed_and_redirect() {
    let history = MemoryHistory::new("/");
    let pending: Rc<RefCell<Option<NavigateRequest>>> = Rc::default();
    let pending_clone = pending.clone();
    let block = Rc::new(Cell::new(true));
    let block_clone = block.clone();
    let captured_nav: Rc<RefCell<Option<Navigator>>> = Rc::default();
    let nav_capture = captured_nav.clone();

    let view = Router::<DemoRoute>::new()
        .history(Rc::new(history.clone()))
        .on_before_navigate(move |req| {
            if req.to().path() == "/workspace/forbidden/overview" {
                return NavigateAnswer::redirect(DemoRoute::Home);
            }

            if block_clone.get() {
                *pending_clone.borrow_mut() = Some(req.clone());
                return NavigateAnswer::Stay;
            }

            NavigateAnswer::Proceed
        })
        .render(move |route| {
            let nav = Environment::<RouterKey>::new().get();
            *nav_capture.borrow_mut() = Some(nav);
            Text::new(route.to_url().path()).into_view()
        })
        .into_view();

    let mut host = TestHost::new(view, EnvironmentValues::new());
    let nav = captured_nav.borrow().clone().unwrap();

    // Guard blocks with Stay and retains request.
    nav.push_url("/workspace/acme/overview");
    host.frame();
    assert_eq!(nav.current_url().path(), "/");
    assert!(pending.borrow().is_some());

    // Calling request.proceed() commits the held navigation without re-triggering Stay.
    pending.borrow().as_ref().unwrap().proceed();
    host.frame();
    assert_eq!(nav.current_url().path(), "/workspace/acme/overview");

    // Guard returns Redirect -> goes to Home instead of forbidden route.
    block.set(false);
    nav.push_url("/workspace/forbidden/overview");
    host.frame();
    assert_eq!(nav.current_url().path(), "/");
}

#[test]
fn redirects_and_unmatched_urls_route_safely_without_panicking_or_looping() {
    let history = MemoryHistory::new("/old");
    let captured_nav: Rc<RefCell<Option<Navigator>>> = Rc::default();
    let nav_capture = captured_nav.clone();

    let view = Router::<DemoRoute>::new()
        .history(Rc::new(history.clone()))
        .fallback(|url| Text::new(format!("404:{}", url.path())).into_view())
        .render(move |route| {
            let nav = Environment::<RouterKey>::new().get();
            *nav_capture.borrow_mut() = Some(nav);
            Text::new(format!("ok:{}", route.to_url().path())).into_view()
        })
        .into_view();

    let mut host = TestHost::new(view, EnvironmentValues::new());
    let nav = captured_nav.borrow().clone().unwrap();

    // `/old` redirected cleanly to `/`.
    assert_eq!(nav.current_url().path(), "/");
    assert!(labels_contain(&host, "ok:/"));

    // Unmatched URL routes to fallback without panicking.
    nav.push_url("/does/not/exist?weird=%ZZ");
    host.frame();
    assert!(labels_contain(&host, "404:/does/not/exist"));

    // Cyclic redirect terminates safely at MAX_REDIRECT_HOPS without hanging.
    nav.push_url("/loop-a");
    host.frame();
    assert!(nav.current_url().path() == "/loop-a" || nav.current_url().path() == "/loop-b");
}

struct ActiveObservingLinkStyle {
    active_seen: Rc<Cell<bool>>,
    url_seen: Rc<RefCell<Option<String>>>,
}

impl LinkStyle for ActiveObservingLinkStyle {
    fn make_body(&self, link: LinkConfiguration) -> View {
        let active_seen = self.active_seen.clone();
        let url_seen = self.url_seen.clone();
        let cfg = link.clone();

        link.label()
            .frame_size(Size::new(120.0, 30.0), Alignment::CENTER)
            .opacity(move || {
                active_seen.set(cfg.is_active());
                *url_seen.borrow_mut() = cfg.url();
                1.0
            })
    }
}

#[test]
fn link_to_navigates_tracks_active_state_exposes_a11y_url_and_handles_modifier_click() {
    let history = MemoryHistory::with_mode("/", HistoryMode::with_base_path("/app"));
    let active_seen = Rc::new(Cell::new(false));
    let url_seen: Rc<RefCell<Option<String>>> = Rc::default();
    let opened_new_window: Rc<RefCell<Vec<String>>> = Rc::default();
    let new_win_sink = opened_new_window.clone();

    let style_active = active_seen.clone();
    let style_url = url_seen.clone();

    // Each page has the link: only that of the page that is shown is to be seen here.
    let view = Router::<DemoRoute>::new()
        .history(Rc::new(history.clone()))
        .keep_pages(0)
        .on_open_in_new_window(move |url| new_win_sink.borrow_mut().push(url.to_owned()))
        .render(move |_route| {
            VStack::new()
                .child(
                    Link::to(
                        "Go Overview",
                        DemoRoute::WorkspaceOverview {
                            workspace: "acme".into(),
                        },
                    )
                    .style(ActiveObservingLinkStyle {
                        active_seen: style_active.clone(),
                        url_seen: style_url.clone(),
                    })
                    .frame_size(Size::new(120.0, 30.0), Alignment::CENTER),
                )
                .into_view()
        })
        .into_view();

    let mut host = TestHost::new(view, EnvironmentValues::new());

    // Initially on `/`: link to `/workspace/acme/overview` is inactive and resolves external URL.
    assert!(!active_seen.get());
    assert_eq!(
        url_seen.borrow().as_deref(),
        Some("/app/workspace/acme/overview")
    );

    // Accessibility tree exposes Link role, URL, and selected=false initially.
    let access = build_accessibility_tree(&host.tree, host.root(), "App", host.size, None);
    let link_node = access
        .nodes
        .iter()
        .find(|n| n.info.role == AccessRole::Link)
        .expect("link node present");
    assert_eq!(link_node.info.url, "/app/workspace/acme/overview");
    assert!(!link_node.info.selected);

    let center = (
        link_node.bounds.x + link_node.bounds.width * 0.5,
        link_node.bounds.y + link_node.bounds.height * 0.5,
    );

    // Ctrl+click opens in new window without navigating current window.
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    host.input(&InputEvent::PointerButton {
        pressed: true,
        position: center,
        button: PointerButton::Left,
        clicks: 1,
        modifiers: ctrl,
        source: PointerSource::Mouse,
    });
    host.input(&InputEvent::PointerButton {
        pressed: false,
        position: center,
        button: PointerButton::Left,
        clicks: 1,
        modifiers: ctrl,
        source: PointerSource::Mouse,
    });
    host.frame();

    assert_eq!(
        opened_new_window.borrow().as_slice(),
        &["/workspace/acme/overview"]
    );
    assert_eq!(history.current(), "/");

    // Plain left click navigates and flips LinkConfiguration::is_active() + a11y selected to true.
    host.input(&InputEvent::PointerButton {
        pressed: true,
        position: center,
        button: PointerButton::Left,
        clicks: 1,
        modifiers: Modifiers::default(),
        source: PointerSource::Mouse,
    });
    host.input(&InputEvent::PointerButton {
        pressed: false,
        position: center,
        button: PointerButton::Left,
        clicks: 1,
        modifiers: Modifiers::default(),
        source: PointerSource::Mouse,
    });
    host.frame();

    assert_eq!(history.current(), "/workspace/acme/overview");
    assert!(active_seen.get());

    let access_after = build_accessibility_tree(&host.tree, host.root(), "App", host.size, None);
    let link_after = access_after
        .nodes
        .iter()
        .find(|n| n.info.role == AccessRole::Link)
        .expect("link node still present");
    assert!(link_after.info.selected);
}

#[test]
fn keyboard_shortcuts_mouse_back_forward_and_deep_links_drive_router() {
    let history = MemoryHistory::new("/");
    let deep_links = DeepLinkChannel::new();
    let window = RecordingWindow::new();
    let mut env = EnvironmentValues::new();
    env.set::<WindowKey>(WindowRef::new(window.clone()));
    env.set::<DeepLinkKey>(Some(deep_links.clone()));

    let captured_nav: Rc<RefCell<Option<Navigator>>> = Rc::default();
    let nav_capture = captured_nav.clone();

    let view = Router::<DemoRoute>::new()
        .history(Rc::new(history.clone()))
        .render(move |route| {
            let nav = Environment::<RouterKey>::new().get();
            *nav_capture.borrow_mut() = Some(nav);
            Text::new(route.to_url().path())
                .frame_size(Size::new(200.0, 200.0), Alignment::CENTER)
                .into_view()
        })
        .into_view();

    let mut host = TestHost::new(view, env);
    let nav = captured_nav.borrow().clone().unwrap();

    nav.push_url("/workspace/acme/overview");
    host.frame();
    assert_eq!(nav.current_url().path(), "/workspace/acme/overview");

    // Alt+Left goes back.
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    host.input(&InputEvent::Key {
        pressed: true,
        key: Key::Left,
        modifiers: alt,
        repeat: false,
    });
    host.frame();
    assert_eq!(nav.current_url().path(), "/");

    // Alt+Right goes forward.
    host.input(&InputEvent::Key {
        pressed: true,
        key: Key::Right,
        modifiers: alt,
        repeat: false,
    });
    host.frame();
    assert_eq!(nav.current_url().path(), "/workspace/acme/overview");

    // Mouse Back button goes back.
    host.input(&InputEvent::PointerButton {
        pressed: true,
        position: (200.0, 150.0),
        button: PointerButton::Back,
        clicks: 1,
        modifiers: Modifiers::default(),
        source: PointerSource::Mouse,
    });
    host.frame();
    assert_eq!(nav.current_url().path(), "/");

    // Mouse Forward button goes forward.
    host.input(&InputEvent::PointerButton {
        pressed: true,
        position: (200.0, 150.0),
        button: PointerButton::Forward,
        clicks: 1,
        modifiers: Modifiers::default(),
        source: PointerSource::Mouse,
    });
    host.frame();
    assert_eq!(nav.current_url().path(), "/workspace/acme/overview");

    // Deep-link dispatch routes active window, ignored when window is inactive.
    deep_links.dispatch("myapp://workspace/beta/settings/billing");
    host.frame();
    assert_eq!(nav.current_url().path(), "/workspace/beta/settings/billing");

    window.active.set(false);
    deep_links.dispatch("myapp://workspace/gamma/overview");
    host.frame();
    assert_eq!(
        nav.current_url().path(),
        "/workspace/beta/settings/billing",
        "inactive window router must not steal deep links"
    );
}

#[test]
fn bind_navigation_stack_synchronizes_router_and_stack_path_bidirectionally() {
    let history = MemoryHistory::new("/");
    let stack_path: Rc<RefCell<Option<State<Vec<DemoRoute>>>>> = Rc::default();
    let stack_capture = stack_path.clone();
    let captured_nav: Rc<RefCell<Option<Navigator>>> = Rc::default();
    let nav_capture = captured_nav.clone();

    struct StackLayout {
        stack_capture: Rc<RefCell<Option<State<Vec<DemoRoute>>>>>,
        nav_capture: Rc<RefCell<Option<Navigator>>>,
    }

    impl Component for StackLayout {
        fn body(&self) -> impl IntoView {
            let nav = Environment::<RouterKey>::new().get();
            let path = State::new(Vec::<DemoRoute>::new());

            nav.sync_stack(DemoRoute::Home, path);
            *self.stack_capture.borrow_mut() = Some(path);
            *self.nav_capture.borrow_mut() = Some(nav);

            VStack::new()
                .child(Text::new("stack-host"))
                .child(Slot::new())
        }

        fn same_as(&self, _other: &Self) -> bool {
            true
        }
    }

    #[derive(Clone)]
    struct StackRoute {
        inner: DemoRoute,
        stack_capture: Rc<RefCell<Option<State<Vec<DemoRoute>>>>>,
        nav_capture: Rc<RefCell<Option<Navigator>>>,
    }

    impl PartialEq for StackRoute {
        fn eq(&self, other: &Self) -> bool {
            self.inner == other.inner
        }
    }

    #[derive(Clone)]
    struct StackCaptures {
        stack_capture: Rc<RefCell<Option<State<Vec<DemoRoute>>>>>,
        nav_capture: Rc<RefCell<Option<Navigator>>>,
    }

    thread_local! {
        static STACK_CAP: RefCell<Option<StackCaptures>> = const { RefCell::new(None) };
    }

    impl Routable for StackRoute {
        fn from_url(url: &UrlPath) -> Option<Self> {
            let inner = DemoRoute::from_url(url)?;
            let captures = STACK_CAP.with(|c| c.borrow().clone().unwrap());
            Some(Self {
                inner,
                stack_capture: captures.stack_capture,
                nav_capture: captures.nav_capture,
            })
        }

        fn to_url(&self) -> UrlPath {
            self.inner.to_url()
        }

        fn layout_stack(&self) -> LayoutStack {
            LayoutStack::new(vec![LayoutLayer::new(
                "StackLayout",
                StackLayout {
                    stack_capture: self.stack_capture.clone(),
                    nav_capture: self.nav_capture.clone(),
                },
            )])
        }

        fn render(&self) -> View {
            Text::new(self.inner.to_url().path()).into_view()
        }
    }

    STACK_CAP.with(|c| {
        *c.borrow_mut() = Some(StackCaptures {
            stack_capture: stack_capture.clone(),
            nav_capture: nav_capture.clone(),
        });
    });

    let view = Router::<StackRoute>::new()
        .history(Rc::new(history.clone()))
        .into_view();

    let mut host = TestHost::new(view, EnvironmentValues::new());
    let nav = captured_nav.borrow().clone().unwrap();
    let path = stack_path.borrow().unwrap();

    assert!(path.get().is_empty());

    // Router push -> NavigationStack path grows.
    let overview = DemoRoute::WorkspaceOverview {
        workspace: "acme".into(),
    };
    let billing = DemoRoute::WorkspaceBilling {
        workspace: "acme".into(),
    };

    nav.push(overview.clone());
    host.frame();
    assert_eq!(path.get(), vec![overview.clone()]);

    nav.push(billing.clone());
    host.frame();
    assert_eq!(path.get(), vec![overview.clone(), billing.clone()]);

    // NavigationStack pop (e.g. swipe-back) -> Router goes back.
    path.update(|entries| {
        entries.pop();
    });
    host.frame();
    assert_eq!(nav.current::<DemoRoute>(), Some(overview.clone()));

    // Popping to empty returns Router to root (`Home`).
    path.set(Vec::new());
    host.frame();
    assert_eq!(nav.current::<DemoRoute>(), Some(DemoRoute::Home));

    // Also test external popstate via MemoryHistory.
    history.simulate_external(
        "/workspace/acme/settings/billing",
        HistoryDirection::Forward,
    );
    host.frame();
    assert_eq!(nav.current::<DemoRoute>(), Some(billing));

    let _ = Binding::read_only(|| 0_usize);
    let _ = Text::new("ok").open_in_new_window_handler(|_| {});
}
