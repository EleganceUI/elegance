//! Menus: the panel and its rows, the button that opens one, the submenu and the menu at the
//! pointer.

mod common;

use common::Window;
use elg_geometry::{Alignment, Rect, Size};
use elg_platform::{Key, PointerButton};
use elg_reactive::State;
use elg_ui::{
    AccessRole, AccessibilityExt, AnyMenuStyle, ElementId, EnvironmentExt, EventExt, HStack,
    IntoView, KeyEvent, KeyKind, LayoutExt, Menu, MenuItem, MenuItemDestructiveKey,
    MenuItemHighlightedKey, OverlayExt, PointerKind, Prop, Rectangle, ShapeExt, Spacer, Submenu,
    Text, View, ZStack, build_accessibility_tree, window_layer,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn layout(window: &mut Window) {
    window.frame();
    window.relayout();
    window.changed();
}

fn key(window: &mut Window, key: Key) {
    window.events.key(KeyEvent::new(KeyKind::Down, key));
    layout(window);
}

/// The rows of the menus that are open, in the order of the tree: their elements and where they are.
fn rows(window: &Window) -> Vec<(ElementId, Rect)> {
    fn walk(window: &Window, id: ElementId, found: &mut Vec<(ElementId, Rect)>) {
        if window.tree.name(id) == Some("MenuItem")
            && let Some(frame) = window.tree.frame(id)
        {
            found.push((id, frame));
        }

        for child in window.tree.children(id) {
            walk(window, child, found);
        }
    }

    let mut found = Vec::new();

    walk(window, window.root, &mut found);

    found
}

fn click_row(window: &mut Window, index: usize) {
    let frame = rows(window)[index].1;

    window.click(frame.x + frame.width / 2.0, frame.y + frame.height / 2.0);
    layout(window);
}

struct Opened {
    window: Window,
    log: Rc<RefCell<Vec<&'static str>>>,
}

/// A button "File" at the top left of a window of 400 by 300 that opens a menu of "Open",
/// "Delete" and a submenu "More" with "Inner".
fn with_menu_button() -> Opened {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let (open, delete, inner) = (log.clone(), log.clone(), log.clone());
    let button = common::menu_button("File", move || {
        let (open, delete, inner) = (open.clone(), delete.clone(), inner.clone());

        Menu::new()
            .child(MenuItem::new("Open", move || {
                open.borrow_mut().push("open")
            }))
            .child(
                MenuItem::new("Delete", move || delete.borrow_mut().push("delete"))
                    .destructive(true),
            )
            .child(Submenu::new("More", move || {
                let inner = inner.clone();

                Menu::new()
                    .child(MenuItem::new("Inner", move || {
                        inner.borrow_mut().push("inner")
                    }))
                    .into_view()
            }))
            .into_view()
    })
    .into_view();
    let mut window = Window::sized(
        window_layer(
            elg_ui::ZStack::new()
                .alignment(elg_geometry::Alignment::TOP_LEADING)
                .child(common::square().frame(400.0, 300.0))
                .child(button),
        ),
        400.0,
        300.0,
    );

    layout(&mut window);

    Opened { window, log }
}

#[test]
fn a_press_on_the_button_of_an_open_menu_closes_it() {
    let Opened { mut window, log } = with_menu_button();

    window.click(20.0, 15.0);
    layout(&mut window);
    assert_eq!(rows(&window).len(), 3);

    window.click(20.0, 15.0);
    layout(&mut window);
    assert!(rows(&window).is_empty(), "it is not opened again");

    window.click(20.0, 15.0);
    layout(&mut window);
    assert_eq!(rows(&window).len(), 3);
    assert!(log.borrow().is_empty());
}

#[test]
fn a_menu_opens_and_closes_with_its_state_near_any_view() {
    let open = State::new(false);
    let marked = Rectangle.frame(40.0, 20.0).menu_with(
        open,
        || Menu::new().child(MenuItem::new("Open", || {})),
        |options| options.spacing(10.0).style(elg_ui::PlainMenuStyle),
    );
    let mut window = Window::sized(
        window_layer(
            ZStack::new()
                .alignment(Alignment::TOP_LEADING)
                .child(common::square().frame(400.0, 300.0))
                .child(marked),
        ),
        400.0,
        300.0,
    );

    layout(&mut window);
    assert!(rows(&window).is_empty());

    open.set(true);
    layout(&mut window);

    let shown = rows(&window);

    assert_eq!(shown.len(), 1);
    assert_eq!((shown[0].1.x, shown[0].1.y), (0.0, 30.0), "10 below it");

    // Choosing an item writes to it.
    click_row(&mut window, 0);
    assert!(!open.peek() && rows(&window).is_empty());

    open.set(true);
    layout(&mut window);
    open.set(false);
    layout(&mut window);
    assert!(rows(&window).is_empty());
}

#[test]
fn the_button_opens_a_menu_below_it_and_choosing_an_item_closes_the_menu_and_runs_it() {
    let Opened { mut window, log } = with_menu_button();

    assert!(rows(&window).is_empty());

    window.click(20.0, 15.0);
    layout(&mut window);

    let shown = rows(&window);

    assert_eq!(shown.len(), 3, "the three rows of the menu");
    // Below the button, which is 34.43 high, and 4 away.
    assert!(
        shown[0].1.y > 38.0 && shown[0].1.y < 50.0,
        "{:?}",
        shown[0].1
    );

    click_row(&mut window, 0);

    assert_eq!(*log.borrow(), ["open"]);
    assert!(rows(&window).is_empty(), "the menus closed");
}

#[test]
fn a_press_outside_closes_the_menu_and_goes_no_further_and_escape_closes_it_too() {
    let Opened { mut window, log } = with_menu_button();

    window.click(20.0, 15.0);
    layout(&mut window);

    // On the view behind, which would hear the press.
    window.click(300.0, 250.0);
    layout(&mut window);

    assert!(rows(&window).is_empty());

    window.click(20.0, 15.0);
    layout(&mut window);
    key(&mut window, Key::Escape);

    assert!(rows(&window).is_empty());
    assert!(log.borrow().is_empty());
}

#[test]
fn the_arrow_keys_move_through_the_items_and_enter_chooses() {
    let Opened { mut window, log } = with_menu_button();

    window.click(20.0, 15.0);
    layout(&mut window);

    // Nothing is focused: Down goes to the first, then the next.
    key(&mut window, Key::Down);
    key(&mut window, Key::Down);
    key(&mut window, Key::Enter);

    assert_eq!(*log.borrow(), ["delete"]);
    assert!(rows(&window).is_empty());
}

#[test]
fn up_goes_to_the_last_item_and_wraps_around() {
    let Opened { mut window, log } = with_menu_button();

    window.click(20.0, 15.0);
    layout(&mut window);

    // The last is the submenu row, which Enter opens.
    key(&mut window, Key::Up);
    key(&mut window, Key::Down);
    key(&mut window, Key::Enter);

    assert_eq!(*log.borrow(), ["open"]);
}

#[test]
fn right_opens_a_submenu_left_closes_it_and_escape_closes_one_level_at_a_time() {
    let Opened { mut window, log } = with_menu_button();

    window.click(20.0, 15.0);
    layout(&mut window);
    key(&mut window, Key::Up);
    key(&mut window, Key::Right);

    assert_eq!(rows(&window).len(), 4, "the submenu is open");

    key(&mut window, Key::Left);

    assert_eq!(rows(&window).len(), 3);

    key(&mut window, Key::Right);
    key(&mut window, Key::Escape);

    assert_eq!(rows(&window).len(), 3, "the submenu only");

    key(&mut window, Key::Escape);

    assert!(rows(&window).is_empty());
    assert!(log.borrow().is_empty());
}

#[test]
fn a_menu_that_a_key_opened_starts_at_its_first_item_and_so_does_its_submenu() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let inner = log.clone();
    let menu = move || {
        let inner = inner.clone();

        Menu::new()
            .child(MenuItem::new("Undo", || {}).disabled(true))
            .child(Submenu::new("More", move || {
                let inner = inner.clone();

                Menu::new()
                    .child(MenuItem::new("Inner", move || {
                        inner.borrow_mut().push("inner")
                    }))
                    .into_view()
            }))
            .into_view()
    };
    let mut window = Window::sized(
        window_layer(common::menu_button("File", menu)),
        400.0,
        300.0,
    );

    layout(&mut window);
    key(&mut window, Key::Tab);
    window.press(Key::Enter);
    layout(&mut window);

    let row = |window: &Window, index: usize| Some(rows(window)[index].0);

    assert_eq!(rows(&window).len(), 2);
    assert_eq!(window.focus.focused(), row(&window, 1), "the first enabled");

    key(&mut window, Key::Right);

    assert_eq!(window.focus.focused(), row(&window, 2), "of the submenu");

    key(&mut window, Key::Left);

    assert_eq!(window.focus.focused(), row(&window, 1), "back at its row");

    key(&mut window, Key::Right);
    key(&mut window, Key::Enter);

    assert_eq!(*log.borrow(), ["inner"]);
}

