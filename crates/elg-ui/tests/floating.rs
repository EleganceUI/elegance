//! Content that floats near a view, in the layer of the window.

mod common;

use common::{Window, square};
use elg_platform::Key;
use elg_reactive::{Binding, State};
use elg_ui::{EventExt, LayoutExt, OverlayExt, StyleExt};
use elg_ui::{
    FloatingBoundary, FloatingDismiss, FloatingOptions, FloatingOverflow, IntoView, ShapeExt, View,
    ZStack, window_layer,
};
use std::cell::Cell;
use std::rc::Rc;

/// A window of 400 by 300 with `view` at the top left, in a layer.
fn layered(view: View) -> Window {
    Window::sized(
        window_layer(
            ZStack::new()
                .alignment(elg_geometry::Alignment::TOP_LEADING)
                .child(elg_ui::Rectangle.fill(elg_paint::Color::new(1.0, 1.0, 1.0, 1.0)))
                .child(view),
        ),
        400.0,
        300.0,
    )
}

fn layout(window: &mut Window) {
    window.frame();
    window.relayout();
    window.changed();
}

fn press_escape(window: &mut Window) {
    window
        .events
        .key(elg_ui::KeyEvent::new(elg_ui::KeyKind::Down, Key::Escape));
}

struct Scene {
    shown: State<bool>,
    anchor_clicks: Rc<Cell<u32>>,
    content_clicks: Rc<Cell<u32>>,
}

impl Scene {
    fn new() -> Self {
        Self {
            shown: State::new(false),
            anchor_clicks: Rc::default(),
            content_clicks: Rc::default(),
        }
    }

    /// A 50 by 20 view drawn at (100, 100), with content of 80 by 40 that floats near it.
    fn view(&self, options: FloatingOptions, binding: Binding<bool>) -> View {
        let (anchor, content) = (self.anchor_clicks.clone(), self.content_clicks.clone());

        square()
            .frame(50.0, 20.0)
            .on_click(move |_| anchor.set(anchor.get() + 1))
            .floating(
                binding,
                move || {
                    let content = content.clone();

                    square()
                        .frame(80.0, 40.0)
                        .on_click(move |_| content.set(content.get() + 1))
                },
                FloatingOptions {
                    boundary: FloatingBoundary::Window,
                    ..options
                },
            )
            .offset(100.0, 100.0)
    }

    fn window(&self, options: FloatingOptions) -> Window {
        layered(self.view(options, self.shown.binding()))
    }
}

#[test]
fn content_opens_with_its_binding_and_takes_the_clicks_on_it() {
    let scene = Scene::new();
    let mut window = scene.window(FloatingOptions::default());

    // Not shown: nothing is where it would be.
    window.click(110.0, 130.0);
    assert_eq!(scene.content_clicks.get(), 0);

    scene.shown.set(true);
    layout(&mut window);

    // Near the anchor at (100, 100), 20 high, below it.
    window.click(110.0, 130.0);
    assert_eq!(scene.content_clicks.get(), 1);
    assert!(scene.shown.get());

    scene.shown.set(false);
    layout(&mut window);
    window.click(110.0, 130.0);

    assert_eq!(scene.content_clicks.get(), 1);
}

#[test]
fn a_press_outside_closes_it_and_goes_no_further() {
    let scene = Scene::new();

    scene.shown.set(true);

    let mut window = scene.window(FloatingOptions::default());

    layout(&mut window);

    // On the anchor.
    window.click(110.0, 105.0);
    layout(&mut window);

    assert!(!scene.shown.get());
    assert_eq!(scene.anchor_clicks.get(), 0);

    window.click(110.0, 105.0);

    assert_eq!(scene.anchor_clicks.get(), 1);
}

#[test]
fn what_closes_it_can_be_chosen() {
    let scene = Scene::new();

    scene.shown.set(true);

    let mut window = scene.window(FloatingOptions {
        dismiss: FloatingDismiss {
            outside_click: false,
            ..FloatingDismiss::default()
        },
        ..FloatingOptions::default()
    });

    layout(&mut window);
    window.click(110.0, 105.0);
    layout(&mut window);

    assert_eq!(scene.anchor_clicks.get(), 1, "the window stays usable");
    assert!(scene.shown.get());

    press_escape(&mut window);
    layout(&mut window);

    assert!(!scene.shown.get());
}

