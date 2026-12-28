//! Controls that follow the URL of a router: links, tabs that are pages, and bindings of the query.

mod common;

use common::Window;
use elg_platform::{Key, MemoryHistory};
use elg_ui::{
    AccessRole, Environment, IntoView, Link, LinkConfiguration, LinkStyle, NavigateAnswer,
    Navigator, RouteParam, Router, RouterKey, TabBar, TabItem, Text, UntypedRoute, UrlPath, VStack,
    View, build_accessibility_tree,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 200.0;

/// A window whose router shows `page` at every URL, and the navigator of that router.
fn routed(
    history: &MemoryHistory,
    page: impl Fn() -> View + 'static,
    configure: impl FnOnce(Router<UntypedRoute>) -> Router<UntypedRoute>,
) -> (Window, Navigator) {
    let navigator: Rc<RefCell<Navigator>> = Rc::default();
    let found = navigator.clone();
    let router = Router::untyped()
        .history(Rc::new(history.clone()))
        .render(move |_| {
            *found.borrow_mut() = Environment::<RouterKey>::new().get();

            page()
        });
    let window = Window::sized(configure(router), WIDTH, HEIGHT);
    let navigator = navigator.borrow().clone();

    (window, navigator)
}

/// The names of the elements of `role` that are selected, as a screen reader is told.
fn selected(window: &Window, role: AccessRole) -> Vec<String> {
    let size = elg_geometry::Size::new(WIDTH, HEIGHT);

    build_accessibility_tree(&window.tree, window.root, "Test", size, None)
        .nodes
        .iter()
        .filter(|node| node.info.role == role && node.info.selected)
        .map(|node| node.info.label.clone())
        .collect()
}

fn go(window: &mut Window, navigator: &Navigator, url: &str) {
    navigator.push_url(url);
    window.frame();
    window.relayout();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Pane {
    #[default]
    General,
    Audio,
}

impl RouteParam for Pane {
    fn from_param(value: &str) -> Option<Self> {
        match value {
            "general" => Some(Self::General),
            "audio" => Some(Self::Audio),
            _ => None,
        }
    }

    fn to_param(&self) -> String {
        match self {
            Self::General => "general".to_owned(),
            Self::Audio => "audio".to_owned(),
        }
    }
}

#[test]
fn a_url_is_at_another_with_its_path_and_what_that_one_names_of_the_query() {
    let url = UrlPath::parse("/projects/42?q=ui&tag=a&tag=b#top");
    let matches = |target: &str| url.matches(&UrlPath::parse(target));

    assert!(matches("/projects/42"));
    assert!(matches("/projects/42?tag=b"));
    assert!(matches("/projects/42?q=ui#top"));
    assert!(!matches("/projects/42?q=net"));
    assert!(!matches("/projects/42#bottom"));
    assert!(!matches("/projects"));

    assert!(url.is_within(&UrlPath::parse("/projects?sort=name")));
    assert!(url.is_within(&UrlPath::root()));
    assert!(!url.is_within(&UrlPath::parse("/project")));
    assert!(!UrlPath::parse("/projects").is_below(&UrlPath::parse("/projects")));
}

#[test]
fn a_link_is_active_whatever_else_the_query_says_and_one_to_a_section_on_the_pages_below() {
    let history = MemoryHistory::new("/projects");
    let (mut window, navigator) = routed(
        &history,
        || {
            VStack::new()
                .child(Link::to_path("Exact", "/projects"))
                .child(Link::to_path("Sorted", "/projects?sort=name"))
                .child(Link::to_path("Section", "/projects").section(true))
                .into_view()
        },
        |router| router,
    );

    assert_eq!(selected(&window, AccessRole::Link), ["Exact", "Section"]);

    go(&mut window, &navigator, "/projects?sort=name&q=x");

    assert_eq!(
        selected(&window, AccessRole::Link),
        ["Exact", "Sorted", "Section"]
    );

    go(&mut window, &navigator, "/projects/42");

    assert_eq!(selected(&window, AccessRole::Link), ["Section"]);

    go(&mut window, &navigator, "/other");

    assert!(selected(&window, AccessRole::Link).is_empty());
}

#[test]
fn the_look_of_a_link_follows_the_url() {
    struct Marked(Rc<Cell<bool>>);

    impl LinkStyle for Marked {
        fn make_body(&self, link: LinkConfiguration) -> View {
            let active = self.0.clone();
            let label = link.label();

            VStack::new()
                .child(Text::new(move || {
                    active.set(link.is_active());

                    "mark".to_owned()
                }))
                .child(label)
                .into_view()
        }
    }

    let active = Rc::new(Cell::new(false));
    let seen = active.clone();
    let history = MemoryHistory::new("/a");
    let (mut window, navigator) = routed(
        &history,
        move || {
            Link::to_path("B", "/a?q=1")
                .style(Marked(seen.clone()))
                .into_view()
        },
        |router| router,
    );

    assert!(!active.get());

    go(&mut window, &navigator, "/a?q=1&page=2");

    assert!(active.get());
}

fn project_tabs() -> View {
    TabBar::of_routes()
        .item(TabItem::default().path("/p/1").label("Overview"))
        .item(TabItem::default().path("/p/1/tasks").label("Tasks"))
        .item(TabItem::default().path("/").label("Home"))
        .into_view()
}

#[test]
fn the_tab_whose_route_is_the_closest_to_the_page_is_selected() {
    let history = MemoryHistory::new("/p/1");
    let (mut window, navigator) = routed(&history, project_tabs, |router| router);

    assert_eq!(selected(&window, AccessRole::Tab), ["Overview"]);

    go(&mut window, &navigator, "/p/1/tasks/7?done=1");

    assert_eq!(selected(&window, AccessRole::Tab), ["Tasks"]);

    go(&mut window, &navigator, "/p/1/files");

    assert_eq!(selected(&window, AccessRole::Tab), ["Overview"]);

    // Every page is below the root, which is not a reason to select it.
    go(&mut window, &navigator, "/p/2");

    assert!(selected(&window, AccessRole::Tab).is_empty());

    go(&mut window, &navigator, "/");

    assert_eq!(selected(&window, AccessRole::Tab), ["Home"]);
}

#[test]
fn a_press_on_a_tab_goes_to_its_route_and_one_on_the_tab_of_the_page_does_not() {
    let history = MemoryHistory::new("/p/1");
    let (mut window, navigator) = routed(&history, project_tabs, |router| router);
    let tasks = tab_at(&window, 1);

    window.click(tasks.0, tasks.1);
    window.relayout();

    assert_eq!(navigator.current_url().to_string(), "/p/1/tasks");
    assert_eq!(history.entries(), ["/p/1", "/p/1/tasks"]);

    let tasks = tab_at(&window, 1);

    window.click(tasks.0, tasks.1);

    assert_eq!(history.entries().len(), 2, "it is there already");

    // From a page below it the tab goes back up.
    go(&mut window, &navigator, "/p/1/tasks/7");
    let tasks = tab_at(&window, 1);

    window.click(tasks.0, tasks.1);

    assert_eq!(navigator.current_url().to_string(), "/p/1/tasks");
}

fn click_tab(window: &mut Window, index: usize) {
    let (x, y) = tab_at(window, index);

    window.click(x, y);
    window.frame();
    window.relayout();
}

#[test]
fn a_tab_that_names_less_of_the_url_than_the_selected_one_goes_to_its_own() {
    let history = MemoryHistory::new("/settings?pane=audio&q=x");
    let tabs = || {
        TabBar::of_routes()
            .item(TabItem::default().path("/settings").label("General"))
            .item(
                TabItem::default()
                    .path("/settings?pane=audio")
                    .label("Audio"),
            )
            .into_view()
    };
    let (mut window, navigator) = routed(&history, tabs, |router| router);

    assert_eq!(selected(&window, AccessRole::Tab), ["Audio"]);

    click_tab(&mut window, 0);

    assert_eq!(navigator.current_url().to_string(), "/settings");
    assert_eq!(selected(&window, AccessRole::Tab), ["General"]);

    window.press(Key::Right);
    window.frame();

    assert_eq!(navigator.current_url().to_string(), "/settings?pane=audio");

    window.press(Key::Left);
    window.frame();

    assert_eq!(navigator.current_url().to_string(), "/settings");

    // What the page wrote in the query is not taken from it by a press on the tab that is selected.
    navigator.replace_query("q", "y");
    window.frame();
    click_tab(&mut window, 0);

    assert_eq!(navigator.current_url().to_string(), "/settings?q=y");
}

#[test]
fn a_tab_that_names_the_hash_is_closer_than_one_that_does_not() {
    let history = MemoryHistory::new("/docs#api");
    let tabs = || {
        TabBar::of_routes()
            .item(TabItem::default().path("/docs").label("Docs"))
            .item(TabItem::default().path("/docs#api").label("API"))
            .into_view()
    };
    let (mut window, navigator) = routed(&history, tabs, |router| router);

    assert_eq!(selected(&window, AccessRole::Tab), ["API"]);

    click_tab(&mut window, 0);

    assert_eq!(navigator.current_url().to_string(), "/docs");
    assert_eq!(selected(&window, AccessRole::Tab), ["Docs"]);
}

/// The middle of the tab at `index`.
fn tab_at(window: &Window, index: usize) -> (f32, f32) {
    fn collect(window: &Window, at: elg_ui::ElementId, found: &mut Vec<elg_ui::ElementId>) {
        if window.tree.name(at) == Some("Tab") {
            found.push(at);
        }

        for child in window.tree.children(at) {
            collect(window, child, found);
        }
    }

    let mut tabs = Vec::new();

    collect(window, window.root, &mut tabs);

    let frame = window.tree.frame(tabs[index]).expect("placed");

    (frame.x + frame.width / 2.0, frame.y + frame.height / 2.0)
}

#[test]
fn a_binding_of_the_query_writes_the_url_and_leaves_its_default_out() {
    let history = MemoryHistory::new("/settings?q=x");
    let (_window, navigator) = routed(&history, || Text::new("page").into_view(), |router| router);
    let pane = navigator.query_binding::<Pane>("pane");

    assert_eq!(pane.get(), Pane::General);

    pane.set(Pane::Audio);

    assert_eq!(pane.get(), Pane::Audio);
    assert_eq!(history.entries(), ["/settings?q=x&pane=audio"]);

    pane.set(Pane::General);

    assert_eq!(history.entries(), ["/settings?q=x"]);

    // What is not a value of the type stands for the default.
    navigator.replace_url("/settings?pane=video");

    assert_eq!(pane.get(), Pane::General);
}

#[test]
fn a_binding_of_the_query_that_pushes_can_be_undone_with_back() {
    let history = MemoryHistory::new("/settings");
    let (_window, navigator) = routed(&history, || Text::new("page").into_view(), |router| router);
    let pane = navigator.push_query_binding::<Pane>("pane");

    pane.set(Pane::Audio);
    pane.set(Pane::Audio);

    assert_eq!(history.entries(), ["/settings", "/settings?pane=audio"]);

    navigator.back();

    assert_eq!(pane.get(), Pane::General);
}

#[test]
fn a_change_of_only_the_query_asks_no_guard() {
    let asked = Rc::new(Cell::new(0));
    let asking = asked.clone();
    let history = MemoryHistory::new("/edit");
    let (_window, navigator) = routed(
        &history,
        || Text::new("page").into_view(),
        move |router| {
            router.on_before_navigate(move |_| {
                asking.set(asking.get() + 1);

                NavigateAnswer::Stay
            })
        },
    );

    navigator.query_binding::<Pane>("pane").set(Pane::Audio);
    navigator.push_query("q", "x");
    navigator.back();

    assert_eq!(asked.get(), 0);
    assert_eq!(navigator.current_url().to_string(), "/edit?pane=audio");

    navigator.push_url("/other");

    assert_eq!(asked.get(), 1);
    assert_eq!(navigator.current_url().to_string(), "/edit?pane=audio");
}