#[test]
fn choosing_an_item_of_a_submenu_closes_all_the_menus() {
    let Opened { mut window, log } = with_menu_button();

    window.click(20.0, 15.0);
    layout(&mut window);
    click_row(&mut window, 2);

    assert_eq!(rows(&window).len(), 4, "a click on the row opens it");

    click_row(&mut window, 3);

    assert_eq!(*log.borrow(), ["inner"]);
    assert!(rows(&window).is_empty());
}

#[test]
fn hovering_a_row_of_the_menu_closes_the_submenu_and_a_row_takes_focus() {
    let Opened { mut window, .. } = with_menu_button();

    window.click(20.0, 15.0);
    layout(&mut window);
    click_row(&mut window, 2);

    let first = rows(&window)[0].1;

    window.move_to(first.x + 5.0, first.y + 5.0);
    layout(&mut window);

    assert_eq!(rows(&window).len(), 3);
    assert_eq!(window.focus.focused(), Some(rows(&window)[0].0));
}

#[test]
fn what_had_focus_gets_it_back_when_the_menus_close() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let first = log.clone();
    let mut window = Window::sized(
        window_layer(
            elg_ui::VStack::new()
                .child(common::menu_button("File", move || {
                    let first = first.clone();

                    Menu::new()
                        .child(MenuItem::new("Open", move || {
                            first.borrow_mut().push("open")
                        }))
                        .into_view()
                }))
                .child(elg_ui::Button::new("Other", || {})),
        ),
        400.0,
        300.0,
    );

    layout(&mut window);

    // The press that opens the menu gives the button focus, and the menu then has the keys.
    window.click(20.0, 15.0);
    layout(&mut window);

    assert_eq!(rows(&window).len(), 1);

    let button = window.focus.order(window.root)[0];

    assert_eq!(window.focus.focused(), None, "the menu has the keys");

    key(&mut window, Key::Escape);

    assert_eq!(window.focus.focused(), Some(button));
}