#[test]
fn a_press_on_the_content_that_nothing_in_it_takes_keeps_it_open() {
    let shown = State::new(true);
    let mut window = layered(
        square()
            .frame(50.0, 20.0)
            .floating(
                shown.binding(),
                || square().frame(80.0, 40.0).into_view(),
                FloatingOptions {
                    boundary: FloatingBoundary::Window,
                    ..FloatingOptions::default()
                },
            )
            .offset(100.0, 100.0),
    );

    layout(&mut window);
    window.click(110.0, 130.0);
    layout(&mut window);

    assert!(shown.get());

    window.click(300.0, 250.0);
    layout(&mut window);

    assert!(!shown.get());
}

#[test]
fn escape_closes_it_and_the_pointer_over_it_then_reaches_what_is_under() {
    let scene = Scene::new();

    scene.shown.set(true);

    let mut window = scene.window(FloatingOptions::default());

    layout(&mut window);
    window.move_to(110.0, 130.0);
    press_escape(&mut window);
    layout(&mut window);

    assert!(!scene.shown.get());

    window.click(110.0, 130.0);

    assert_eq!(scene.content_clicks.get(), 0);
}

#[test]
fn closed_by_the_user_it_stays_closed_while_the_binding_keeps_saying_it_is_open() {
    let scene = Scene::new();
    let stubborn = Binding::new(|| true, |_| {});
    let mut window = layered(scene.view(FloatingOptions::default(), stubborn));

    layout(&mut window);
    window.click(110.0, 130.0);

    assert_eq!(scene.content_clicks.get(), 1);

    press_escape(&mut window);
    layout(&mut window);
    window.click(110.0, 130.0);

    assert_eq!(scene.content_clicks.get(), 1);
}

#[test]
fn what_the_content_reads_as_it_is_made_does_not_make_the_binding_run_again() {
    let reads = Rc::new(Cell::new(0));
    let label = State::new(0);
    let counted = reads.clone();
    let shown = Binding::new(
        move || {
            counted.set(counted.get() + 1);

            true
        },
        |_| {},
    );
    let content_label = label;
    let mut window = layered(
        square()
            .frame(50.0, 20.0)
            .floating(
                shown,
                move || {
                    let label = content_label;

                    elg_ui::Text::new(elg_ui::Prop::from_fn(move || label.get().to_string()))
                        .into_view()
                },
                FloatingOptions {
                    boundary: FloatingBoundary::Window,
                    ..FloatingOptions::default()
                },
            )
            .offset(100.0, 100.0),
    );

    layout(&mut window);

    let before = reads.get();

    label.set(1);
    layout(&mut window);

    assert_eq!(reads.get(), before);
}

#[test]
fn the_view_ending_takes_what_it_shows_with_it() {
    let scene = Scene::new();
    let on = State::new(true);

    scene.shown.set(true);

    let content = scene.view(FloatingOptions::default(), scene.shown.binding());
    let mut window = layered(elg_ui::If::new(on, content).into_view());

    layout(&mut window);
    window.click(110.0, 130.0);

    assert_eq!(scene.content_clicks.get(), 1);

    on.set(false);
    layout(&mut window);
    window.click(110.0, 130.0);

    assert_eq!(scene.content_clicks.get(), 1);
    assert_eq!(window.tree.children(window.root).len(), 1);
    assert!(!scene.shown.get(), "the binding no longer says it is open");
}

#[test]
fn what_is_shown_follows_its_anchor_when_it_moves() {
    let scene = Scene::new();
    let pad = State::new(0.0_f32);

    scene.shown.set(true);

    let moved = pad;
    let mut window = layered(
        scene
            .view(FloatingOptions::default(), scene.shown.binding())
            .padding_edges(
                elg_geometry::Edges::TOP,
                elg_ui::Prop::from_fn(move || moved.get()),
            ),
    );

    layout(&mut window);
    window.click(110.0, 130.0);
    assert_eq!(scene.content_clicks.get(), 1);

    pad.set(50.0);
    layout(&mut window);

    // 50 further down.
    window.click(110.0, 130.0);
    assert_eq!(scene.content_clicks.get(), 1);

    window.click(110.0, 180.0);
    assert_eq!(scene.content_clicks.get(), 2);
}

