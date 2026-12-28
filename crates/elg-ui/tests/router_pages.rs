//! The pages of a router that Back returns to: what they keep, what they hear, and how they move.

mod common;

use common::{Stops, Window};
use elg_animation::{Animation, Transition, set_frame_time};
use elg_geometry::{Edges, Point, Rect};
use elg_platform::{GesturePhase, MemoryHistory};
use elg_reactive::{Scope, State, effect, on_scope_end};
use elg_render::display::Command;
use elg_ui::{
    Component, Environment, IntoView, LayoutExt, NavigateAnswer, Navigator, Rectangle, Router,
    RouterKey, ScrollEvent, ShapeExt, UntypedRoute, View, ZStack,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const WIDTH: f32 = 300.0;
const HEIGHT: f32 = 200.0;

/// What the pages of a test say of themselves, by the path that each was made for.
#[derive(Clone, Default)]
struct Log {
    navigators: Rc<RefCell<HashMap<String, Navigator>>>,
    made: Rc<RefCell<Vec<String>>>,
    ended: Rc<RefCell<Vec<String>>>,
    counts: Rc<RefCell<HashMap<String, State<i32>>>>,
}

/// A page that fills the window with black, and `content` over it.
struct Page {
    path: String,
    log: Log,
    content: View,
}

impl Component for Page {
    fn body(&self) -> impl IntoView {
        let path = self.path.clone();
        let navigator = Environment::<RouterKey>::new().get();
        let count = State::new(0);

        self.log.made.borrow_mut().push(path.clone());
        self.log
            .navigators
            .borrow_mut()
            .insert(path.clone(), navigator);
        self.log.counts.borrow_mut().insert(path.clone(), count);

        let ended = self.log.ended.clone();

        on_scope_end(move || ended.borrow_mut().push(path));

        ZStack::new()
            .child(
                Rectangle
                    .fill(common::black())
                    .frame(WIDTH, HEIGHT)
                    .into_view(),
            )
            .child(self.content.clone())
    }

    fn same_as(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

impl Log {
    fn page(&self, route: &UntypedRoute) -> View {
        self.page_with(route, View::empty())
    }

    fn page_with(&self, route: &UntypedRoute, content: View) -> View {
        Page {
            path: route.url().path(),
            log: self.clone(),
            content,
        }
        .into_view()
    }

    fn navigator(&self, path: &str) -> Navigator {
        self.navigators.borrow()[path].clone()
    }

    fn count(&self, path: &str) -> State<i32> {
        self.counts.borrow()[path]
    }

    fn made(&self) -> Vec<String> {
        self.made.borrow().clone()
    }

    fn ended(&self) -> Vec<String> {
        self.ended.borrow().clone()
    }
}

/// A window with a router that starts at `/`, whose pages are those of `log`.
fn routed(
    log: &Log,
    configure: impl FnOnce(Router<UntypedRoute>) -> Router<UntypedRoute>,
) -> Window {
    let log = log.clone();
    let router = Router::untyped()
        .history(Rc::new(MemoryHistory::new("/")))
        .render(move |route| log.page(route));
    let mut window = Window::sized(configure(router), WIDTH, HEIGHT);

    settle(&mut window);

    window
}

fn settle(window: &mut Window) {
    window.frame();
    window.relayout();
    window.frame();
}

fn go(window: &mut Window, navigator: &Navigator, url: &str) {
    navigator.push_url(url);
    settle(window);
}

fn back(window: &mut Window, navigator: &Navigator) {
    navigator.back();
    settle(window);
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

#[test]
fn back_shows_the_page_that_was_left_with_its_state() {
    let log = Log::default();
    let mut window = routed(&log, |router| router);
    let navigator = log.navigator("/");

    log.count("/").set(7);
    go(&mut window, &navigator, "/a");
    go(&mut window, &navigator, "/b");
    back(&mut window, &navigator);
    back(&mut window, &navigator);

    assert_eq!(log.made(), ["/", "/a", "/b"]);
    assert_eq!(log.count("/").get(), 7);
    assert_eq!(navigator.current_url().path(), "/");
}

#[test]
fn a_page_that_back_does_not_return_to_ends() {
    let log = Log::default();
    let mut window = routed(&log, |router| router);
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");
    back(&mut window, &navigator);

    assert_eq!(log.ended(), ["/a"]);

    go(&mut window, &navigator, "/b");
    navigator.replace_url("/c");
    settle(&mut window);

    assert_eq!(log.ended(), ["/a", "/b"]);

    drop(window);

    let mut ended = log.ended();

    ended.sort();

    assert_eq!(ended, ["/", "/a", "/b", "/c"]);
}

#[test]
fn only_so_many_pages_are_kept() {
    let log = Log::default();
    let mut window = routed(&log, |router| router.keep_pages(1));
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");

    assert!(log.ended().is_empty());

    go(&mut window, &navigator, "/b");

    assert_eq!(log.ended(), ["/"]);

    back(&mut window, &navigator);
    back(&mut window, &navigator);

    assert_eq!(log.made(), ["/", "/a", "/b", "/"]);

    let log = Log::default();
    let mut window = routed(&log, |router| router.keep_pages(0));
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");

    assert_eq!(log.ended(), ["/"]);
}

#[test]
fn a_covered_page_goes_on_reading_the_url_that_it_was_left_at() {
    let log = Log::default();
    let runs = Rc::new(Cell::new(0));
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let mut window = routed(&log, |router| router);
    let navigator = log.navigator("/");

    navigator.replace_query("q", "one");
    settle(&mut window);

    let (watched, counted, urls) = (navigator.clone(), runs.clone(), seen.clone());

    let scope = Scope::new();

    scope.run(|| {
        effect(move || {
            counted.set(counted.get() + 1);
            urls.borrow_mut().push(watched.current_url().to_string());
        });
    });

    go(&mut window, &navigator, "/a?q=two");
    go(&mut window, &navigator, "/b");

    let while_covered = runs.get();

    go(&mut window, &navigator, "/c");

    assert_eq!(runs.get(), while_covered, "a covered page rests");
    assert!(seen.borrow().iter().all(|url| url == "/?q=one"));
    assert!(!navigator.is_page_shown());
    assert_eq!(navigator.query("q").as_deref(), Some("one"));
    assert_eq!(log.navigator("/c").current_url().path(), "/c");

    // The query is that of the page that is shown.
    navigator.replace_query("q", "three");

    assert_eq!(log.navigator("/c").query("q"), None);

    for _ in 0..3 {
        back(&mut window, &navigator);
    }

    assert!(navigator.is_page_shown());

    navigator.replace_query("q", "four");
    settle(&mut window);

    assert_eq!(seen.borrow().last().map(String::as_str), Some("/?q=four"));
}

#[test]
fn the_guard_of_a_covered_page_is_not_asked() {
    let log = Log::default();
    let mut window = routed(&log, |router| router);
    let navigator = log.navigator("/");
    let asked = Rc::new(Cell::new(0));
    let counted = asked.clone();

    go(&mut window, &navigator, "/a");

    let _guard = log.navigator("/a").on_before_navigate(move |_| {
        counted.set(counted.get() + 1);

        NavigateAnswer::Proceed
    });

    go(&mut window, &navigator, "/b");

    assert_eq!(asked.get(), 1);

    go(&mut window, &navigator, "/c");
    back(&mut window, &navigator);

    assert_eq!(asked.get(), 1);

    // It is shown again, and asked again.
    back(&mut window, &navigator);
    back(&mut window, &navigator);

    assert_eq!(asked.get(), 2);
}

#[test]
fn focus_leaves_a_page_that_is_covered_and_is_back_with_it() {
    let log = Log::default();
    let stops = log.clone();
    let focusable = Stops::new();
    let router = Router::untyped()
        .history(Rc::new(MemoryHistory::new("/")))
        .render(move |route| stops.page_with(route, focusable.stop("stop")));
    let mut window = Window::sized(router, WIDTH, HEIGHT);

    settle(&mut window);
    window.press(elg_platform::Key::Tab);

    let focused = window.focus.focused();

    assert!(focused.is_some());

    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");

    assert_eq!(window.focus.focused(), None);

    window.press(elg_platform::Key::Tab);

    assert_ne!(window.focus.focused(), focused);

    back(&mut window, &navigator);

    assert_eq!(window.focus.focused(), focused);
}

/// Where the black pages are drawn from left to right, by what they are clipped to and drawn in.
fn drawn_at(window: &Window) -> Vec<f32> {
    fn collect(commands: &[Command], found: &mut Vec<f32>) {
        for command in commands {
            match command {
                Command::Clip(clip) => collect(&clip.children, found),
                Command::Rect(rect) if is_page(&rect.rect) && is_black(&rect.fill) => {
                    found.push(rect.rect.x);
                }
                _ => {}
            }
        }
    }

    let mut found = Vec::new();

    collect(&window.tree.paint(window.root, 1.0).commands, &mut found);

    found
}

fn is_page(rect: &Rect) -> bool {
    near(rect.width, WIDTH) && near(rect.height, HEIGHT)
}

fn is_black(fill: &elg_paint::ShapeStyle) -> bool {
    *fill == elg_paint::ShapeStyle::Color(common::black())
}

#[test]
fn a_page_slides_in_over_the_one_below_and_back_out() {
    set_frame_time(100.0);

    let log = Log::default();
    let mut window = routed(&log, |router| {
        router.page_slide().animation(Animation::linear(1.0))
    });
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");
    set_frame_time(100.5);
    window.relayout();

    // The one below has moved half of its way, and the other covers half of the window.
    let drawn = drawn_at(&window);

    assert_eq!(drawn.len(), 2, "{drawn:?}");
    assert!(near(drawn[0], -0.15 * WIDTH), "{drawn:?}");
    assert!(near(drawn[1], 0.5 * WIDTH), "{drawn:?}");

    set_frame_time(101.5);
    settle(&mut window);

    assert_eq!(drawn_at(&window), [0.0]);

    back(&mut window, &navigator);
    set_frame_time(101.75);
    window.relayout();

    let drawn = drawn_at(&window);

    assert!(near(drawn[1], 0.25 * WIDTH), "{drawn:?}");
    assert_eq!(log.ended(), ["/a"], "what a page made ends as it goes");

    set_frame_time(103.0);
    settle(&mut window);

    assert_eq!(drawn_at(&window), [0.0]);

    set_frame_time(0.0);
}

fn swipe(window: &mut Window, phase: GesturePhase, dx: f32, time: f64) {
    let mut event = ScrollEvent::new(Point::new(150.0, 100.0), dx, 0.0);

    event.precise = true;
    event.phase = phase;
    event.time = time;

    window.events.scroll(event);
    settle(window);
}

#[test]
fn a_page_follows_a_swipe_back_and_goes_when_it_was_far_enough() {
    set_frame_time(100.0);

    let log = Log::default();
    let mut window = routed(&log, |router| router);
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");

    // A short one, let go slowly.
    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -30.0, 1.1);

    let drawn = drawn_at(&window);

    assert_eq!(drawn.len(), 2, "the page below shows: {drawn:?}");
    assert!(near(drawn[1], 30.0), "{drawn:?}");

    swipe(&mut window, GesturePhase::Ended, 0.0, 2.0);

    assert!(navigator.can_go_back());
    assert!(log.navigator("/a").is_page_shown());

    set_frame_time(102.0);
    settle(&mut window);

    assert_eq!(drawn_at(&window), [0.0]);

    // A long one.
    swipe(&mut window, GesturePhase::Began, 0.0, 3.0);
    swipe(&mut window, GesturePhase::Changed, -80.0, 3.1);
    swipe(&mut window, GesturePhase::Changed, -70.0, 3.2);
    swipe(&mut window, GesturePhase::Ended, 0.0, 3.5);

    assert!(navigator.is_page_shown());
    assert_eq!(log.made(), ["/", "/a"]);

    // The page goes on from where the fingers left it.
    let drawn = drawn_at(&window);

    assert!(near(drawn[1], 150.0), "{drawn:?}");

    set_frame_time(104.0);
    settle(&mut window);

    assert_eq!(drawn_at(&window), [0.0]);

    set_frame_time(0.0);
}

#[test]
fn a_flick_goes_back_and_a_scroll_up_and_down_does_not() {
    let log = Log::default();
    let mut window = routed(&log, |router| router);
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");

    let mut event = ScrollEvent::new(Point::new(150.0, 100.0), -20.0, 200.0);

    event.precise = true;
    event.phase = GesturePhase::Began;
    event.time = 1.0;

    window.events.scroll(event);
    swipe(&mut window, GesturePhase::Changed, -200.0, 1.1);
    swipe(&mut window, GesturePhase::Ended, 0.0, 1.2);

    assert!(log.navigator("/a").is_page_shown());

    // A short way, fast.
    swipe(&mut window, GesturePhase::Began, 0.0, 2.0);
    swipe(&mut window, GesturePhase::Changed, -20.0, 2.02);
    swipe(&mut window, GesturePhase::Changed, -20.0, 2.04);
    swipe(&mut window, GesturePhase::Ended, 0.0, 2.05);

    assert!(navigator.is_page_shown());
}

#[test]
fn a_page_that_left_by_a_transition_is_in_place_under_a_swipe_back() {
    set_frame_time(100.0);

    let log = Log::default();
    let mut window = routed(&log, |router| {
        router
            .transition(Transition::slide_to(Edges::LEADING))
            .animation(Animation::linear(0.5))
    });
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");
    set_frame_time(101.0);

    // The frame that draws it out of sight has it let go of.
    drawn_at(&window);
    settle(&mut window);

    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -60.0, 1.1);

    // Moved by what a covered page is, less what the swipe uncovered.
    let drawn = drawn_at(&window);

    assert_eq!(drawn.len(), 2, "{drawn:?}");
    assert!(near(drawn[0], -0.3 * 0.8 * WIDTH), "{drawn:?}");
    assert!(near(drawn[1], 60.0), "{drawn:?}");

    set_frame_time(0.0);
}

#[test]
fn a_swipe_back_that_a_guard_refuses_leaves_the_page_there() {
    set_frame_time(100.0);

    let log = Log::default();
    let mut window = routed(&log, |router| router);
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");

    let _guard = log
        .navigator("/a")
        .on_before_navigate(|_| NavigateAnswer::Stay);

    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -150.0, 1.1);
    swipe(&mut window, GesturePhase::Changed, -50.0, 1.2);
    swipe(&mut window, GesturePhase::Ended, 0.0, 1.5);

    assert!(log.navigator("/a").is_page_shown());

    set_frame_time(102.0);
    settle(&mut window);

    assert_eq!(drawn_at(&window), [0.0]);
    assert!(log.ended().is_empty());

    set_frame_time(0.0);
}

#[test]
fn swipes_do_nothing_where_they_are_off_or_there_is_nothing_below() {
    let log = Log::default();
    let mut window = routed(&log, |router| router.swipe_back(false));
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");
    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -200.0, 1.1);
    swipe(&mut window, GesturePhase::Ended, 0.0, 1.5);

    assert!(log.navigator("/a").is_page_shown());

    let log = Log::default();
    let mut window = routed(&log, |router| router);

    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -200.0, 1.1);

    assert_eq!(drawn_at(&window), [0.0]);
}

#[test]
fn a_local_router_is_its_own_and_opens_links_in_place() {
    let log = Log::default();
    let pages = log.clone();
    let router = Router::<UntypedRoute>::local("/step/1").render(move |route| pages.page(route));
    let mut window = Window::sized(router, WIDTH, HEIGHT);

    settle(&mut window);

    let navigator = log.navigator("/step/1");

    assert_eq!(navigator.current_url().path(), "/step/1");

    go(&mut window, &navigator, "/step/2");

    assert_eq!(log.made(), ["/step/1", "/step/2"]);
    assert!(navigator.can_go_back());
}