#[test]
fn a_disabled_item_is_skipped_by_the_arrows_and_does_not_run() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let (first, second) = (log.clone(), log.clone());
    let mut window = Window::sized(
        window_layer(common::menu_button("File", move || {
            let (first, second) = (first.clone(), second.clone());

            Menu::new()
                .child(
                    MenuItem::new("A", move || first.borrow_mut().push("a"))
                        .into_view()
                        .disabled(true),
                )
                .child(MenuItem::new("B", move || second.borrow_mut().push("b")))
                .into_view()
        })),
        400.0,
        300.0,
    );

    layout(&mut window);
    window.click(20.0, 15.0);
    layout(&mut window);
    key(&mut window, Key::Down);
    key(&mut window, Key::Enter);

    assert_eq!(*log.borrow(), ["b"]);
}

#[test]
fn a_menu_opens_at_the_pointer_when_the_right_button_is_released() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let chosen = log.clone();
    let mut window = Window::sized(
        window_layer(common::square().frame(400.0, 300.0).context_menu(move || {
            let chosen = chosen.clone();

            Menu::new()
                .child(MenuItem::new("Copy", move || {
                    chosen.borrow_mut().push("copy")
                }))
                .into_view()
        })),
        400.0,
        300.0,
    );

    layout(&mut window);
    window.button(PointerKind::Down, 100.0, 80.0, PointerButton::Right, 1);

    assert!(rows(&window).is_empty(), "it opens on release");

    window.button(PointerKind::Up, 100.0, 80.0, PointerButton::Right, 1);
    layout(&mut window);

    let shown = rows(&window);

    assert_eq!(shown.len(), 1);
    // Its corner is at the pointer, plus the padding of the panel.
    assert!(
        near(shown[0].1.x, 105.0) && near(shown[0].1.y, 85.0),
        "{:?}",
        shown[0].1
    );

    click_row(&mut window, 0);

    assert_eq!(*log.borrow(), ["copy"]);
}

#[test]
fn a_menu_at_the_pointer_near_the_edge_opens_on_the_other_side() {
    let mut window = Window::sized(
        window_layer(
            common::square()
                .frame(400.0, 300.0)
                .context_menu(|| Menu::new().child(MenuItem::new("Copy", || {})).into_view()),
        ),
        400.0,
        300.0,
    );

    layout(&mut window);
    window.button(PointerKind::Down, 390.0, 290.0, PointerButton::Right, 1);
    window.button(PointerKind::Up, 390.0, 290.0, PointerButton::Right, 1);
    layout(&mut window);

    let frame = rows(&window)[0].1;

    assert!(
        frame.max_x() <= 390.0 && frame.max_y() <= 290.0,
        "{frame:?}"
    );
}

/// The rows a menu style was asked to make: whether each has something before and after the
/// title, and how it looks.
#[derive(Debug, Clone, Copy, Default)]
struct Row {
    leading: bool,
    trailing: bool,
    highlighted: bool,
    enabled: bool,
    destructive: bool,
}

struct Recording(Rc<RefCell<Vec<Rc<Cell<Row>>>>>);

impl elg_ui::MenuStyle for Recording {
    fn make_body(&self, menu: elg_ui::MenuConfiguration) -> View {
        menu.items()
    }

    fn make_item(&self, item: elg_ui::MenuItemConfiguration) -> View {
        let row = Rc::new(Cell::new(Row::default()));
        let seen = row.clone();

        self.0.borrow_mut().push(row);

        // What the item says is read as the fill is, and again when it changes.
        elg_ui::Rectangle
            .fill(elg_ui::Prop::from_fn(move || {
                seen.set(Row {
                    leading: !item.leading().is_empty(),
                    trailing: !item.trailing().is_empty(),
                    highlighted: item.is_highlighted(),
                    enabled: item.is_enabled(),
                    destructive: item.is_destructive(),
                });

                elg_paint::ShapeStyle::Color(elg_paint::Color::new(0.0, 0.0, 0.0, 1.0))
            }))
            .into_view()
            .frame(100.0, 20.0)
    }
}