/// The panel of a popover open near a button in the middle of a window of 240 by 160.
fn popover_window(padded: bool) -> Window {
    let shown = State::new(true);
    let mut window = Window::sized(
        window_layer(
            elg_ui::Button::new("Anchor", || {})
                .popover_with(
                    shown.binding(),
                    || elg_ui::Text::new("Popover content").into_view(),
                    |_| elg_ui::PopoverOptions {
                        boundary: FloatingBoundary::Window,
                        padded: elg_ui::IntoProp::into_prop(padded),
                        ..Default::default()
                    },
                )
                .frame(240.0, 160.0),
        ),
        240.0,
        160.0,
    );

    layout(&mut window);

    window
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// The commands of the panel: its layer, and what is in it.
fn panel(window: &Window) -> elg_render::display::Layer {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .find_map(|command| match command {
            elg_render::display::Command::Layer(layer) => Some(*layer),
            _ => None,
        })
        .expect("a layer for the panel")
}

#[test]
fn a_popover_is_a_panel_below_its_view_and_centred_on_it() {
    let window = popover_window(true);
    let layer = panel(&window);

    assert!(near(layer.bounds.x, 49.785), "{:?}", layer.bounds);
    assert!(near(layer.bounds.y, 101.215));
    assert!(near(layer.bounds.width, 140.43));
    assert!(near(layer.bounds.height, 44.43));

    let shadow = layer.shadow.expect("a shadow");

    assert!(near(shadow.radius, 12.0) && near(shadow.y, 3.0) && near(shadow.color.a, 0.28));

    // The surface, then what is clipped to its shape, and the outline over it.
    let names: Vec<&str> = layer
        .children
        .iter()
        .map(|command| match command {
            elg_render::display::Command::Rect(rect) if rect.border_width > 0.0 => "outline",
            elg_render::display::Command::Rect(_) => "surface",
            elg_render::display::Command::Clip(_) => "clip",
            _ => "other",
        })
        .collect();

    assert_eq!(names, ["surface", "clip", "outline"]);

    let elg_render::display::Command::Rect(surface) = &layer.children[0] else {
        panic!()
    };

    assert!(near(surface.radii.top_left, 10.0));

    let elg_render::display::Command::Rect(outline) = &layer.children[2] else {
        panic!()
    };

    assert_eq!(surface.rect, outline.rect);
}

#[test]
fn a_popover_without_padding_is_as_big_as_its_content() {
    let window = popover_window(false);
    let layer = panel(&window);
    let elg_render::display::Command::Rect(surface) = &layer.children[0] else {
        panic!()
    };

    assert!(near(surface.rect.x, 61.785), "{:?}", surface.rect);
    assert!(near(surface.rect.y, 101.215));
    assert!(near(surface.rect.width, 116.43));
    assert!(near(surface.rect.height, 20.43));
}

#[test]
fn the_style_of_the_environment_makes_the_panel_each_time_a_popover_opens() {
    struct Counting(Rc<Cell<u32>>, Rc<Cell<Option<bool>>>);

    impl elg_ui::PopoverStyle for Counting {
        fn make_body(&self, popover: elg_ui::PopoverConfiguration) -> View {
            self.0.set(self.0.get() + 1);
            self.1.set(Some(popover.is_padded()));

            popover.content()
        }
    }

    let (built, padded) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(None)));
    let shown = State::new(true);
    let mut window = layered(square().frame(50.0, 20.0).popover_with(
        shown.binding(),
        || square().frame(80.0, 40.0).into_view(),
        |options| {
            options
                .boundary(FloatingBoundary::Window)
                .padded(false)
                .style(Counting(built.clone(), padded.clone()))
        },
    ));

    layout(&mut window);

    assert_eq!(built.get(), 1);
    assert_eq!(padded.get(), Some(false));

    shown.set(false);
    layout(&mut window);
    shown.set(true);
    layout(&mut window);

    assert_eq!(built.get(), 2);
}

