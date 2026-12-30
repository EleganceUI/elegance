//! Floating content for the screen is given to the host of popup windows when there is one, and
//! drawn in the window when there is none.

mod common;

use common::{Clock, Window, square};
use elg_animation::{Animation, Transition};
use elg_geometry::{Point, Rect};
use elg_paint::ShapeStyle;
use elg_platform::{Key, PointerButton};
use elg_reactive::State;
use elg_render::display::Command;
use elg_test::{TestWindow, TestWindowOptions};
use elg_ui::{
    Button, EnvironmentExt, EnvironmentValues, EventDispatcher, EventExt, FloatingBoundary,
    FloatingOptions, FocusManager, If, IntoView, KeyEvent, KeyKind, LayoutExt, Menu, Mount,
    OpenedFromKey, OverlayExt, PointerKind, PopupExit, PopupHost, PopupHostKey, PopupMotion,
    PopupRequest, ScrollPosition, ScrollView, StyleExt, TreeRef, VStack, View, window_layer,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Default)]
struct Recording {
    opened: RefCell<Vec<(u64, Rect)>>,
    closed: RefCell<Vec<u64>>,
    moved: RefCell<Vec<(u64, Rect)>>,
    /// What to call to close a popup as the user does.
    on_close: RefCell<Vec<Rc<dyn Fn()>>>,
    made: Cell<u32>,
    /// Whether each popup asked for was a tooltip.
    tooltips: RefCell<Vec<bool>>,
    /// What the content of each was made in.
    environments: RefCell<Vec<EnvironmentValues>>,
}

impl PopupHost for Recording {
    fn open(&self, request: PopupRequest) -> u64 {
        let popup = u64::from(self.made.get()) + 1;

        self.made.set(popup as u32);
        self.opened.borrow_mut().push((popup, request.anchor));
        self.tooltips.borrow_mut().push(request.tooltip);

        // The content is made as the app makes it, which reads the environment it is made in.
        let _ = (request.content)(&request.environment);
        self.on_close.borrow_mut().push(request.on_close);
        self.environments.borrow_mut().push(request.environment);

        popup
    }

    fn close(&self, popup: u64) {
        self.closed.borrow_mut().push(popup);
    }

    fn close_menus(&self, _from_level: i32) {}

    fn move_to(&self, popup: u64, anchor: Rect) {
        self.moved.borrow_mut().push((popup, anchor));
    }
}

fn layout(window: &mut Window) {
    window.frame();
    window.relayout();
    window.tree.paint(window.root, 1.0);
}

fn window(
    host: Option<Rc<Recording>>,
    shown: &State<bool>,
    offset: &State<f32>,
    boundary: FloatingBoundary,
) -> Window {
    let moving = *offset;
    let view = square()
        .frame(50.0, 20.0)
        .floating(
            shown.binding(),
            || {
                let _ = elg_ui::Environment::<elg_ui::ColorSchemeKey>::new().get();

                square().frame(80.0, 40.0)
            },
            FloatingOptions {
                boundary,
                ..FloatingOptions::default()
            },
        )
        .offset(
            elg_ui::Prop::from_fn(move || moving.get()),
            elg_ui::Prop::from_fn(|| 100.0_f32),
        );
    let view = match host {
        Some(host) => view
            .environment::<PopupHostKey>(Some(host as Rc<dyn PopupHost>))
            .into_view(),
        None => view.into_view(),
    };

    Window::sized(window_layer(view), 400.0, 300.0)
}

