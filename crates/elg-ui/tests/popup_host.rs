//! Floating content for the screen is given to the host of popup windows when there is one, and
//! drawn in the window when there is none.

mod common;

use common::{Window, square};
use elg_geometry::{Point, Rect};
use elg_platform::PointerButton;
use elg_reactive::State;
use elg_ui::{
    ContextMenuExt, EffectsExt, EnvironmentExt, FloatingBoundary, FloatingExt, FloatingOptions,
    IntoView, PointerKind, PopupHost, PopupHostKey, PopupRequest, TooltipExt, ViewExt,
    window_layer,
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