#[test]
fn what_is_shown_follows_its_anchor_when_the_view_it_is_in_scrolls() {
    let scene = Scene::new();

    scene.shown.set(true);

    let mut window = layered(
        elg_ui::ScrollView::new(
            elg_ui::VStack::new()
                .spacing(0.0)
                .child(square().frame(100.0, 100.0))
                .child(scene.view(
                    FloatingOptions {
                        // Open, and the window still takes the scroll.
                        dismiss: FloatingDismiss {
                            outside_click: false,
                            ..FloatingDismiss::default()
                        },
                        ..FloatingOptions::default()
                    },
                    scene.shown.binding(),
                ))
                .child(square().frame(100.0, 600.0)),
        )
        .axes(elg_ui::ScrollAxes::Vertical)
        .into_view(),
    );

    layout(&mut window);

    // The anchor is at (275, 200): the stack put it at (175, 100) and the offset moved it.
    window.click(285.0, 240.0);
    assert_eq!(scene.content_clicks.get(), 1, "shown below the anchor");

    let mut event = elg_ui::ScrollEvent::new(elg_geometry::Point::new(300.0, 200.0), 0.0, 50.0);

    event.precise = true;
    window.events.scroll(event);
    layout(&mut window);

    // 50 up.
    window.click(285.0, 190.0);
    assert_eq!(scene.content_clicks.get(), 2, "it moved with the anchor");
}

/// A list that scrolls, with something open over its top that a press outside closes.
fn over_a_list(open: impl Fn(View) -> View) -> (Window, State<f32>) {
    let offset = State::new(0.0);
    let anchor = open(square().frame(50.0, 20.0).into_view());
    let window = layered(
        ZStack::new()
            .alignment(elg_geometry::Alignment::TOP_LEADING)
            .child(elg_ui::EventExt::on_scroll(
                square().frame(400.0, 300.0),
                move |event: &elg_ui::ScrollEvent| {
                    offset.set(offset.peek() + event.dy);

                    true
                },
            ))
            .child(anchor)
            .into_view(),
    );

    (window, offset)
}

fn scroll_at(window: &mut Window, x: f32, y: f32) {
    let mut event = elg_ui::ScrollEvent::new(elg_geometry::Point::new(x, y), 0.0, 50.0);

    event.precise = true;
    window.events.scroll(event);
    layout(window);
}

#[test]
fn what_is_behind_a_popover_scrolls_and_the_popover_stays_open() {
    let shown = State::new(true);
    let (mut window, offset) = over_a_list(|anchor| {
        anchor.popover(shown.binding(), || square().frame(80.0, 40.0).into_view())
    });

    layout(&mut window);
    scroll_at(&mut window, 300.0, 250.0);

    assert_eq!(offset.get(), 50.0);
    assert!(shown.get());

    // A press there is still the popover's.
    window.click(300.0, 250.0);
    layout(&mut window);

    assert!(!shown.get());
}

#[test]
fn a_scroll_over_a_popover_is_not_for_what_is_behind_it() {
    let shown = State::new(true);
    let (mut window, offset) = over_a_list(|anchor| {
        anchor.popover(shown.binding(), || {
            square()
                .frame(80.0, 40.0)
                .on_scroll(|_: &elg_ui::ScrollEvent| true)
        })
    });

    layout(&mut window);

    let panel = panel(&window).bounds;

    scroll_at(
        &mut window,
        panel.x + panel.width / 2.0,
        panel.y + panel.height / 2.0,
    );

    assert_eq!(offset.get(), 0.0);
    assert!(shown.get());
}

#[test]
fn a_scroll_over_a_popover_that_does_not_scroll_goes_nowhere() {
    let shown = State::new(true);
    let (mut window, offset) = over_a_list(|anchor| {
        anchor.popover(shown.binding(), || square().frame(80.0, 40.0).into_view())
    });

    layout(&mut window);

    let panel = panel(&window).bounds;

    scroll_at(
        &mut window,
        panel.x + panel.width / 2.0,
        panel.y + panel.height / 2.0,
    );

    assert_eq!(offset.get(), 0.0);
    assert!(shown.get());
}

#[test]
fn a_double_tap_of_two_fingers_goes_to_what_is_behind_a_popover() {
    let shown = State::new(true);
    let taps = State::new(0);
    let mut window = layered(
        ZStack::new()
            .alignment(elg_geometry::Alignment::TOP_LEADING)
            .child(
                square()
                    .frame(400.0, 300.0)
                    .on_two_finger_double_tap(move |_| taps.set(taps.peek() + 1)),
            )
            .child(
                square()
                    .frame(50.0, 20.0)
                    .popover(shown.binding(), || square().frame(80.0, 40.0).into_view()),
            )
            .into_view(),
    );

    layout(&mut window);
    window
        .events
        .two_finger_double_tap(elg_geometry::Point::new(300.0, 250.0));

    assert_eq!(taps.get(), 1);
    assert!(shown.get());
}

