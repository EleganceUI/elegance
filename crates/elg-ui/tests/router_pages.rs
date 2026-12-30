//! The pages of a router that Back returns to: what they keep, what they hear, and how they move.

mod common;

use common::{Stops, Window};
use elg_animation::{Animation, Transition, set_frame_time};
use elg_geometry::{Edges, Point, Rect};
use elg_paint::Color;
use elg_platform::{GesturePhase, MemoryHistory};
use elg_reactive::{Scope, State, effect, on_scope_end, untrack};
use elg_render::display::Command;
use elg_ui::{
    Component, ElementId, Environment, IntoView, LayoutExt, LayoutLayer, LayoutStack,
    NavigateAnswer, Navigator, Placement, Rectangle, Routable, Router, RouterKey, ScrollEvent,
    ScrollPosition, ScrollView, ShapeExt, Slot, Text, UntypedRoute, UrlPath, VStack, View, ZStack,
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

/// A window with a router that starts at `/` and shows what `page` makes, and the navigator of the router.
fn showing<V: IntoView>(
    page: impl Fn(&str) -> V + 'static,
    configure: impl FnOnce(Router<UntypedRoute>) -> Router<UntypedRoute>,
) -> (Window, Navigator) {
    let found: Rc<RefCell<Navigator>> = Rc::default();
    let finding = found.clone();
    let router = Router::untyped()
        .history(Rc::new(MemoryHistory::new("/")))
        .render(move |route| {
            *finding.borrow_mut() = Environment::<RouterKey>::new().get();

            page(&route.url().path())
        });
    let mut window = Window::sized(configure(router), WIDTH, HEIGHT);

    settle(&mut window);

    let navigator = found.borrow().clone();

    (window, navigator)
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

    let while_covered = runs.get();

    go(&mut window, &navigator, "/b");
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

/// A URL whose pages under `/w` are in a layout.
#[derive(Clone, PartialEq)]
struct InLayout(UrlPath);

thread_local! {
    /// The URLs that the effect of the layout read.
    static READ_IN_LAYOUT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

struct Layout;

impl Component for Layout {
    fn body(&self) -> impl IntoView {
        let navigator = Environment::<RouterKey>::new().get();

        effect(move || {
            let url = navigator.current_url().to_string();

            READ_IN_LAYOUT.with_borrow_mut(|read| read.push(url));
        });

        Slot::new()
    }

    fn same_as(&self, _: &Self) -> bool {
        true
    }
}

impl Routable for InLayout {
    fn from_url(url: &UrlPath) -> Option<Self> {
        Some(Self(url.clone()))
    }

    fn to_url(&self) -> UrlPath {
        self.0.clone()
    }

    fn layout_stack(&self) -> LayoutStack {
        if self.0.path().starts_with("/w") {
            LayoutStack::new(vec![LayoutLayer::new("w", Layout)])
        } else {
            LayoutStack::empty()
        }
    }
}

#[test]
fn a_layout_that_is_left_does_not_read_the_url_of_the_page_after_it() {
    let found: Rc<RefCell<Navigator>> = Rc::default();
    let finding = found.clone();
    let router = Router::<InLayout>::new()
        .history(Rc::new(MemoryHistory::new("/w/1")))
        .render(move |route| {
            *finding.borrow_mut() = Environment::<RouterKey>::new().get();

            Text::new(route.0.path())
        });
    let mut window = Window::sized(router, WIDTH, HEIGHT);

    settle(&mut window);

    let navigator = found.borrow().clone();

    for url in ["/w/2", "/home", "/other"] {
        go(&mut window, &navigator, url);
    }

    let read = READ_IN_LAYOUT.with_borrow(Vec::clone);

    assert!(read.iter().all(|url| url.starts_with("/w")), "{read:?}");

    let runs = read.len();

    go(&mut window, &navigator, "/more");

    assert_eq!(READ_IN_LAYOUT.with_borrow(Vec::len), runs);

    for _ in 0..3 {
        back(&mut window, &navigator);
    }

    go(&mut window, &navigator, "/w/3");

    assert_eq!(
        READ_IN_LAYOUT.with_borrow(|read| read.last().cloned()),
        Some("/w/3".to_owned())
    );
}

/// A page whose body is made again each time that the router shows it, and writes in the query when Back came to it.
struct Restless {
    is_back: Rc<Cell<bool>>,
    /// Whether the page was shown as its body was made, and at each run of the effect that the body made.
    shown: Rc<RefCell<Vec<(&'static str, bool)>>>,
}

impl Component for Restless {
    fn body(&self) -> impl IntoView {
        let navigator = Environment::<RouterKey>::new().get();
        let shown = self.shown.clone();
        let is_shown = untrack(|| navigator.is_page_shown());

        shown.borrow_mut().push(("body", is_shown));

        if self.is_back.take() {
            navigator.replace_query("back", "yes");
        }

        effect(move || {
            let is_shown = navigator.is_page_shown();

            shown.borrow_mut().push(("effect", is_shown));
        });

        Text::new("Restless")
    }
}

#[test]
fn a_page_that_back_returns_to_is_shown_as_its_view_is_made_again() {
    let shown: Rc<RefCell<Vec<(&'static str, bool)>>> = Rc::default();
    let is_back = Rc::new(Cell::new(false));
    let (log, returning) = (shown.clone(), is_back.clone());
    let page = move |path: &str| {
        if path == "/" {
            Restless {
                is_back: returning.clone(),
                shown: log.clone(),
            }
            .into_view()
        } else {
            Text::new("Other").into_view()
        }
    };
    let (mut window, navigator) = showing(page, |router| router);

    go(&mut window, &navigator, "/a");
    shown.borrow_mut().clear();
    is_back.set(true);
    back(&mut window, &navigator);

    let shown = shown.borrow();

    assert!(!shown.is_empty(), "the body was made again");
    assert!(shown.iter().all(|(_, is_shown)| *is_shown), "{shown:?}");
    assert_eq!(navigator.query("back").as_deref(), Some("yes"));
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
                Command::Scroll(scroll) => collect(&scroll.children, found),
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
        router
            .transition(Transition::page_slide())
            .animation(Animation::linear(1.0))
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

#[test]
fn a_page_that_slides_with_a_bounce_stops_at_its_place() {
    set_frame_time(100.0);

    let log = Log::default();
    let mut window = routed(&log, |router| {
        router
            .transition(Transition::page_slide())
            .animation(Animation::spring(0.5, 0.2))
    });
    let navigator = log.navigator("/");
    let mut time = 100.0;

    for goes_back in [false, true] {
        if goes_back {
            back(&mut window, &navigator);
        } else {
            go(&mut window, &navigator, "/a");
        }

        for _ in 0..60 {
            time += 0.02;
            set_frame_time(time);
            window.relayout();

            let over = drawn_at(&window).last().copied().unwrap_or(0.0);

            assert!((0.0..=WIDTH).contains(&over), "{over} at {time}");
            assert!(
                clips(&window).iter().all(|(clip, _)| clip.width >= 0.0),
                "{:?} at {time}",
                clips(&window)
            );
        }

        time += 20.0;
        set_frame_time(time);
        settle(&mut window);
    }

    set_frame_time(0.0);
}

/// A black page that comes with a transition of its own the first time, and with none when it is made again.
struct OnceMoving {
    made: Rc<Cell<u32>>,
}

impl Component for OnceMoving {
    fn body(&self) -> impl IntoView {
        let page = Rectangle.fill(common::black()).frame(WIDTH, HEIGHT);

        if self.made.replace(self.made.get() + 1) == 0 {
            page.transition(Transition::slide_to(Edges::TOP))
        } else {
            page
        }
    }
}

#[test]
fn a_page_that_has_no_transition_of_its_own_any_more_leaves_by_that_of_the_slot() {
    set_frame_time(100.0);

    let made = Rc::new(Cell::new(0));
    let page = move |path: &str| {
        if path == "/" {
            OnceMoving { made: made.clone() }.into_view()
        } else {
            Text::new("Other").into_view()
        }
    };
    let (mut window, navigator) = showing(page, |router| {
        router
            .transition(Transition::slide_to(Edges::LEADING))
            .animation(Animation::linear(1.0))
    });
    let come_to_rest = |window: &mut Window, time: f64| {
        set_frame_time(time);
        drawn_at(window);
        settle(window);
    };

    go(&mut window, &navigator, "/a");
    come_to_rest(&mut window, 105.0);
    back(&mut window, &navigator);
    come_to_rest(&mut window, 110.0);

    assert_eq!(drawn_at(&window), [0.0]);

    go(&mut window, &navigator, "/b");
    set_frame_time(110.5);
    window.relayout();

    let drawn = drawn_at(&window);

    assert_eq!(drawn.len(), 1, "it is on its way out");
    assert!(near(drawn[0], -0.5 * WIDTH), "{drawn:?}");

    set_frame_time(0.0);
}

fn swipe(window: &mut Window, phase: GesturePhase, dx: f32, time: f64) {
    swipe_at(window, Point::new(150.0, 100.0), phase, dx, time);
}

fn swipe_at(window: &mut Window, at: Point, phase: GesturePhase, dx: f32, time: f64) {
    let mut event = ScrollEvent::new(at, dx, 0.0);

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
    assert!(!navigator.is_page_shown());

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

/// Swipes to the right by 150 points in `steps` moves of a hundredth of a second each, from `time` on.
fn drag_back(window: &mut Window, steps: u32, time: f64) -> f64 {
    swipe(window, GesturePhase::Began, 0.0, time);

    for step in 1..=steps {
        let now = time + f64::from(step) * 0.01;

        swipe(window, GesturePhase::Changed, -150.0 / steps as f32, now);
    }

    time + f64::from(steps) * 0.01
}

#[test]
fn a_page_that_is_let_go_of_goes_on_as_fast_as_the_fingers_were() {
    set_frame_time(100.0);

    let log = Log::default();
    let mut window = routed(&log, |router| router);
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");

    // 1500 points a second.
    let lifted = drag_back(&mut window, 10, 1.0);

    swipe(&mut window, GesturePhase::Ended, 0.0, lifted + 0.01);
    set_frame_time(100.0 + 1.0 / 60.0);
    window.relayout();

    let drawn = drawn_at(&window);

    assert!(drawn[1] > 150.0 + 15.0, "{drawn:?}");
    assert!(drawn[1] < 150.0 + 26.0, "{drawn:?}");

    set_frame_time(0.0);
}

#[test]
fn fingers_that_turn_round_do_not_go_back() {
    set_frame_time(100.0);

    let log = Log::default();
    let mut window = routed(&log, |router| router);
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");

    // More than half of the way there, and quickly toward where it was.
    let turned = drag_back(&mut window, 10, 1.0) + 0.2;

    swipe(&mut window, GesturePhase::Changed, 10.0, turned);
    swipe(&mut window, GesturePhase::Changed, 10.0, turned + 0.01);
    swipe(&mut window, GesturePhase::Changed, 10.0, turned + 0.02);
    swipe(&mut window, GesturePhase::Ended, 0.0, turned + 0.03);

    assert!(!navigator.is_page_shown());

    set_frame_time(102.0);
    settle(&mut window);

    assert_eq!(drawn_at(&window), [0.0]);

    set_frame_time(0.0);
}

/// The coasting that the system adds to a swipe that was let go of.
fn coast(window: &mut Window, phase: GesturePhase, dx: f32, dy: f32, time: f64) {
    let mut event = ScrollEvent::new(Point::new(150.0, 100.0), dx, dy);

    event.precise = true;
    event.phase = phase;
    event.momentum = true;
    event.time = time;

    window.events.scroll(event);
    settle(window);
}

#[test]
fn coasting_after_a_swipe_back_moves_neither_the_next_page_nor_a_scroll_view_around() {
    set_frame_time(100.0);

    let log = Log::default();
    let pages = log.clone();
    let position = ScrollPosition::new();
    let router = Router::untyped()
        .history(Rc::new(MemoryHistory::new("/")))
        .render(move |route| pages.page(route));
    let below = Rectangle.fill(Color::WHITE).frame(WIDTH, 400.0);
    let view = ScrollView::new(VStack::new().spacing(0.0).child(router).child(below))
        .position(position.clone())
        .frame(WIDTH, HEIGHT);
    let mut window = Window::sized(view, WIDTH, HEIGHT);

    settle(&mut window);

    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");
    go(&mut window, &navigator, "/b");

    let lifted = drag_back(&mut window, 10, 1.0);

    swipe(&mut window, GesturePhase::Ended, 0.0, lifted + 0.01);
    coast(&mut window, GesturePhase::Began, -30.0, 2.0, 1.2);

    // The page of the swipe is in place, and the system still coasts.
    set_frame_time(102.0);
    settle(&mut window);
    settle(&mut window);

    for step in 0..10 {
        let now = 1.3 + f64::from(step) * 0.01;

        coast(&mut window, GesturePhase::Changed, -20.0, 5.0, now);
    }

    coast(&mut window, GesturePhase::Ended, 0.0, 0.0, 1.5);

    assert_eq!(log.ended(), ["/b"]);
    assert!(log.navigator("/a").is_page_shown());
    assert_eq!(drawn_at(&window), [0.0]);
    assert!(near(position.offset().y, 0.0), "{:?}", position.offset());

    set_frame_time(0.0);
}

#[test]
fn another_swipe_does_not_wait_for_the_end_of_a_slide_that_is_all_but_over() {
    set_frame_time(100.0);

    let log = Log::default();
    let mut window = routed(&log, |router| {
        router
            .transition(Transition::page_slide())
            .animation(Animation::linear(1.0))
    });
    let navigator = log.navigator("/");

    go(&mut window, &navigator, "/a");
    set_frame_time(102.0);
    settle(&mut window);
    go(&mut window, &navigator, "/b");

    // Half way it does wait.
    set_frame_time(102.5);
    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -40.0, 1.1);

    assert!(near(drawn_at(&window)[1], 150.0), "{:?}", drawn_at(&window));

    set_frame_time(102.97);
    swipe(&mut window, GesturePhase::Changed, -40.0, 1.2);

    assert!(near(drawn_at(&window)[1], 40.0), "{:?}", drawn_at(&window));

    set_frame_time(0.0);
}

/// The rectangle of each clip that is drawn, where it is in the window, and the height of each black page in it.
fn clips(window: &Window) -> Vec<(Rect, Vec<f32>)> {
    fn heights(commands: &[Command], found: &mut Vec<f32>) {
        for command in commands {
            match command {
                Command::Clip(clip) => heights(&clip.children, found),
                Command::Rect(rect) if is_black(&rect.fill) => found.push(rect.rect.height),
                _ => {}
            }
        }
    }

    fn collect(commands: &[Command], up: f32, found: &mut Vec<(Rect, Vec<f32>)>) {
        for command in commands {
            match command {
                Command::Clip(clip) => {
                    let mut inside = Vec::new();

                    heights(&clip.children, &mut inside);
                    found.push((clip.rect.translated(0.0, -up), inside));
                }
                Command::Scroll(scroll) => collect(&scroll.children, up + scroll.offset.y, found),
                _ => {}
            }
        }
    }

    let mut found = Vec::new();

    collect(
        &window.tree.paint(window.root, 1.0).commands,
        0.0,
        &mut found,
    );

    found
}

fn find(window: &Window, from: ElementId, name: &str) -> Option<ElementId> {
    if window.tree.name(from) == Some(name) {
        return Some(from);
    }

    window
        .tree
        .children(from)
        .into_iter()
        .find_map(|child| find(window, child, name))
}

fn slot_height(window: &Window) -> f32 {
    let slot = find(window, window.root, "Slot").expect("a slot");

    window.tree.frame(slot).expect("a frame").height
}

/// Black pages of 260 points in a window with a bar of 40 points over a scroll view, which has the router in a padding
/// of 20 points with `above` over it. The first page is 120 points high, `/flexible` is as high as it is let be, and the others are 50.
fn padded(above: impl IntoView) -> (Window, Navigator) {
    let navigator: Rc<RefCell<Option<Navigator>>> = Rc::default();
    let seen = navigator.clone();
    let router = Router::untyped()
        .history(Rc::new(MemoryHistory::new("/")))
        .render(move |route| {
            let height = match route.url().path().as_str() {
                "/" => Some(120.0),
                "/flexible" => None,
                _ => Some(50.0),
            };

            Seen {
                navigator: seen.clone(),
                height,
            }
            .into_view()
        });
    let inside = VStack::new()
        .spacing(0.0)
        .child(above)
        .child(router)
        .padding(20.0);
    let view = VStack::new()
        .spacing(0.0)
        .child(Rectangle.fill(Color::WHITE).frame(WIDTH, 40.0))
        .child(ScrollView::new(inside).frame(WIDTH, HEIGHT - 40.0));
    let mut window = Window::sized(view, WIDTH, HEIGHT);

    settle(&mut window);

    let navigator = navigator.borrow().clone().expect("a page");

    (window, navigator)
}

struct Seen {
    navigator: Rc<RefCell<Option<Navigator>>>,
    /// As high as it is let be where there is none.
    height: Option<f32>,
}

impl Component for Seen {
    fn body(&self) -> impl IntoView {
        *self.navigator.borrow_mut() = Some(Environment::<RouterKey>::new().get());

        let black = Rectangle.fill(common::black());

        match self.height {
            Some(height) => black.frame(260.0, height).into_view(),
            None => black.frame_with(|frame| frame.width(260.0)).into_view(),
        }
    }
}

#[test]
fn a_page_slides_across_what_is_free_around_the_slot_over_one_that_is_not_cut_off() {
    set_frame_time(100.0);

    let (mut window, navigator) = padded(View::empty());

    go(&mut window, &navigator, "/a");
    assert!(near(slot_height(&window), 50.0));

    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -75.0, 1.1);

    // Across the whole scroll view, and not only in the padding. The page below is as high as it is.
    let drawn = clips(&window);

    assert_eq!(drawn.len(), 2, "{drawn:?}");
    assert_eq!(drawn[0].0, Rect::new(0.0, 40.0, 75.0, 160.0));
    assert_eq!(drawn[0].1, [120.0]);
    assert_eq!(drawn[1].0, Rect::new(0.0, 40.0, WIDTH, 160.0));
    assert_eq!(drawn[1].1, [50.0]);

    // The room under the slot goes with the page, and not at once as it is there.
    assert!(near(slot_height(&window), 50.0 + 70.0 * 0.25));

    swipe(&mut window, GesturePhase::Changed, -75.0, 1.2);
    swipe(&mut window, GesturePhase::Ended, 0.0, 1.5);

    assert!(near(slot_height(&window), 50.0 + 70.0 * 0.5));

    let mut before = slot_height(&window);

    for frame in 1..=6 {
        set_frame_time(100.0 + f64::from(frame) * 0.02);
        window.tree.tick_frame();
        window.relayout();

        let now = slot_height(&window);

        assert!(now > before && now < 120.0, "{before} then {now}");

        before = now;
    }

    set_frame_time(102.0);
    window.tree.tick_frame();
    settle(&mut window);
    settle(&mut window);

    assert!(near(slot_height(&window), 120.0));
    assert!(clips(&window).is_empty());

    set_frame_time(0.0);
}

#[test]
fn a_swipe_that_is_taken_back_leaves_the_slot_as_high_as_it_was() {
    set_frame_time(100.0);

    let (mut window, navigator) = padded(View::empty());

    // To a page that is as high as the one before, and from there to one that is higher.
    go(&mut window, &navigator, "/a");
    go(&mut window, &navigator, "/");

    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -75.0, 1.1);

    // It does not get lower for a page that may not come: a scroll view around would lose its place.
    assert!(near(slot_height(&window), 120.0));

    swipe(&mut window, GesturePhase::Ended, 0.0, 1.5);
    set_frame_time(102.0);
    window.tree.tick_frame();
    settle(&mut window);

    assert!(near(slot_height(&window), 120.0));
    assert!(clips(&window).is_empty());

    set_frame_time(0.0);
}

#[test]
fn a_page_slides_up_to_what_is_beside_the_slot() {
    set_frame_time(100.0);

    let bar = Rectangle.fill(Color::WHITE).frame(260.0, 30.0);
    let (mut window, navigator) = padded(bar);

    go(&mut window, &navigator, "/a");
    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -75.0, 1.1);

    // To the sides and down it is free, and above is the bar.
    let drawn = clips(&window);

    assert_eq!(drawn[1].0, Rect::new(0.0, 90.0, WIDTH, 110.0));

    set_frame_time(0.0);
}

#[test]
fn a_page_that_slides_out_does_not_take_the_height_of_the_other() {
    set_frame_time(100.0);

    let (mut window, navigator) = padded(View::empty());

    // One that is as high as it is let be.
    go(&mut window, &navigator, "/flexible");

    window.tree.paint(window.root, 1.0);

    let height = slot_height(&window);
    let lifted = drag_back(&mut window, 10, 1.0);

    swipe(&mut window, GesturePhase::Ended, 0.0, lifted + 0.01);

    let heights: Vec<f32> = clips(&window)
        .into_iter()
        .flat_map(|(_, heights)| heights)
        .collect();

    assert_eq!(heights, [120.0, height]);

    set_frame_time(0.0);
}

/// The place of a swipe in the window of [`padded`]: on the page, beside it, under it, and on the bar over it.
const ON_PAGE: Point = Point::new(150.0, 80.0);
const IN_PADDING: Point = Point::new(8.0, 80.0);
const UNDER_PAGE: Point = Point::new(150.0, 180.0);
const ON_BAR: Point = Point::new(150.0, 20.0);

/// How far the page of [`padded`] is moved by a swipe that begins at `at`, if it is.
fn moved_from(at: Point) -> Option<f32> {
    set_frame_time(100.0);

    let (mut window, navigator) = padded(View::empty());

    go(&mut window, &navigator, "/a");
    window.tree.paint(window.root, 1.0);

    swipe_at(&mut window, at, GesturePhase::Began, 0.0, 1.0);
    swipe_at(&mut window, at, GesturePhase::Changed, -75.0, 1.1);

    let drawn = clips(&window);

    set_frame_time(0.0);

    drawn.first().map(|(rect, _)| rect.width)
}

#[test]
fn a_swipe_begins_wherever_the_pages_slide_and_not_on_what_is_beside_them() {
    assert_eq!(moved_from(ON_PAGE), Some(75.0));
    assert_eq!(moved_from(IN_PADDING), Some(75.0));
    assert_eq!(moved_from(UNDER_PAGE), Some(75.0));
    assert_eq!(moved_from(ON_BAR), None);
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

    assert!(!navigator.is_page_shown());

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

    assert!(!navigator.is_page_shown());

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

    assert!(!navigator.is_page_shown());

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