#[test]
fn rows_take_their_look_from_the_style_of_the_menu() {
    let made = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::sized(
        window_layer(
            elg_ui::VStack::new()
                .spacing(0.0)
                .child(MenuItem::new("Open", || {}).shortcut("Ctrl+O"))
                .child(
                    MenuItem::new("Delete", || {})
                        .destructive(true)
                        .checked(true),
                )
                .child(MenuItem::new("Disabled", || {}).into_view().disabled(true))
                .child(Submenu::new("More", || Menu::new().into_view()))
                .control_style(AnyMenuStyle::new(Recording(made.clone()))),
        ),
        200.0,
        200.0,
    );

    layout(&mut window);

    let rows: Vec<Row> = made.borrow().iter().map(|row| row.get()).collect();

    assert_eq!(rows.len(), 4);
    assert!(!rows[0].leading && rows[0].trailing && !rows[0].destructive && rows[0].enabled);
    assert!(rows[1].leading && !rows[1].trailing && rows[1].destructive);
    assert!(!rows[2].enabled);
    assert!(rows[3].trailing, "the chevron");
    assert!(!rows[0].highlighted);

    window.move_to(50.0, 10.0);
    layout(&mut window);

    assert!(made.borrow()[0].get().highlighted);
    assert!(!made.borrow()[1].get().highlighted);
}

#[test]
fn the_panel_of_the_default_style_has_the_rows_the_goldens_have() {
    let window = Window::sized(
        elg_ui::ZStack::new()
            .alignment(elg_geometry::Alignment::TOP_LEADING)
            .child(
                Menu::new()
                    .child(MenuItem::new("Open", || {}).shortcut("Ctrl+O"))
                    .child(MenuItem::new("Show toolbar", || {}).checked(true))
                    .child(MenuItem::new("Hide sidebar", || {}).checked(false))
                    .child(elg_ui::Separator::horizontal())
                    .child(MenuItem::new("Delete", || {}).destructive(true))
                    .child(
                        MenuItem::new("Unavailable", || {})
                            .into_view()
                            .disabled(true),
                    )
                    .child(Submenu::new("More", || Menu::new().into_view())),
            ),
        240.0,
        260.0,
    );
    let found = rows(&window);
    let tops: Vec<f32> = found.iter().map(|(_, frame)| frame.y).collect();

    for (top, expected) in tops.iter().zip([5.0, 39.43, 73.86, 111.29, 145.72, 180.15]) {
        assert!(near(*top, expected), "{tops:?}");
    }

    for (_, frame) in &found {
        assert!(near(frame.x, 5.0) && near(frame.width, 230.0) && near(frame.height, 32.43));
    }

    // The panel is as wide as it is offered and as high as its rows.
    let panel = window.tree.children(window.root)[0];

    assert!(
        near(window.tree.frame(panel).unwrap().height, 217.58),
        "{:?}",
        window.tree.frame(panel)
    );
}

#[test]
fn a_key_that_is_nothing_to_a_menu_is_not_heard_by_the_app_while_a_menu_is_open() {
    let mut window = Window::sized(
        window_layer(common::menu_button("File", || {
            Menu::new().child(MenuItem::new("A", || {})).into_view()
        })),
        400.0,
        300.0,
    );
    let letter = || KeyEvent::new(KeyKind::Down, Key::Letter('O'));

    layout(&mut window);

    // Nothing is open: nobody has the key, and it is the app's to take as a shortcut.
    window.events.key(letter());
    assert!(!window.events.consumed());

    window.click(20.0, 15.0);
    layout(&mut window);
    assert_eq!(rows(&window).len(), 1);

    window.events.key(letter());
    assert!(window.events.consumed());
}

#[test]
fn a_menu_takes_its_motion_from_the_menu_style() {
    struct Fading;

    impl elg_ui::MenuStyle for Fading {
        fn make_body(&self, menu: elg_ui::MenuConfiguration) -> View {
            menu.items()
        }

        fn motion(&self) -> Option<elg_ui::PopupMotion> {
            Some(elg_ui::PopupMotion::new(
                elg_animation::Transition::opacity(),
                elg_animation::Animation::linear(1.0),
            ))
        }
    }

    elg_animation::set_frame_time(100.0);

    let open = State::new(false);
    let mut window = Window::sized(
        window_layer(Text::new("File").menu_with(
            open,
            || Menu::new().child(MenuItem::new("A", || {})),
            |options| options.style(Fading),
        )),
        400.0,
        300.0,
    );

    layout(&mut window);
    assert!(!window.tree.paint(window.root, 1.0).animating);

    open.set(true);
    layout(&mut window);

    assert_eq!(rows(&window).len(), 1);
    assert!(window.tree.paint(window.root, 1.0).animating, "it comes in");

    elg_animation::set_frame_time(0.0);
}

#[test]
fn an_item_with_an_image_has_something_in_front_with_or_without_a_check_mark() {
    let made = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::sized(
        window_layer(
            elg_ui::VStack::new()
                .spacing(0.0)
                .child(MenuItem::new("Copy", || {}))
                .child(MenuItem::new("Copy", || {}).image(elg_ui::Image::system("copy")))
                .child(
                    MenuItem::new("Copy", || {})
                        .image(elg_ui::Image::system("copy"))
                        .checked(true),
                )
                .control_style(AnyMenuStyle::new(Recording(made.clone()))),
        ),
        200.0,
        200.0,
    );

    layout(&mut window);

    let rows: Vec<Row> = made.borrow().iter().map(|row| row.get()).collect();

    assert_eq!(
        rows.iter().map(|row| row.leading).collect::<Vec<_>>(),
        [false, true, true]
    );
}