/// Where the item of the menu that is open is.
fn menu_item(window: &Window) -> Option<elg_geometry::Rect> {
    fn within(window: &Window, id: elg_ui::ElementId) -> Option<elg_geometry::Rect> {
        if window.tree.name(id) == Some("MenuItem") {
            return window.tree.frame(id);
        }

        window
            .tree
            .children(id)
            .into_iter()
            .find_map(|child| within(window, child))
    }

    within(window, window.root)
}

/// Scrolls over the menu that is open and then beside it: only the second is for what is behind it.
fn scrolls_only_beside_the_menu(window: &mut Window, offset: State<f32>) {
    let item = menu_item(window).expect("the menu is open");

    scroll_at(
        window,
        item.x + item.width / 2.0,
        item.y + item.height / 2.0,
    );

    assert_eq!(offset.get(), 0.0);

    scroll_at(window, 300.0, 250.0);

    assert_eq!(offset.get(), 50.0);
    assert_eq!(
        menu_item(window),
        Some(item),
        "it is still open, where it was"
    );
}

#[test]
fn what_is_behind_a_menu_scrolls_and_the_menu_stays_open() {
    let (mut window, offset) = over_a_list(|_| {
        common::menu_button("File", || elg_ui::MenuItem::new("New", || {}).into_view()).into_view()
    });

    layout(&mut window);
    window.click(10.0, 10.0);
    layout(&mut window);
    scrolls_only_beside_the_menu(&mut window, offset);
}

#[test]
fn what_is_behind_a_context_menu_scrolls_and_the_menu_stays_open() {
    use elg_platform::PointerButton::Right;
    use elg_ui::OverlayExt;
    use elg_ui::PointerKind;

    let (mut window, offset) = over_a_list(|anchor| {
        anchor.context_menu(|| elg_ui::MenuItem::new("Copy", || {}).into_view())
    });

    layout(&mut window);
    window.button(PointerKind::Down, 10.0, 10.0, Right, 1);
    window.button(PointerKind::Up, 10.0, 10.0, Right, 1);
    layout(&mut window);
    scrolls_only_beside_the_menu(&mut window, offset);
}

#[test]
fn what_is_behind_a_sheet_does_not_scroll_with_a_popover_above_it() {
    use elg_ui::OverlayExt;

    let (sheet, shown) = (State::new(true), State::new(true));
    let (mut window, offset) = over_a_list(|anchor| {
        anchor.sheet(sheet.binding(), move || {
            square()
                .frame(100.0, 60.0)
                .popover(shown.binding(), || square().frame(40.0, 20.0).into_view())
        })
    });

    layout(&mut window);
    scroll_at(&mut window, 10.0, 290.0);

    assert_eq!(offset.get(), 0.0);
    assert!(sheet.get() && shown.get());
}

/// The colours that the window draws, each time that one is drawn, in order.
fn drawn_colors(window: &Window) -> Vec<elg_paint::Color> {
    use elg_render::display::Command;

    fn within(commands: &[Command], into: &mut Vec<elg_paint::Color>) {
        for command in commands {
            match command {
                Command::Rect(rect) => {
                    if let elg_paint::ShapeStyle::Color(color) = rect.fill {
                        into.push(color);
                    }
                }
                Command::Clip(clip) => within(&clip.children, into),
                Command::Layer(layer) => within(&layer.children, into),
                _ => {}
            }
        }
    }

    let mut colors = Vec::new();

    within(&window.tree.paint(window.root, 1.0).commands, &mut colors);

    colors
}

