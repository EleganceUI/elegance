//! The app's menus where the system shows them itself: the system is given them, an item chosen there does what it
//! does in a bar the window draws, and the system is given them again when choosing changes them.

mod common;

use common::*;
use elg_app::{Built, FrameRequest, ViewContent, WindowContent, WindowDesc};
use elg_core::Os;
use elg_platform::{Event, MenuEntry};
use elg_ui::{IntoView, LayoutExt, MenuBarItem, Rectangle, ShapeExt};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A view that chooses the item with `id` in the system's menus once its first frame is built. It animates, and ends
/// the run itself after a while, so that a choice that is not done fails the test and does not stop it.
struct Chooser {
    inner: ViewContent,
    control: Rc<Control>,
    id: u32,
    frames: usize,
}

const FRAMES_TO_WAIT: usize = 30;

impl Chooser {
    fn new(control: &Rc<Control>, id: u32) -> Self {
        Self {
            inner: ViewContent::new(
                Rectangle
                    .fill(elg_paint::Color::WHITE)
                    .into_view()
                    .frame(10.0, 10.0),
            ),
            control: control.clone(),
            id,
            frames: 0,
        }
    }
}

impl WindowContent for Chooser {
    fn build(&mut self, request: &FrameRequest) -> Built {
        self.frames += 1;

        if self.frames == 1 {
            let window = self.control.created.borrow()[0].0;

            self.control.send(Event::MenuChosen {
                window,
                id: self.id,
            });
        }

        if self.frames == FRAMES_TO_WAIT {
            request.window.close();
        }

        let mut built = self.inner.build(request);

        built.animating = self.frames < FRAMES_TO_WAIT;

        built
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }

    fn attach_menu_bar(&mut self, bar: &elg_ui::MenuBar, app: &elg_app::AppHandle, drawn: bool) {
        self.inner.attach_menu_bar(bar, app, drawn);
    }

    fn serve_menu_requests(
        &mut self,
        window: &elg_app::WindowHandle,
        requests: Vec<elg_ui::MenuRequest>,
    ) -> bool {
        self.inner.serve_menu_requests(window, requests)
    }
}

/// The menus that the system was last given.
fn last_menus(control: &Control) -> Vec<MenuEntry> {
    control
        .menus
        .borrow()
        .last()
        .map(|(_, menus)| menus.clone())
        .unwrap_or_default()
}

#[test]
fn an_item_chosen_in_the_menus_that_the_system_shows_runs_its_action() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let said = Rc::new(Cell::new(0));
    let counted = said.clone();

    h.control.shows_menus.set(true);
    h.app.standard_menus(false);
    h.app.menu_bar(vec![MenuBarItem::new("File").submenu([
        MenuBarItem::new("Say").action(move || {
            counted.set(counted.get() + 1);
            handle.quit();
        }),
    ])]);
    h.app.window(
        WindowDesc::new("menus").size(40, 30),
        Chooser::new(&h.control, 2),
    );
    h.run().expect("the run ends well");

    let menus = last_menus(&h.control);

    assert_eq!(said.get(), 1);
    assert_eq!(menus.len(), 1);
    assert_eq!(menus[0].title, "File");
    assert_eq!(
        (menus[0].submenu[0].title.as_str(), menus[0].submenu[0].id),
        ("Say", 2)
    );
    assert!(
        !menus[0].submenu[0].by_system,
        "the app has an action for it"
    );
}

#[test]
fn a_mark_that_choosing_gives_an_item_is_given_to_the_system_again() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let told = Rc::new(RefCell::new(Vec::new()));
    let toggled = told.clone();

    h.control.shows_menus.set(true);
    h.app.standard_menus(false);
    h.app.menu_bar(vec![MenuBarItem::new("View").submenu([
        MenuBarItem::new("Grid").checked(false).toggled(move |on| {
            toggled.borrow_mut().push(on);
            handle.quit();
        }),
    ])]);
    h.app.window(
        WindowDesc::new("menus").size(40, 30),
        Chooser::new(&h.control, 2),
    );
    h.run().expect("the run ends well");

    let given = h.control.menus.borrow().len();
    let menus = last_menus(&h.control);

    assert_eq!(*told.borrow(), [true]);
    assert!(
        given >= 2,
        "given once as the window opened and again for the mark: {given}"
    );
    assert_eq!(menus[0].submenu[0].checked, Some(true));
}

#[test]
fn the_standard_menus_are_there_unless_the_app_turns_them_off() {
    if !have_gpu() {
        return;
    }

    let titles = |standard: Option<bool>| {
        let _one = one_at_a_time();
        let mut h = Harness::new();
        let handle = h.app.handle();

        h.control.shows_menus.set(true);

        if let Some(standard) = standard {
            h.app.standard_menus(standard);
        }

        h.app.menu_bar(vec![
            MenuBarItem::new("Tools").submenu([MenuBarItem::new("Run")]),
        ]);
        h.app.window(
            WindowDesc::new("menus").size(40, 30),
            Quitting::new(move || handle.quit()),
        );
        h.run().expect("the run ends well");

        last_menus(&h.control)
            .iter()
            .map(|menu| menu.title.clone())
            .collect::<Vec<_>>()
    };

    // The app menu's title is the app's name, which the system gives it.
    let standard = ["", "File", "Edit", "View", "Tools", "Window", "Help"];

    if Os::current() == Os::MacOs {
        assert_eq!(titles(None), standard);
    } else {
        assert_eq!(titles(None), ["Tools"]);
    }

    assert_eq!(
        titles(Some(true)),
        if Os::current() == Os::MacOs {
            &standard[..]
        } else {
            &["Tools"][..]
        }
    );
    assert_eq!(titles(Some(false)), ["Tools"]);
}

/// A view that ends the run once its first frame is built.
struct Quitting {
    inner: ViewContent,
    quit: Box<dyn Fn()>,
}

impl Quitting {
    fn new(quit: impl Fn() + 'static) -> Self {
        Self {
            inner: ViewContent::new(
                Rectangle
                    .fill(elg_paint::Color::WHITE)
                    .into_view()
                    .frame(10.0, 10.0),
            ),
            quit: Box::new(quit),
        }
    }
}

impl WindowContent for Quitting {
    fn build(&mut self, request: &FrameRequest) -> Built {
        (self.quit)();

        self.inner.build(request)
    }
}