/// A style that puts a marker of 10 by 10 after what an item has in front, so that where the marker
/// is says how wide that is.
struct Measuring;

impl elg_ui::MenuStyle for Measuring {
    fn make_body(&self, menu: elg_ui::MenuConfiguration) -> View {
        menu.items()
    }

    fn make_item(&self, item: elg_ui::MenuItemConfiguration) -> View {
        elg_ui::HStack::new()
            .spacing(0.0)
            .child(item.leading())
            .child(
                elg_ui::Rectangle
                    .fill(elg_paint::Color::new(1.0, 0.0, 0.0, 1.0))
                    .frame(10.0, 10.0),
            )
            .into_view()
            .frame(100.0, 20.0)
    }
}

#[test]
fn what_is_in_front_of_an_item_is_an_image_of_16_a_check_mark_of_14_or_both_8_apart() {
    let mut window = Window::sized(
        window_layer(
            elg_ui::VStack::new()
                .spacing(0.0)
                .child(MenuItem::new("Copy", || {}))
                .child(MenuItem::new("Copy", || {}).image(elg_ui::Image::system("copy")))
                .child(
                    MenuItem::new("Copy", || {})
                        .image(elg_ui::Image::system("copy"))
                        .checked(true),
                )
                .child(MenuItem::new("Copy", || {}).checked(true))
                .control_style(AnyMenuStyle::new(Measuring)),
        ),
        200.0,
        200.0,
    );

    layout(&mut window);

    let mut markers: Vec<_> = window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .filter_map(|command| match command {
            elg_render::display::Command::Rect(rect) if near(rect.rect.width, 10.0) => Some(rect),
            _ => None,
        })
        .collect();

    markers.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y));

    // The row is centred in 100: the marker is at 45 plus half the width in front of it.
    let xs: Vec<f32> = markers.iter().map(|marker| marker.rect.x).collect();

    assert_eq!(xs.len(), 4);
    assert!(near(xs[1] - xs[0], 8.0), "{xs:?}: an image is 16 wide");
    assert!(near(xs[3] - xs[0], 7.0), "{xs:?}: a check mark is 14 wide");

    // A check mark, 8 points and the image: 38 wide in all.
    assert!(near(xs[2] - xs[0], 19.0), "{xs:?}");
}

#[test]
fn custom_view_menu_items_and_submenus_work_with_pointer_keyboard_disabled_destructive_and_checked()
{
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let (run, disabled_act, delete, inner) = (log.clone(), log.clone(), log.clone(), log.clone());
    let button = common::menu_button("Actions", move || {
        let (run, disabled_act, delete, inner) = (
            run.clone(),
            disabled_act.clone(),
            delete.clone(),
            inner.clone(),
        );

        Menu::new()
            .child(MenuItem::new(
                HStack::new()
                    .child(Text::new("Run tests"))
                    .child(Spacer::new())
                    .child(Text::new("Ctrl+R")),
                move || run.borrow_mut().push("run"),
            ))
            .child(
                MenuItem::new(HStack::new().child(Text::new("Locked")), move || {
                    disabled_act.borrow_mut().push("locked")
                })
                .into_view()
                .disabled(true),
            )
            .child(
                MenuItem::new(HStack::new().child(Text::new("Delete all")), move || {
                    delete.borrow_mut().push("delete")
                })
                .destructive(true)
                .checked(true),
            )
            .child(Submenu::new(
                HStack::new()
                    .child(Text::new("Export"))
                    .child(Spacer::new())
                    .child(Text::new("3")),
                move || {
                    let inner = inner.clone();

                    Menu::new()
                        .child(MenuItem::new(
                            HStack::new().child(Text::new("JSON")),
                            move || inner.borrow_mut().push("json"),
                        ))
                        .into_view()
                },
            ))
            .into_view()
    })
    .into_view();
    let mut window = Window::sized(
        window_layer(
            elg_ui::ZStack::new()
                .alignment(elg_geometry::Alignment::TOP_LEADING)
                .child(common::square().frame(400.0, 300.0))
                .child(button),
        ),
        400.0,
        300.0,
    );

    layout(&mut window);

    // Click the custom MenuItem row: action runs and menu closes.
    window.click(20.0, 15.0);
    layout(&mut window);
    assert_eq!(rows(&window).len(), 4);

    click_row(&mut window, 0);
    assert_eq!(*log.borrow(), ["run"]);
    assert!(rows(&window).is_empty());

    // Clicking the disabled custom row does not run its action or close the menu.
    window.click(20.0, 15.0);
    layout(&mut window);
    click_row(&mut window, 1);
    assert_eq!(*log.borrow(), ["run"]);
    assert_eq!(rows(&window).len(), 4);

    // Down goes to row 0, then skips disabled row 1 to land on destructive+checked row 2.
    key(&mut window, Key::Down);
    key(&mut window, Key::Down);
    key(&mut window, Key::Enter);
    assert_eq!(*log.borrow(), ["run", "delete"]);
    assert!(rows(&window).is_empty());

    // Up lands on the custom Submenu row, Right opens it, Down + Enter picks its custom item.
    window.click(20.0, 15.0);
    layout(&mut window);
    key(&mut window, Key::Up);
    key(&mut window, Key::Right);
    assert_eq!(rows(&window).len(), 5);

    key(&mut window, Key::Down);
    key(&mut window, Key::Enter);
    assert_eq!(*log.borrow(), ["run", "delete", "json"]);
    assert!(rows(&window).is_empty());
}