#[test]
fn content_for_the_screen_is_asked_of_the_host_with_where_its_view_is_and_goes_when_it_closes() {
    let host = Rc::new(Recording::default());
    let (shown, offset) = (State::new(false), State::new(100.0));
    let mut window = window(
        Some(host.clone()),
        &shown,
        &offset,
        FloatingBoundary::Screen,
    );

    layout(&mut window);
    assert!(host.opened.borrow().is_empty());

    shown.set(true);
    layout(&mut window);

    assert_eq!(
        *host.opened.borrow(),
        [(1, Rect::new(100.0, 100.0, 50.0, 20.0))]
    );

    // What it is near moves: the host is told, once.
    offset.set(160.0);
    layout(&mut window);
    layout(&mut window);

    assert_eq!(
        *host.moved.borrow(),
        [(1, Rect::new(160.0, 100.0, 50.0, 20.0))]
    );

    shown.set(false);
    layout(&mut window);

    assert_eq!(*host.closed.borrow(), [1]);
}

#[test]
fn a_popup_that_the_user_closes_sets_the_binding_false_and_the_host_is_not_asked_to_close_it() {
    let host = Rc::new(Recording::default());
    let (shown, offset) = (State::new(true), State::new(100.0));
    let mut window = window(
        Some(host.clone()),
        &shown,
        &offset,
        FloatingBoundary::Screen,
    );

    layout(&mut window);

    let close = host.on_close.borrow()[0].clone();

    close();
    layout(&mut window);

    assert!(!shown.get());
}

#[test]
fn content_with_no_host_or_for_the_window_is_drawn_in_the_window() {
    let (shown, offset) = (State::new(true), State::new(100.0));
    let mut without = window(None, &shown, &offset, FloatingBoundary::Screen);
    let host = Rc::new(Recording::default());
    let mut inside = window(
        Some(host.clone()),
        &shown,
        &offset,
        FloatingBoundary::Window,
    );

    layout(&mut without);
    layout(&mut inside);

    assert!(host.opened.borrow().is_empty());
    assert!(without.tree.paint(without.root, 1.0).commands.len() > 1);
}

#[test]
fn a_tooltip_for_the_screen_is_a_popup_that_is_a_tooltip_once_the_pointer_has_rested() {
    let host = Rc::new(Recording::default());
    let view = square()
        .frame(50.0, 20.0)
        .tooltip_view(
            || square().frame(80.0, 40.0).into_view(),
            |_| elg_ui::TooltipOptions {
                delay: 0.0,
                boundary: FloatingBoundary::Screen,
                ..elg_ui::TooltipOptions::default()
            },
        )
        .environment::<PopupHostKey>(Some(host.clone() as Rc<dyn PopupHost>));
    let mut window = Window::sized(window_layer(view), 400.0, 300.0);
    let clock = common::Clock::start();

    layout(&mut window);
    window.move_to(10.0, 10.0);
    clock.advance(1.0);
    layout(&mut window);
    clock.advance(1.0);
    layout(&mut window);

    assert_eq!(*host.tooltips.borrow(), [true]);
}

#[test]
fn a_view_is_asked_once_a_frame_where_its_menu_goes_and_the_window_of_one_that_is_gone_stays() {
    let host = Rc::new(Recording::default());
    let place = Rc::new(Cell::new(Some(Point::new(60.0, 20.0))));
    let asked = Rc::new(Cell::new(0));
    let (says, counts) = (place.clone(), asked.clone());
    let view = square()
        .frame(200.0, 100.0)
        .context_menu_with(
            || square().into_view(),
            move |options| {
                options.follow(move |_| {
                    let (says, counts) = (says.clone(), counts.clone());

                    move || {
                        counts.set(counts.get() + 1);
                        says.get()
                    }
                })
            },
        )
        .environment::<PopupHostKey>(Some(host.clone() as Rc<dyn PopupHost>));
    let mut window = Window::sized(window_layer(view), 200.0, 100.0);

    layout(&mut window);
    window.button(PointerKind::Down, 60.0, 20.0, PointerButton::Right, 1);
    window.button(PointerKind::Up, 60.0, 20.0, PointerButton::Right, 1);
    layout(&mut window);
    assert_eq!(host.opened.borrow().len(), 1);

    asked.set(0);
    place.set(Some(Point::new(60.0, 40.0)));
    window.tree.paint(window.root, 1.0);
    assert_eq!(asked.get(), 1);
    assert_eq!(host.moved.borrow().len(), 1);

    place.set(None);
    window.tree.paint(window.root, 1.0);
    assert_eq!(asked.get(), 2);
    window.frame();
    assert_eq!(host.moved.borrow().len(), 1);
    assert_eq!(*host.closed.borrow(), [1]);
}