#[test]
fn an_inlay_is_drawn_under_the_sheet_that_opened_after_it_and_in_front_once_that_has_gone() {
    use elg_animation::{Animation, Transition, set_frame_time};
    use elg_paint::Color;
    use elg_render::display::{Command, RectCommand};
    use elg_ui::{FloatingLayer, Inlay, OverlayExt, PopupMotion, SheetInFront};

    const PANEL: Color = Color::new(1.0, 0.0, 0.0, 1.0);
    const EARLIER: Color = Color::new(0.0, 0.0, 1.0, 1.0);
    const SHEET: Color = Color::new(0.0, 1.0, 0.0, 1.0);

    set_frame_time(200.0);

    let (first, second) = (State::new(true), State::new(false));
    let sheet = |color: Color| move || elg_ui::Rectangle.fill(color).frame(100.0, 60.0);
    let mut window = layered(
        square()
            .frame(50.0, 20.0)
            .sheet_with(first.binding(), sheet(EARLIER), |options| {
                options.motion(PopupMotion::none())
            })
            .sheet_with(second.binding(), sheet(SHEET), |options| {
                options.motion(PopupMotion::new(
                    Transition::opacity(),
                    Animation::linear(1.0),
                ))
            })
            .into_view(),
    );

    layout(&mut window);

    let layer = FloatingLayer::of_window(&window.tree, window.root).expect("it has a layer");
    let since = layer.next();

    assert_eq!(layer.sheet_since(since), None, "the first was there before");
    second.set(true);
    layout(&mut window);
    set_frame_time(202.0);
    layout(&mut window);

    let sheet = layer
        .sheet_since(since)
        .expect("the second came after")
        .sheet;
    let command = Command::Rect(RectCommand {
        rect: elg_geometry::Rect::new(1.0, 2.0, 30.0, 40.0),
        radii: Default::default(),
        fill: elg_paint::ShapeStyle::Color(PANEL),
        border: Color::CLEAR,
        border_width: 0.0,
    });
    let inlay = Inlay::new(
        Some(sheet),
        vec![command],
        elg_geometry::Point::new(10.0, 20.0),
    );
    let Command::Rect(moved) = &inlay.commands[0] else {
        panic!("it is a rectangle");
    };

    assert_eq!((moved.rect.x, moved.rect.y), (11.0, 22.0));
    layer.set_inlays(vec![inlay.clone()]);
    assert!(window.tree.take_changed(), "the window has to draw it");
    layer.set_inlays(vec![inlay]);
    assert!(!window.tree.take_changed(), "it draws it already");

    let order = |window: &Window| -> Vec<Color> {
        drawn_colors(window)
            .into_iter()
            .filter(|color| [PANEL, EARLIER, SHEET].contains(color))
            .collect()
    };

    assert_eq!(order(&window), [EARLIER, PANEL, SHEET]);

    // It is closed and fades, still in front.
    second.set(false);
    layout(&mut window);
    set_frame_time(202.5);

    let leaving = true;

    assert_eq!(
        layer.sheet_since(since),
        Some(SheetInFront { sheet, leaving })
    );
    // What is leaving is drawn behind what is open, and the inlay stays under it.
    assert_eq!(order(&window)[..2], [PANEL, SHEET]);

    set_frame_time(204.0);
    window.tree.paint(window.root, 1.0);
    layout(&mut window);
    assert_eq!(layer.sheet_since(since), None);
    assert_eq!(order(&window), [EARLIER, PANEL]);

    layer.set_inlays(Vec::new());
    assert!(window.tree.take_changed());
    assert_eq!(order(&window), [EARLIER]);
}

#[test]
fn content_with_a_motion_comes_and_goes_by_it_and_takes_no_press_while_it_goes() {
    use elg_animation::{Animation, Transition, set_frame_time};
    use elg_ui::PopupMotion;

    set_frame_time(100.0);

    let scene = Scene::new();
    let options = FloatingOptions {
        motion: Some(PopupMotion::new(
            Transition::opacity(),
            Animation::linear(1.0),
        )),
        ..FloatingOptions::default()
    };
    let mut window = scene.window(options);
    let closed = window.tree.paint(window.root, 1.0).commands.len();

    scene.shown.set(true);
    layout(&mut window);

    // It is coming in.
    assert!(window.tree.paint(window.root, 1.0).animating);

    set_frame_time(100.5);

    assert!(window.tree.paint(window.root, 1.0).commands.len() > closed);

    set_frame_time(102.0);
    window.tree.paint(window.root, 1.0);
    layout(&mut window);

    assert!(!window.tree.paint(window.root, 1.0).animating, "it is in");

    // Going out: still drawn, and what is under it is not covered by it.
    scene.shown.set(false);
    layout(&mut window);

    assert!(window.tree.paint(window.root, 1.0).animating);
    assert!(window.tree.paint(window.root, 1.0).commands.len() > closed);

    window.click(110.0, 105.0);

    assert_eq!(
        scene.anchor_clicks.get(),
        1,
        "the press reached the view under it"
    );
    assert_eq!(scene.content_clicks.get(), 0);

    set_frame_time(104.0);
    window.tree.paint(window.root, 1.0);
    layout(&mut window);
    layout(&mut window);

    assert_eq!(window.tree.paint(window.root, 1.0).commands.len(), closed);

    set_frame_time(0.0);
}