#[test]
fn views_inside_menu_items_and_submenus_read_highlighted_and_destructive_from_environment() {
    let destructive_flag = State::new(true);
    let normal_state = Rc::new(Cell::new((false, false)));
    let danger_state = Rc::new(Cell::new((false, false)));
    let disabled_highlighted = Rc::new(Cell::new(false));
    let submenu_state = Rc::new(Cell::new((false, false)));
    let child_highlighted = Rc::new(Cell::new(false));

    let probe = |slot: Rc<Cell<(bool, bool)>>| {
        Rectangle
            .fill(Prop::from_environment(move |env| {
                slot.set((
                    env.get::<MenuItemHighlightedKey>(),
                    env.get::<MenuItemDestructiveKey>(),
                ));

                elg_paint::ShapeStyle::Color(elg_paint::Color::new(0.0, 0.0, 0.0, 1.0))
            }))
            .frame(80.0, 16.0)
    };

    let (n, d, dis, sub, child) = (
        normal_state.clone(),
        danger_state.clone(),
        disabled_highlighted.clone(),
        submenu_state.clone(),
        child_highlighted.clone(),
    );
    let button = common::menu_button("File", move || {
        let (n, d, dis, sub, child) = (
            n.clone(),
            d.clone(),
            dis.clone(),
            sub.clone(),
            child.clone(),
        );

        Menu::new()
            .child(MenuItem::new(probe(n), || {}))
            .child(MenuItem::new(probe(d), || {}).destructive(destructive_flag))
            .child(
                MenuItem::new(
                    Rectangle
                        .fill(Prop::from_environment(move |env| {
                            dis.set(env.get::<MenuItemHighlightedKey>());

                            elg_paint::ShapeStyle::Color(elg_paint::Color::new(0.0, 0.0, 0.0, 1.0))
                        }))
                        .frame(80.0, 16.0),
                    || {},
                )
                .into_view()
                .disabled(true),
            )
            .child(Submenu::new(probe(sub), move || {
                let child = child.clone();

                Menu::new()
                    .child(MenuItem::new(
                        Rectangle
                            .fill(Prop::from_environment(move |env| {
                                child.set(env.get::<MenuItemHighlightedKey>());

                                elg_paint::ShapeStyle::Color(elg_paint::Color::new(
                                    0.0, 0.0, 0.0, 1.0,
                                ))
                            }))
                            .frame(80.0, 16.0),
                        || {},
                    ))
                    .into_view()
            }))
            .into_view()
    });
    let mut window = Window::sized(
        window_layer(
            elg_ui::ZStack::new()
                .alignment(elg_geometry::Alignment::TOP_LEADING)
                .child(common::square().frame(400.0, 300.0))
                .child(button),
        ),
        400.0,
        300.0,
    );

    layout(&mut window);
    window.click(20.0, 15.0);
    layout(&mut window);

    assert_eq!(normal_state.get(), (false, false));
    assert_eq!(danger_state.get(), (false, true));
    assert!(!disabled_highlighted.get());
    assert_eq!(submenu_state.get(), (false, false));

    // Reactive destructive flag updates MenuItemDestructiveKey inside the label.
    destructive_flag.set(false);
    layout(&mut window);
    assert_eq!(danger_state.get(), (false, false));
    destructive_flag.set(true);
    layout(&mut window);
    assert_eq!(danger_state.get(), (false, true));

    // Hovering item 0 highlights it via MenuItemHighlightedKey.
    let shown = rows(&window);
    window.move_to(shown[0].1.x + 10.0, shown[0].1.y + 5.0);
    layout(&mut window);
    assert_eq!(normal_state.get(), (true, false));
    assert_eq!(danger_state.get(), (false, true));

    // Hovering the disabled item does not set MenuItemHighlightedKey.
    let disabled_frame = rows(&window)[2].1;
    window.move_to(disabled_frame.x + 10.0, disabled_frame.y + 5.0);
    layout(&mut window);
    assert_eq!(normal_state.get(), (false, false));
    assert!(!disabled_highlighted.get());

    // Moving the pointer away and navigating with Down moves MenuItemHighlightedKey through
    // enabled items, skipping the disabled item and reaching the submenu label.
    window.move_to(350.0, 250.0);
    layout(&mut window);

    key(&mut window, Key::Down);
    assert_eq!(normal_state.get(), (true, false));

    key(&mut window, Key::Down);
    assert_eq!(normal_state.get(), (false, false));
    assert_eq!(danger_state.get(), (true, true));

    key(&mut window, Key::Down);
    assert_eq!(danger_state.get(), (false, true));
    assert_eq!(submenu_state.get(), (true, false));

    click_row(&mut window, 3);
    assert_eq!(rows(&window).len(), 5);
    assert!(
        !child_highlighted.get(),
        "submenu child must not inherit parent row highlight"
    );
}