#[test]
fn a_key_in_a_popup_whose_view_has_gone_still_comes_to_what_is_around_the_popup() {
    let host = Rc::new(Recording::default());
    let (shown, there) = (State::new(true), State::new(true));
    let opener = square().frame(50.0, 20.0).floating(
        shown.binding(),
        || square().frame(80.0, 40.0),
        FloatingOptions {
            boundary: FloatingBoundary::Screen,
            ..FloatingOptions::default()
        },
    );
    let view = If::new(there, opener)
        .into_view()
        .environment::<PopupHostKey>(Some(host.clone() as Rc<dyn PopupHost>));
    let mut window = Window::sized(window_layer(view), 400.0, 300.0);

    layout(&mut window);

    // The window of the popup, as the app makes it: what the app does is around the layer.
    let opened_from = host.environments.borrow()[0].get::<OpenedFromKey>();
    let heard = Rc::new(Cell::new(0));
    let counted = heard.clone();
    let tree = TreeRef::new();
    let around = window_layer(square()).on_key(move |event| {
        counted.set(counted.get() + u32::from(event.kind == KeyKind::Down));

        false
    });
    let mount = Mount::new(&tree, &around, EnvironmentValues::default());
    let layer = tree.children(mount.root())[0];
    let mut popup = EventDispatcher::new(&tree, layer, FocusManager::new(&tree));

    assert!(opened_from.is_some());

    popup.set_opened_from(opened_from);
    popup.key(KeyEvent::new(KeyKind::Down, Key::Function(5)));

    assert_eq!(heard.get(), 1);

    there.set(false);
    layout(&mut window);
    popup.key(KeyEvent::new(KeyKind::Down, Key::Function(5)));

    assert_eq!(heard.get(), 2);
}

#[test]
fn content_for_a_window_of_its_own_comes_in_with_its_motion() {
    let clock = Clock::start();
    let (content, _) = shown_by_a_host(PopupMotion::new(
        Transition::opacity(),
        Animation::linear(1.0),
    ));

    clock.advance(0.5);
    assert!((opacity_of(&content) - 0.5).abs() < 0.05);

    clock.advance(0.6);
    assert_eq!(opacity_of(&content), 1.0, "it is there");
}

#[test]
fn content_for_a_window_of_its_own_is_there_at_once_with_no_motion() {
    let _clock = Clock::start();

    assert_eq!(opacity_of(&shown_by_a_host(PopupMotion::none()).0), 1.0);
}

#[test]
fn content_for_a_window_of_its_own_goes_with_its_motion_when_the_host_starts_that() {
    let clock = Clock::start();
    let (content, exit) = shown_by_a_host(PopupMotion::new(
        Transition::opacity(),
        Animation::linear(1.0),
    ));

    clock.advance(1.1);
    assert!(exit.start());

    clock.advance(0.5);
    assert!((opacity_of(&content) - 0.5).abs() < 0.05);
    assert!(!exit.is_over());

    clock.advance(0.6);
    assert!(exit.is_over());
}

#[test]
fn content_for_a_window_of_its_own_with_no_motion_has_nothing_to_wait_for() {
    let _clock = Clock::start();
    let (_content, exit) = shown_by_a_host(PopupMotion::none());

    assert!(!exit.start());
    assert!(exit.is_over());
}

#[test]
fn content_for_a_window_of_its_own_that_only_comes_with_its_motion_has_nothing_to_wait_for() {
    let clock = Clock::start();
    let comes_only = Transition::asymmetric(Transition::opacity(), Transition::identity());
    let (content, exit) = shown_by_a_host(PopupMotion::new(comes_only, Animation::linear(1.0)));

    clock.advance(0.5);
    assert!((opacity_of(&content) - 0.5).abs() < 0.05);

    assert!(!exit.start(), "the window goes at once");
}

