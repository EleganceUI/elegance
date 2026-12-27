//! The buttons of a custom title bar act on the window they are in, and show only where the
//! system does not have its own.

mod common;

use common::Window;
use elg_geometry::Size;
use elg_platform::TitleBar;
use elg_ui::{
    AccessRole, EnvironmentExt, HStack, IntoView, Spacer, VStack, WindowControls,
    WindowControlsStyle, WindowHost, WindowKey, WindowRef, build_accessibility_tree,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A window that notes what it was asked to do.
struct Host {
    title_bar: TitleBar,
    maximized: Cell<bool>,
    log: RefCell<Vec<&'static str>>,
}

impl Host {
    fn new(title_bar: TitleBar) -> Rc<Self> {
        Rc::new(Self {
            title_bar,
            maximized: Cell::new(false),
            log: RefCell::default(),
        })
    }
}

impl WindowHost for Host {
    fn close(&self) {
        self.log.borrow_mut().push("close");
    }

    fn minimize(&self) {
        self.log.borrow_mut().push("minimize");
    }

    fn toggle_maximized(&self) {
        self.log.borrow_mut().push("toggle maximized");
    }

    fn is_maximized(&self) -> bool {
        self.maximized.get()
    }

    fn is_active(&self) -> bool {
        true
    }

    fn title_bar(&self) -> TitleBar {
        self.title_bar
    }
}

fn in_window(controls: WindowControls, host: &Rc<Host>) -> Window {
    let view = controls
        .into_view()
        .environment::<WindowKey>(WindowRef::new(host.clone()));

    in_the_corner(view)
}

/// The view in the top left corner of a window that is bigger than it.
fn in_the_corner(view: elg_ui::View) -> Window {
    let row = HStack::new().child(view).child(Spacer::new());

    Window::sized(VStack::new().child(row).child(Spacer::new()), 300.0, 100.0)
}

/// Clicks at each of `xs`, along the middle of a row that is `height` points high.
fn click_along(window: &mut Window, xs: &[f32], height: f32) {
    for x in xs {
        window.click(*x, height / 2.0);
    }
}

#[test]
fn caption_buttons_minimize_maximize_and_close_the_window_they_are_in() {
    let host = Host::new(TitleBar::Hidden);
    let mut window = in_window(
        WindowControls::new().style(WindowControlsStyle::Caption),
        &host,
    );

    // Each button is 46 points across and 32 high.
    click_along(&mut window, &[23.0, 69.0, 115.0], 32.0);

    assert_eq!(
        *host.log.borrow(),
        ["minimize", "toggle maximized", "close"]
    );
}

#[test]
fn traffic_lights_close_minimize_and_maximize_in_that_order() {
    let host = Host::new(TitleBar::Hidden);
    let mut window = in_window(
        WindowControls::new().style(WindowControlsStyle::TrafficLights),
        &host,
    );

    // Circles of 12 points with 8 between them, after 12 of room.
    click_along(&mut window, &[18.0, 38.0, 58.0], 12.0);

    assert_eq!(
        *host.log.borrow(),
        ["close", "minimize", "toggle maximized"]
    );
}

#[test]
fn a_button_that_is_left_out_is_not_there_and_close_is_always_there() {
    let host = Host::new(TitleBar::Hidden);
    let mut window = in_window(
        WindowControls::new()
            .style(WindowControlsStyle::Caption)
            .minimize(false)
            .maximize(false),
        &host,
    );

    // Close is the first button now.
    click_along(&mut window, &[23.0], 32.0);

    assert_eq!(*host.log.borrow(), ["close"]);
}

#[test]
fn the_automatic_style_shows_only_where_the_window_has_no_controls_of_the_systems() {
    for title_bar in [TitleBar::System, TitleBar::Integrated] {
        let host = Host::new(title_bar);
        let mut window = in_window(WindowControls::new(), &host);

        click_along(&mut window, &[23.0, 69.0, 115.0], 32.0);

        assert!(host.log.borrow().is_empty(), "{title_bar:?}");
    }

    let host = Host::new(TitleBar::Hidden);
    let mut window = in_window(WindowControls::new(), &host);

    // Caption buttons, at the right, where the system has none of its own for a window with no title
    // bar. macOS draws its traffic lights at the left in the automatic style, so nothing is at this
    // place and a click there is told to no one.
    click_along(&mut window, &[115.0], 32.0);

    if elg_core::Os::current() == elg_core::Os::MacOs {
        assert!(host.log.borrow().is_empty());
    } else {
        assert_eq!(*host.log.borrow(), ["close"]);
    }
}

#[test]
fn controls_outside_any_window_do_nothing() {
    let mut window = in_the_corner(
        WindowControls::new()
            .style(WindowControlsStyle::Caption)
            .into_view(),
    );

    // No window to act on: a click is harmless, and the window reads as not maximized and active.
    click_along(&mut window, &[23.0, 69.0, 115.0], 32.0);

    assert!(!WindowRef::none().is_maximized());
    assert!(!WindowRef::none().is_fullscreen());
    assert_eq!(WindowRef::none().position(), None);
    assert!(WindowRef::none().is_active());
    assert_eq!(WindowRef::none().title_bar(), TitleBar::System);
}

#[test]
fn the_buttons_are_named_for_a_screen_reader_and_the_maximize_one_for_what_it_does() {
    let host = Host::new(TitleBar::Hidden);
    let window = in_window(
        WindowControls::new().style(WindowControlsStyle::Caption),
        &host,
    );
    let names = |window: &Window| -> Vec<String> {
        build_accessibility_tree(
            &window.tree,
            window.root,
            "Test",
            Size::new(300.0, 100.0),
            window.focus.focused(),
        )
        .nodes
        .iter()
        .filter(|node| node.info.role == AccessRole::Button)
        .map(|node| node.info.label.clone())
        .collect()
    };

    assert_eq!(names(&window), ["Minimize", "Maximize", "Close"]);

    host.maximized.set(true);

    assert_eq!(names(&window), ["Minimize", "Restore", "Close"]);
}