/// A style of popovers that fades them, and one that has no motion.
struct Fading;

impl elg_ui::PopoverStyle for Fading {
    fn make_body(&self, popover: elg_ui::PopoverConfiguration) -> View {
        popover.content()
    }

    fn motion(&self) -> Option<elg_ui::PopupMotion> {
        Some(elg_ui::PopupMotion::new(
            elg_animation::Transition::opacity(),
            elg_animation::Animation::linear(1.0),
        ))
    }
}

fn styled_popover(style: impl elg_ui::PopoverStyle, motion: Option<elg_ui::PopupMotion>) -> Window {
    let shown = State::new(false);
    let mut window = layered(square().frame(50.0, 20.0).popover_with(
        shown.binding(),
        || square().frame(80.0, 40.0).into_view(),
        move |_| elg_ui::PopoverOptions {
            boundary: FloatingBoundary::Window,
            padded: elg_ui::IntoProp::into_prop(false),
            motion,
            style: Some(elg_ui::AnyPopoverStyle::new(style)),
            ..Default::default()
        },
    ));

    layout(&mut window);

    // Opened by the view, inside the animation of a frame.
    shown.set(true);
    layout(&mut window);

    window
}

#[test]
fn a_popover_takes_its_motion_from_its_style_unless_its_options_give_one() {
    elg_animation::set_frame_time(100.0);

    let styled = styled_popover(Fading, None);
    let own = styled_popover(Fading, Some(elg_ui::PopupMotion::none()));
    let plain = styled_popover(elg_ui::DefaultPopoverStyle, None);

    assert!(styled.tree.paint(styled.root, 1.0).animating, "the style's");
    assert!(!own.tree.paint(own.root, 1.0).animating, "its own: none");
    assert!(
        !plain.tree.paint(plain.root, 1.0).animating,
        "no style motion"
    );

    elg_animation::set_frame_time(0.0);
}

