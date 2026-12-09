//! The navigation stack: pages on a root by a path of routes, one shown at a time.

mod common;

use common::Window;
use elg_animation::set_frame_time;
use elg_display::Command;
use elg_geometry::{Point, Rect};
use elg_platform::{GesturePhase, Key, Modifiers};
use elg_reactive::State;
use elg_ui::{
    BarNavigationStackStyle, Button, IntoView, KeyEvent, KeyKind, NavigationStack,
    NavigationStackConfiguration, NavigationStackOptions, NavigationStackStyle,
    NavigationStackStyleExt, PageTransition, ScrollEvent, Text, View,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn layout(window: &mut Window) {
    window.frame();
    window.relayout();
    window.relayout();
    window.changed();
}

/// A stack of pages of numbers, in a window of 300 by 200.
fn stack(
    path: &State<Vec<i32>>,
    options: NavigationStackOptions<i32>,
    mounts: &Rc<RefCell<Vec<i32>>>,
) -> View {
    let mounts = mounts.clone();

    NavigationStack::new(path.clone(), Text::new("Home"), move |route: &i32| {
        mounts.borrow_mut().push(*route);

        Text::new(format!("Page {route}")).into_view()
    })
    .options(options)
    .into_view()
}

fn immediately() -> NavigationStackOptions<i32> {
    NavigationStackOptions {
        transition: PageTransition::None,
        animation: None,
        ..NavigationStackOptions::default()
    }
}

fn push(window: &mut Window, path: &State<Vec<i32>>, route: i32) {
    path.update(|routes| routes.push(route));
    layout(window);
}

/// The configuration a style was last given.
struct Recording(Rc<RefCell<Option<NavigationStackConfiguration>>>);

impl NavigationStackStyle for Recording {
    fn make_body(&self, stack: NavigationStackConfiguration) -> View {
        *self.0.borrow_mut() = Some(stack.clone());

        stack.pages()
    }
}

#[test]
fn the_style_gets_the_titles_and_goes_back() {
    let path = State::new(Vec::<i32>::new());
    let seen = Rc::new(RefCell::new(None));
    let mut window = Window::sized(
        NavigationStack::new(path.clone(), Text::new("Home"), |_: &i32| {
            Text::new("Page").into_view()
        })
        .options(NavigationStackOptions {
            root_title: elg_ui::IntoProp::into_prop("Notes".to_owned()),
            title: Some(Rc::new(|id: &i32| format!("Note {id}"))),
            ..NavigationStackOptions::default()
        })
        .into_view()
        .navigation_stack_style(Recording(seen.clone())),
        300.0,
        200.0,
    );
    let stack = seen.borrow().clone().expect("the style is asked once");

    assert_eq!(stack.titles(), ["Notes"]);
    assert!(!stack.can_go_back());

    push(&mut window, &path, 7);

    assert_eq!(stack.titles(), ["Notes", "Note 7"]);
    assert!(stack.can_go_back());

    stack.back();
    layout(&mut window);

    assert!(path.get().is_empty());
}

#[test]
fn pages_slide_or_fade_while_they_change_and_change_at_once_for_none() {
    for transition in [
        PageTransition::Slide,
        PageTransition::Fade,
        PageTransition::None,
    ] {
        set_frame_time(100.0);

        let path = State::new(Vec::<i32>::new());
        let mounts = Rc::default();
        let mut window = Window::sized(
            stack(
                &path,
                NavigationStackOptions {
                    transition,
                    ..NavigationStackOptions::default()
                },
                &mounts,
            ),
            300.0,
            200.0,
        );

        assert!(!window.tree.paint(window.root, 1.0).animating);

        push(&mut window, &path, 1);

        assert_eq!(
            window.tree.paint(window.root, 1.0).animating,
            transition != PageTransition::None,
            "{transition:?}"
        );

        set_frame_time(110.0);
        layout(&mut window);
        window.tree.paint(window.root, 1.0);
        layout(&mut window);

        assert!(
            !window.tree.paint(window.root, 1.0).animating,
            "{transition:?} is over"
        );
    }

    set_frame_time(0.0);
}

#[test]
fn the_page_that_slides_in_is_where_the_progress_says_and_the_one_below_moves_a_little() {
    set_frame_time(100.0);

    let path = State::new(Vec::<i32>::new());
    let mounts = Rc::default();
    let mut window = Window::sized(
        stack(
            &path,
            NavigationStackOptions {
                animation: Some(elg_animation::Animation::linear(1.0)),
                ..NavigationStackOptions::default()
            },
            &mounts,
        ),
        300.0,
        200.0,
    );

    push(&mut window, &path, 1);
    set_frame_time(100.5);

    let drawn = window.tree.paint(window.root, 1.0).commands;
    let Command::Clip(clip) = &drawn[0] else {
        panic!("{drawn:?}");
    };
    let glyph_xs: Vec<f32> = clip
        .children
        .iter()
        .filter_map(|command| match command {
            Command::Glyphs(run) => run.glyphs.first().map(|glyph| glyph.x),
            _ => None,
        })
        .collect();

    // Halfway: the new page is half a width in, and the old one moved back by a share of that.
    assert_eq!(glyph_xs.len(), 2, "{glyph_xs:?}");
    assert!(near(glyph_xs[0], -45.0), "{glyph_xs:?}");
    assert!(near(glyph_xs[1], 150.0), "{glyph_xs:?}");

    set_frame_time(0.0);
}

#[test]
fn pages_below_stay_alive_and_a_page_goes_when_its_route_leaves_the_path() {
    let path = State::new(Vec::<i32>::new());
    let mounts = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::sized(stack(&path, immediately(), &mounts), 300.0, 200.0);

    push(&mut window, &path, 1);
    push(&mut window, &path, 2);
    push(&mut window, &path, 3);

    assert_eq!(*mounts.borrow(), [1, 2, 3], "each is made once");

    let before = window.tree.len();

    path.update(|routes| {
        routes.pop();
    });
    layout(&mut window);

    assert!(window.tree.len() < before, "the page that went is removed");
    assert_eq!(*mounts.borrow(), [1, 2, 3]);

    // Replacing a route makes its page again, and those after it.
    path.set(vec![1, 5]);
    layout(&mut window);

    assert_eq!(*mounts.borrow(), [1, 2, 3, 5]);
}

#[test]
fn what_the_page_made_ends_with_it() {
    let path = State::new(Vec::<i32>::new());
    let state = State::new(0);
    let runs = Rc::new(Cell::new(0));
    let (read, counted) = (state.clone(), runs.clone());
    let mut window = Window::sized(
        NavigationStack::new(path.clone(), Text::new("Home"), move |_: &i32| {
            let (read, counted) = (read.clone(), counted.clone());

            Text::new(elg_ui::Prop::from_fn(move || {
                counted.set(counted.get() + 1);

                read.get().to_string()
            }))
            .into_view()
        })
        .options(immediately())
        .into_view(),
        300.0,
        200.0,
    );

    push(&mut window, &path, 1);

    let made = runs.get();

    path.set(Vec::new());
    layout(&mut window);
    state.set(1);
    layout(&mut window);

    assert_eq!(runs.get(), made, "its effects have ended");
}

#[test]
fn a_covered_page_takes_no_focus() {
    let path = State::new(Vec::<i32>::new());
    let mut window = Window::sized(
        NavigationStack::new(path.clone(), Button::new("Root", || {}), |_: &i32| {
            Button::new("Page", || {}).into_view()
        })
        .options(immediately())
        .into_view(),
        300.0,
        200.0,
    );

    assert_eq!(window.focus.order(window.root).len(), 1);

    push(&mut window, &path, 1);

    let order = window.focus.order(window.root);

    assert_eq!(order.len(), 1, "only the button of the page that shows");

    path.set(Vec::new());
    layout(&mut window);

    assert_eq!(window.focus.order(window.root).len(), 1);
}

#[test]
fn the_window_has_no_focus_when_the_page_that_had_it_is_covered() {
    let path = State::new(Vec::<i32>::new());
    let mut window = Window::sized(
        NavigationStack::new(path.clone(), Button::new("Root", || {}), |_: &i32| {
            Button::new("Page", || {}).into_view()
        })
        .options(immediately())
        .into_view(),
        300.0,
        200.0,
    );
    let button = window.focus.order(window.root)[0];

    window.focus.focus(Some(button), true, true);

    push(&mut window, &path, 1);

    assert_eq!(window.focus.focused(), None);
}

#[test]
fn alt_left_goes_back_unless_back_gestures_are_off() {
    for gestures in [true, false] {
        let path = State::new(vec![1]);
        let mut window = Window::sized(
            NavigationStack::new(path.clone(), Text::new("Home"), |_: &i32| {
                Text::new("P").into_view()
            })
            .options(NavigationStackOptions {
                back_gestures: gestures,
                ..immediately()
            })
            .into_view(),
            300.0,
            200.0,
        );

        layout(&mut window);

        let mut event = KeyEvent::new(KeyKind::Down, Key::Left);

        event.modifiers = Modifiers {
            alt: true,
            ..Modifiers::default()
        };

        window.events.key(event);
        layout(&mut window);

        assert_eq!(path.get().is_empty(), gestures);
    }
}

#[test]
fn the_bar_shows_the_title_and_a_back_button_with_the_title_of_the_page_before() {
    let path = State::new(Vec::<i32>::new());
    let mut window = Window::sized(
        NavigationStack::new(path.clone(), Text::new("Home"), |route: &i32| {
            Text::new(format!("Page {route}")).into_view()
        })
        .options(NavigationStackOptions {
            root_title: elg_ui::IntoProp::into_prop("Inbox".to_owned()),
            title: Some(Rc::new(|route: &i32| format!("Page {route}"))),
            ..immediately()
        })
        .into_view()
        .navigation_stack_style(BarNavigationStackStyle::default()),
        360.0,
        160.0,
    );

    layout(&mut window);

    let rects = |window: &Window| -> Vec<Rect> {
        window
            .tree
            .paint(window.root, 1.0)
            .commands
            .into_iter()
            .filter_map(|command| match command {
                Command::Rect(rect) => Some(rect.rect),
                _ => None,
            })
            .collect()
    };

    // The bar is 44 high, with a line under it, and the page starts below.
    let at_root = rects(&window);

    assert!(
        at_root
            .iter()
            .any(|rect| *rect == Rect::new(0.0, 0.0, 360.0, 44.0)),
        "{at_root:?}"
    );
    assert!(
        at_root
            .iter()
            .any(|rect| *rect == Rect::new(0.0, 44.0, 360.0, 1.0)),
        "{at_root:?}"
    );

    let buttons = window.focus.order(window.root).len();

    assert_eq!(buttons, 0, "no back button at the root");

    push(&mut window, &path, 1);

    assert_eq!(window.focus.order(window.root).len(), 1, "a back button");

    // It goes back.
    let back = window.focus.order(window.root)[0];
    let frame = window.tree.frame(back).unwrap();

    window.click(frame.x + frame.width / 2.0, frame.y + frame.height / 2.0);
    layout(&mut window);

    assert!(path.get().is_empty());
}

fn swipe(window: &mut Window, phase: GesturePhase, dx: f32, time: f64) {
    let mut event = ScrollEvent::new(Point::new(150.0, 100.0), dx, 0.0);

    event.precise = true;
    event.phase = phase;
    event.time = time;

    window.events.scroll(event);
    layout(window);
}

#[test]
fn a_swipe_to_the_right_with_two_fingers_goes_back_when_it_goes_far_enough() {
    set_frame_time(100.0);

    let path = State::new(vec![1]);
    let mounts = Rc::default();
    let mut window = Window::sized(stack(&path, immediately(), &mounts), 300.0, 200.0);

    layout(&mut window);

    // A long way: the fingers move toward the start.
    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -60.0, 1.1);
    swipe(&mut window, GesturePhase::Changed, -60.0, 1.2);
    swipe(&mut window, GesturePhase::Ended, 0.0, 1.5);

    assert!(path.get().is_empty());

    // A short one, let go slowly, snaps back.
    let path = State::new(vec![1]);
    let mut window = Window::sized(stack(&path, immediately(), &mounts), 300.0, 200.0);

    layout(&mut window);
    swipe(&mut window, GesturePhase::Began, 0.0, 1.0);
    swipe(&mut window, GesturePhase::Changed, -20.0, 1.1);
    swipe(&mut window, GesturePhase::Ended, 0.0, 2.0);

    assert_eq!(path.get(), [1]);

    // Up and down is not a swipe back.
    let mut event = ScrollEvent::new(Point::new(150.0, 100.0), 2.0, 40.0);

    event.precise = true;
    event.phase = GesturePhase::Began;

    window.events.scroll(event);

    set_frame_time(0.0);
}
