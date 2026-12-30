//! What floats at a place in a view, such as a word or a point of a chart, instead of near all of the view.

mod common;

use common::{Clock, Window, square};
use elg_geometry::{Point, Rect};
use elg_reactive::State;
use elg_ui::{
    AnyPopoverStyle, AnyTooltipStyle, EnvironmentExt, FloatingAlignment, FloatingBoundary,
    IntoView, LayoutExt, MenuItem, OverlayExt, PlainPopoverStyle, PlainTooltipStyle,
    PopoverStyleKey, PopupHost, PopupHostKey, PopupRequest, ScrollEvent, ScrollView,
    TooltipStyleKey, VStack, View, window_layer,
};
use std::cell::RefCell;
use std::rc::Rc;

/// The word in the view that things are near: 40 by 10, 100 from the left and 50 from the top.
const WORD: Rect = Rect::new(100.0, 50.0, 40.0, 10.0);

fn window(view: impl IntoView) -> Window {
    let view = view
        .into_view()
        .environment::<PopoverStyleKey>(AnyPopoverStyle::new(PlainPopoverStyle))
        .environment::<TooltipStyleKey>(AnyTooltipStyle::new(PlainTooltipStyle));
    let mut window = Window::sized(window_layer(view), 400.0, 300.0);

    frame(&mut window);

    window
}

fn frame(window: &mut Window) {
    window.frame();
    window.relayout();
    window.tree.paint(window.root, 1.0);
    window.changed();
}

/// The view that has the word, which is 20 points from the corner of the window.
fn text() -> View {
    square().frame(300.0, 200.0)
}

fn in_place(view: impl IntoView) -> View {
    view.into_view().padding(20.0).frame_with(|frame| {
        frame
            .width(400.0)
            .height(300.0)
            .alignment(elg_geometry::Alignment::TOP_LEADING)
    })
}

fn panel() -> View {
    square().frame(80.0, 40.0)
}

#[test]
fn a_popover_is_at_the_place_and_goes_with_it_as_it_moves() {
    let (shown, word) = (State::new(true), State::new(WORD));
    let mut window = window(in_place(text().popover_with(shown, panel, |options| {
        options
            .at(word)
            .boundary(FloatingBoundary::Window)
            .alignment(FloatingAlignment::Start)
    })));

    // Under the word, 4 points away: the word is 20 points further than in the view.
    assert_eq!(window.floats_at(), Rect::new(120.0, 84.0, 80.0, 40.0));

    word.set(WORD.translated(-60.0, 30.0));
    frame(&mut window);

    assert_eq!(window.floats_at(), Rect::new(60.0, 114.0, 80.0, 40.0));

    // Where it opens again is where the word is then.
    shown.set(false);
    frame(&mut window);
    word.set(WORD);
    shown.set(true);
    frame(&mut window);

    assert_eq!(window.floats_at(), Rect::new(120.0, 84.0, 80.0, 40.0));
}

#[test]
fn a_place_that_moves_while_nothing_is_open_near_it_draws_nothing() {
    let (shown, word) = (State::new(false), State::new(WORD));
    let mut window = window(in_place(text().popover_with(shown, panel, |options| {
        options.at(word).boundary(FloatingBoundary::Window)
    })));
    let mut is_drawn_again = |by: f32| {
        window.tree.take_changed();
        word.set(WORD.translated(by, 0.0));
        window.frame();

        let changed = window.tree.take_changed();

        frame(&mut window);

        changed
    };

    assert!(!is_drawn_again(5.0));

    shown.set(true);
    is_drawn_again(6.0);
    assert!(is_drawn_again(7.0));

    shown.set(false);
    is_drawn_again(8.0);
    assert!(!is_drawn_again(9.0));
}

#[test]
fn a_menu_and_a_tooltip_are_at_the_place_too() {
    let word = State::new(WORD);
    let menu = window(in_place(text().menu_with(
        State::new(true),
        || MenuItem::new("Copy", || {}).into_view(),
        |options| options.at(word),
    )));
    let at = menu.floats_at();

    assert_eq!((at.x, at.y), (120.0, 84.0));

    let clock = Clock::start();
    let mut tooltip = window(in_place(text().tooltip_view(panel, |options| {
        options
            .at(move || word.get().translated(10.0, 0.0))
            .boundary(FloatingBoundary::Window)
    })));

    // It shows while the pointer rests anywhere on the view.
    tooltip.move_to(30.0, 30.0);
    clock.advance(1.0);
    tooltip.events.tick();
    frame(&mut tooltip);

    let at = tooltip.floats_at();

    assert_eq!((at.x, at.y), (130.0, 84.0));
}

#[test]
fn it_closes_once_the_place_is_scrolled_out_of_sight_and_not_the_view() {
    let shown = State::new(true);
    let view = text().popover_with(shown, panel, |options| {
        options.at(WORD).boundary(FloatingBoundary::Window)
    });
    let mut window = window(ScrollView::new(
        VStack::new()
            .spacing(0.0)
            .child(view)
            .child(square().frame(300.0, 2000.0)),
    ));
    let scroll = |window: &mut Window, by: f32| {
        let mut event = ScrollEvent::new(Point::new(10.0, 290.0), 0.0, by);

        event.precise = true;
        window.events.scroll(event);
        frame(window);
    };
    let before = window.floats_at();

    scroll(&mut window, 30.0);
    assert_eq!(window.floats_at(), before.translated(0.0, -30.0));

    scroll(&mut window, 29.0);
    assert!(shown.get(), "a point of the word is left");

    scroll(&mut window, 2.0);
    assert!(!shown.get());
}

/// What a popup in a window of its own is told to be near.
#[derive(Default)]
struct Places(RefCell<Vec<Rect>>);

impl PopupHost for Places {
    fn open(&self, request: PopupRequest) -> u64 {
        self.0.borrow_mut().push(request.anchor);

        1
    }

    fn close(&self, _: u64) {}

    fn close_menus(&self, _: i32) {}

    fn move_to(&self, _: u64, anchor: Rect) {
        self.0.borrow_mut().push(anchor);
    }
}

#[test]
fn a_popup_in_a_window_of_its_own_is_told_where_the_place_is() {
    let places = Rc::new(Places::default());
    let word = State::new(WORD);
    let view = in_place(text().popover_with(State::new(true), panel, |options| options.at(word)));
    let mut window =
        window(view.environment::<PopupHostKey>(Some(places.clone() as Rc<dyn PopupHost>)));
    let in_the_window = WORD.translated(20.0, 20.0);

    assert_eq!(*places.0.borrow(), [in_the_window]);

    word.set(WORD.translated(5.0, 0.0));
    window.tree.take_changed();
    window.frame();
    assert!(window.tree.take_changed(), "a frame is asked for");
    frame(&mut window);

    assert_eq!(
        *places.0.borrow(),
        [in_the_window, in_the_window.translated(5.0, 0.0)]
    );
}