#[test]
fn options_set_by_name_move_the_content_the_way_the_struct_would() {
    let shown = State::new(true);
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let view = square()
        .frame(50.0, 20.0)
        .floating_with(
            shown.binding(),
            move || {
                let counted = counted.clone();

                square()
                    .frame(80.0, 40.0)
                    .on_click(move |_| counted.set(counted.get() + 1))
            },
            |options| options.boundary(FloatingBoundary::Window).spacing(30.0),
        )
        .offset(100.0, 100.0);
    let mut window = layered(view);

    layout(&mut window);

    // With no spacing the content would be under the anchor from y = 120; 30 points away it is
    // not there at 130 and is there at 160.
    window.click(110.0, 130.0);
    assert_eq!(clicks.get(), 0);

    window.click(110.0, 160.0);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn what_moves_in_floating_content_glides_when_the_pointer_moves_before_the_frame() {
    use elg_animation::{
        Animation, LayoutAnimationScope, set_frame_time, take_flush_animation, with_animation,
    };

    set_frame_time(100.0);

    let shown = State::new(true);
    let width = State::new(0.0_f32);
    let grown = width;
    let mut window = layered(
        square()
            .frame(50.0, 20.0)
            .floating(
                shown.binding(),
                move || {
                    square()
                        .frame(10.0, 10.0)
                        .padding_edges(
                            elg_geometry::Edges::LEADING,
                            elg_ui::Prop::from_fn(move || grown.get()),
                        )
                        .frame(80.0, 40.0)
                },
                FloatingOptions {
                    boundary: FloatingBoundary::Window,
                    ..FloatingOptions::default()
                },
            )
            .offset(100.0, 100.0),
    );
    // What the app does for a frame: the effects, then the layout under the animation they ran in.
    let frame = |window: &mut Window| {
        window.frame();

        let scope = LayoutAnimationScope::new(take_flush_animation());

        window.relayout();
        drop(scope);
        elg_reactive::end_update();
    };

    frame(&mut window);

    // The square, in the middle of the content until what is left of it grows.
    let moving = *window.path_at(140.0, 140.0).last().expect("the square");
    let before = window.tree.frame(moving).unwrap().x;

    // A press flips something in the content in an animation, and the pointer moves before the frame is built (Windows
    // tells of a move after a press where the pointer did not move).
    with_animation(Animation::linear(1.0), || width.set(60.0));
    // The app runs the effects of an event once it is handled.
    elg_reactive::flush_effects();
    window.move_to(5.0, 5.0);
    frame(&mut window);

    set_frame_time(100.5);

    let halfway = window.tree.frame(moving).unwrap().x;

    set_frame_time(101.5);

    let after = window.tree.frame(moving).unwrap().x;

    set_frame_time(0.0);

    assert!((after - before - 30.0).abs() < 0.01, "{before} to {after}");
    assert!(
        (halfway - before - 15.0).abs() < 0.01,
        "half way it is at {halfway}, from {before} to {after}"
    );
}

/// Something of 80 by the height that `high` says, that floats below a view of 50 by 20 at the height that `at` says.
fn below_what_moves(at: State<f32>, high: State<f32>, overflow: FloatingOverflow) -> Window {
    let content = move || square().frame(80.0, high);
    let anchor =
        square()
            .frame(50.0, 20.0)
            .floating_with(State::new(true), content, move |options| {
                options
                    .boundary(FloatingBoundary::Window)
                    .overflow(overflow)
            });
    let mut window = layered(anchor.offset(100.0, move || at.get()).into_view());

    layout(&mut window);

    window
}

/// The top and the height of what floats in the window.
fn floats_at(window: &mut Window) -> (f32, f32) {
    // It is told where its view is drawn as the window is painted.
    layout(window);
    window.tree.paint(window.root, 1.0);

    let frame = window.floats_at();

    (frame.y, frame.height)
}

#[test]
fn what_floats_stops_at_the_edge_as_its_view_moves_there_and_does_not_jump_over_it() {
    let (at, high) = (State::new(100.0), State::new(40.0));
    let mut window = below_what_moves(at, high, FloatingOverflow::Clamp);

    assert_eq!(floats_at(&mut window), (120.0, 40.0));

    for (y, top) in [
        (230.0, 250.0),
        (245.0, 260.0),
        (270.0, 260.0),
        (230.0, 250.0),
    ] {
        at.set(y);
        assert_eq!(floats_at(&mut window).0, top, "with the view at {y}");
    }
}

#[test]
fn what_floats_near_the_edge_grows_away_from_it_and_stays_on_its_side() {
    let (at, high) = (State::new(200.0), State::new(40.0));
    let mut window = below_what_moves(at, high, FloatingOverflow::Clamp);

    assert_eq!(floats_at(&mut window), (220.0, 40.0));

    high.set(120.0);
    assert_eq!(floats_at(&mut window), (180.0, 120.0));

    high.set(40.0);
    assert_eq!(floats_at(&mut window), (220.0, 40.0));
}

#[test]
fn what_may_flip_leaves_its_view_free_as_it_grows() {
    let (at, high) = (State::new(200.0), State::new(40.0));
    let mut window = below_what_moves(at, high, FloatingOverflow::Flip);

    assert_eq!(floats_at(&mut window), (220.0, 40.0));

    high.set(120.0);
    assert_eq!(floats_at(&mut window), (80.0, 120.0));
}

#[test]
fn a_popover_has_the_size_that_it_is_given_with_the_space_around_it_on_top() {
    let most = State::new(90.0);
    let shown = |padded: bool, content: fn() -> View| {
        let mut window = layered(square().frame(50.0, 20.0).popover_with(
            State::new(true),
            content,
            move |options| {
                options
                    .boundary(FloatingBoundary::Window)
                    .padded(padded)
                    .min_width(120)
                    .max_width(200)
                    .max_height(most)
            },
        ));

        layout(&mut window);

        window
    };
    let size = |window: &Window| {
        let panel = window.floats_at();

        (panel.width, panel.height)
    };

    let small = || square().frame(40.0, 30.0);
    let large = || {
        square().frame_with(|o| {
            o.width(elg_ui::Length::Fill)
                .ideal_width(300.0)
                .height(400.0)
        })
    };

    assert_eq!(size(&shown(false, small)), (120.0, 30.0));
    assert_eq!(size(&shown(true, small)), (144.0, 54.0));

    let mut window = shown(false, large);

    assert_eq!(size(&window), (200.0, 90.0));

    // It follows state while it is open.
    most.set(140.0);
    layout(&mut window);
    assert_eq!(size(&window), (200.0, 140.0));
}