#[test]
fn a_menu_sizes_to_its_widest_custom_view_item_and_custom_row_spacers_fill_the_width() {
    let red = elg_paint::Color::new(1.0, 0.0, 0.0, 1.0);
    let button = common::menu_button("Wide", move || {
        Menu::new()
            .child(MenuItem::new("Short", || {}))
            .child(MenuItem::new(Rectangle.frame(280.0, 36.0), || {}))
            .child(MenuItem::new(
                HStack::new()
                    .child(Text::new("Run tests"))
                    .child(Spacer::new())
                    .child(Rectangle.fill(red).frame(12.0, 12.0)),
                || {},
            ))
            .into_view()
    });
    let mut window = Window::sized(
        window_layer(
            elg_ui::ZStack::new()
                .alignment(elg_geometry::Alignment::TOP_LEADING)
                .child(common::square().frame(500.0, 300.0))
                .child(button),
        ),
        500.0,
        300.0,
    );

    layout(&mut window);
    window.click(20.0, 15.0);
    layout(&mut window);

    let shown = rows(&window);
    assert_eq!(shown.len(), 3);

    // The 280pt custom item plus 10pt horizontal padding on each side gives a 300pt row width,
    // and every row stretches to match the widest item.
    assert!(
        near(shown[1].1.width, 300.0),
        "expected 300.0, got {:?}",
        shown[1].1
    );
    assert!(near(shown[0].1.width, shown[1].1.width), "{shown:?}");
    assert!(near(shown[2].1.width, shown[1].1.width), "{shown:?}");

    // The taller 36pt custom view gives a 48pt row height (36 + 6 top + 6 bottom padding).
    assert!(near(shown[1].1.height, 48.0), "{:?}", shown[1].1);

    // The trailing 12x12 red marker inside the custom HStack sits flush against the 10pt right padding.
    fn find_marker(window: &Window, id: ElementId) -> Option<Rect> {
        if let Some(frame) = window.tree.frame(id)
            && near(frame.width, 12.0)
            && near(frame.height, 12.0)
        {
            return Some(frame);
        }

        for child in window.tree.children(id) {
            if let Some(found) = find_marker(window, child) {
                return Some(found);
            }
        }

        None
    }

    let marker = find_marker(&window, shown[2].0).expect("the 12x12 marker is placed");

    assert!(
        near(marker.max_x(), shown[2].1.max_x() - 10.0),
        "marker {marker:?} should sit flush against right padding of row {:?}",
        shown[2].1
    );
}

#[test]
fn a_menu_over_its_largest_height_scrolls_and_the_arrows_bring_their_item_into_sight() {
    let chosen = Rc::new(Cell::new(None));
    let choose = chosen.clone();
    let most = State::new(100.0);
    let mut window = Window::sized(
        window_layer(
            ZStack::new()
                .alignment(Alignment::TOP_LEADING)
                .child(common::square().frame(400.0, 300.0))
                .child(common::menu_button("Many", move || {
                    let choose = choose.clone();

                    Menu::new()
                        .children((0..12).map(|index| {
                            let choose = choose.clone();

                            MenuItem::new(format!("Item {index}"), move || choose.set(Some(index)))
                        }))
                        .max_height(most)
                        .into_view()
                })),
        ),
        400.0,
        300.0,
    );

    layout(&mut window);
    window.click(20.0, 15.0);
    layout(&mut window);

    let scroll = |window: &Window| {
        fn find(window: &Window, id: ElementId) -> Option<Rect> {
            if window.tree.name(id) == Some("ScrollView") {
                return window.tree.frame(id);
            }

            window
                .tree
                .children(id)
                .into_iter()
                .find_map(|child| find(window, child))
        }

        find(window, window.root).expect("a scroll view")
    };
    let shown = scroll(&window);
    let first = rows(&window)[0].1;

    assert_eq!(shown.height, 100.0);
    // The rows are as wide as the panel, as those of a menu that does not scroll.
    assert!(near(first.width, 190.0), "{first:?}");

    // One after the other, and no further than one with each press.
    for _ in 0..8 {
        key(&mut window, Key::Down);
    }

    elg_animation::set_frame_time(5.0);
    window.tree.paint(window.root, 1.0);

    let row = rows(&window)[7];
    let shift = window.tree.drawn_shift(row.0);

    assert!(
        row.1.y + shift.y >= shown.y - 0.5 && row.1.max_y() + shift.y <= shown.max_y() + 0.5,
        "{:?} moved by {shift:?} is in {shown:?}",
        row.1
    );

    most.set(150.0);
    layout(&mut window);
    assert_eq!(scroll(&window).height, 150.0);

    key(&mut window, Key::Enter);
    assert_eq!(chosen.get(), Some(7));

    elg_animation::set_frame_time(0.0);
}