/// The content of a popup with this motion, in the window that a host makes for it, and how it goes.
fn shown_by_a_host(motion: PopupMotion) -> (Window, PopupExit) {
    let host = Rc::new(Keeping::default());
    let options = FloatingOptions {
        motion: Some(motion),
        ..FloatingOptions::default()
    };
    let shown = State::new(false);
    let view = square()
        .floating(shown.binding(), || square().into_view(), options)
        .environment::<PopupHostKey>(Some(host.clone() as Rc<dyn PopupHost>));
    let mut window = Window::new(window_layer(view));

    layout(&mut window);
    shown.set(true);
    layout(&mut window);

    let request = host.0.take().expect("it was asked for");

    (
        Window::new((request.content)(&request.environment)),
        request.exit,
    )
}

/// How opaque the most see-through thing is that the window draws.
fn opacity_of(window: &Window) -> f32 {
    let drawn = window.tree.paint(window.root, 1.0);

    drawn
        .commands
        .iter()
        .map(|command| match command {
            Command::Layer(layer) => layer.opacity,
            Command::Rect(rect) => match &rect.fill {
                ShapeStyle::Color(color) => color.a,
                _ => 1.0,
            },
            _ => 1.0,
        })
        .fold(1.0, f32::min)
}

/// Keeps what it is asked for last.
#[derive(Default)]
struct Keeping(RefCell<Option<PopupRequest>>);

impl PopupHost for Keeping {
    fn open(&self, request: PopupRequest) -> u64 {
        self.0.replace(Some(request));

        1
    }

    fn close(&self, _popup: u64) {}

    fn close_menus(&self, _from_level: i32) {}

    fn move_to(&self, _popup: u64, _anchor: Rect) {}
}

/// A window that shows `view` in `environment`, as an app makes one for a popup.
fn window_in(view: View, environment: EnvironmentValues) -> Window {
    let options = TestWindowOptions::raw(200.0, 200.0).environment(environment);
    let mut window = Window(TestWindow::with_options(window_layer(view), options));

    layout(&mut window);

    window
}

#[test]
fn the_arrows_scroll_in_a_popover_of_a_menu_and_not_in_the_menu() {
    let clock = Clock::start();
    let scrolled = |in_popover: bool| {
        let host = Rc::new(Keeping::default());
        let (menu_shown, popover_shown) = (State::new(false), State::new(false));
        let place = ScrollPosition::new();
        let given = place.clone();
        let list = move || {
            let rows = VStack::new()
                .child(Button::new("First", || {}))
                .child(square().frame(50.0, 900.0));

            ScrollView::new(rows)
                .position(given.clone())
                .frame(100.0, 100.0)
        };
        let button = square().menu(menu_shown, move || {
            Menu::new().child(if in_popover {
                square()
                    .frame(20.0, 20.0)
                    .popover(popover_shown.binding(), list.clone())
            } else {
                list()
            })
        });
        let mut environment = EnvironmentValues::default();

        environment.set::<PopupHostKey>(Some(host.clone() as Rc<dyn PopupHost>));

        let mut behind = window_in(button, environment);

        menu_shown.set(true);
        layout(&mut behind);

        let request = host.0.take().expect("the menu was asked for");
        let mut window = window_in(
            (request.content)(&request.environment),
            request.environment.clone(),
        );

        popover_shown.set(in_popover);
        layout(&mut window);
        window.press(Key::Tab);
        assert!(window.events.focus().focused().is_some());
        window.press(Key::Down);
        clock.advance(5.0);
        layout(&mut window);

        place.offset().y
    };

    assert_eq!(scrolled(false), 0.0);
    assert!(scrolled(true) > 0.0);
}