#[test]
fn a_menu_under_its_largest_height_is_as_high_as_its_items() {
    let height = |most: Option<f32>| {
        let mut window = Window::sized(
            window_layer(
                ZStack::new()
                    .alignment(Alignment::TOP_LEADING)
                    .child(common::square().frame(400.0, 300.0))
                    .child(common::menu_button("Few", move || {
                        let menu = Menu::new()
                            .child(MenuItem::new("One", || {}))
                            .child(MenuItem::new("Two", || {}));

                        match most {
                            Some(most) => menu.max_height(most).into_view(),
                            None => menu.into_view(),
                        }
                    })),
            ),
            400.0,
            300.0,
        );

        layout(&mut window);
        window.click(20.0, 15.0);
        layout(&mut window);

        rows(&window)
            .into_iter()
            .map(|row| row.1)
            .collect::<Vec<Rect>>()
    };

    assert_eq!(height(Some(200.0)), height(None));
}

#[test]
fn a_menu_sizes_to_a_wide_custom_submenu_label() {
    let button = common::menu_button("File", || {
        Menu::new()
            .child(MenuItem::new("Short", || {}))
            .child(Submenu::new(Rectangle.frame(260.0, 20.0), || {
                Menu::new().into_view()
            }))
            .into_view()
    });
    let mut window = Window::sized(
        window_layer(
            elg_ui::ZStack::new()
                .alignment(elg_geometry::Alignment::TOP_LEADING)
                .child(common::square().frame(500.0, 300.0))
                .child(button),
        ),
        500.0,
        300.0,
    );

    layout(&mut window);
    window.click(20.0, 15.0);
    layout(&mut window);

    let shown = rows(&window);
    assert_eq!(shown.len(), 2);
    assert!(
        shown[1].1.width > 280.0,
        "submenu row should widen menu past default 200pt: {:?}",
        shown[1].1
    );
    assert!(near(shown[0].1.width, shown[1].1.width), "{shown:?}");
}

#[test]
fn custom_view_menu_items_and_submenus_get_their_accessibility_name_from_inside() {
    let title_state = State::new(String::from("Build"));
    let button = common::menu_button("Actions", move || {
        Menu::new()
            .child(MenuItem::new(
                HStack::new()
                    .child(Text::new("Run tests"))
                    .child(Spacer::new())
                    .child(Text::new("Ctrl+R")),
                || {},
            ))
            .child(MenuItem::new(
                Rectangle
                    .frame(20.0, 20.0)
                    .accessibility_label("Accent swatch"),
                || {},
            ))
            .child(MenuItem::new(title_state, || {}))
            .child(Submenu::new(
                HStack::new()
                    .child(Text::new("Export"))
                    .child(Text::new("3")),
                || Menu::new().into_view(),
            ))
            .into_view()
    });
    let mut window = Window::sized(
        window_layer(
            elg_ui::ZStack::new()
                .alignment(elg_geometry::Alignment::TOP_LEADING)
                .child(common::square().frame(400.0, 300.0))
                .child(button),
        ),
        400.0,
        300.0,
    );

    layout(&mut window);
    window.click(20.0, 15.0);
    layout(&mut window);

    let access = build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        Size::new(400.0, 300.0),
        window.focus.focused(),
    );
    let labels: Vec<&str> = access
        .nodes
        .iter()
        .filter(|node| node.info.role == AccessRole::Button)
        .map(|node| node.info.label.as_str())
        .collect();

    assert_eq!(
        labels,
        ["Run tests Ctrl+R", "Accent swatch", "Build", "Export 3"]
    );

    // Updating the reactive State<String> updates the item's accessible name.
    title_state.set(String::from("Rebuild"));
    layout(&mut window);

    let updated = build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        Size::new(400.0, 300.0),
        window.focus.focused(),
    );
    let updated_labels: Vec<&str> = updated
        .nodes
        .iter()
        .filter(|node| node.info.role == AccessRole::Button)
        .map(|node| node.info.label.as_str())
        .collect();

    assert_eq!(
        updated_labels,
        ["Run tests Ctrl+R", "Accent swatch", "Rebuild", "Export 3"]
    );
}

#[test]
fn menu_item_and_submenu_accept_all_string_label_types() {
    let owned = String::from("Owned");
    let prop = Prop::Value(String::from("Prop"));
    let state = State::new(String::from("State"));
    let sub_owned = String::from("SubOwned");
    let sub_prop = Prop::Value(String::from("SubProp"));
    let sub_state = State::new(String::from("SubState"));

    let window = Window::sized(
        elg_ui::ZStack::new()
            .alignment(elg_geometry::Alignment::TOP_LEADING)
            .child(
                Menu::new()
                    .child(MenuItem::new("Static", || {}))
                    .child(MenuItem::new(owned, || {}))
                    .child(MenuItem::new(prop, || {}))
                    .child(MenuItem::new(state, || {}))
                    .child(Submenu::new("SubStatic", || Menu::new().into_view()))
                    .child(Submenu::new(sub_owned, || Menu::new().into_view()))
                    .child(Submenu::new(sub_prop, || Menu::new().into_view()))
                    .child(Submenu::new(sub_state, || Menu::new().into_view())),
            ),
        240.0,
        400.0,
    );

    assert_eq!(rows(&window).len(), 8);
}
