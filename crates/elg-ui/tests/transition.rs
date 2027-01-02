//! What a view does as it comes in or goes out of a view that changes, when the change is animated.

mod common;

use common::{Window, square};
use elg_animation::{Animation, Transition, set_frame_time, with_animation};
use elg_geometry::{HorizontalAlignment, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::State;
use elg_render::display::{Command, RectCommand};
use elg_ui::{
    ColorPicker, ForEach, If, IntoView, LayoutExt, Placement, Rectangle, ShapeExt, Spacer, VStack,
    View, ZStack, canvas,
};

fn layout(window: &mut Window) {
    window.frame();
    window.relayout();
    window.relayout();
}

fn size(window: &Window) -> Size {
    window.tree.frame(window.root).unwrap().size()
}

/// How opaque what is drawn is: a rectangle by its fill, and what is in a layer by the layer.
fn opacities(window: &Window) -> Vec<f32> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .map(|command| match command {
            Command::Layer(layer) => layer.opacity,
            Command::Rect(rect) => match &rect.fill {
                elg_paint::ShapeStyle::Color(color) => color.a,
                _ => 1.0,
            },
            _ => 1.0,
        })
        .collect()
}

fn window(on: &State<bool>) -> Window {
    Window::fill(
        VStack::new()
            .spacing(0.0)
            .child(If::new(*on, square().frame(20.0, 20.0)).otherwise(square().frame(30.0, 50.0)))
            .child(square().frame(10.0, 10.0)),
    )
}

#[test]
fn a_change_with_no_animation_swaps_the_views_at_once() {
    let on = State::new(true);
    let mut window = window(&on);
    let count = |window: &Window| window.tree.len();
    let before = count(&window);

    on.set(false);
    layout(&mut window);

    assert_eq!(size(&window).height, 60.0);
    assert!(count(&window) <= before + 1, "the old view is gone");
}

#[test]
fn an_animated_change_keeps_what_goes_on_screen_fading_until_it_is_over_and_the_layout_is_the_new_one()
 {
    set_frame_time(100.0);

    let on = State::new(true);
    let mut window = window(&on);

    with_animation(Animation::linear(1.0), || on.set(false));
    layout(&mut window);

    // The layout is that of what came: 50 and 10 high; what goes is still drawn, fading out, and
    // what came is fading in.
    assert_eq!(size(&window).height, 60.0);

    set_frame_time(100.5);

    let fading: Vec<f32> = opacities(&window)
        .into_iter()
        .filter(|opacity| *opacity < 1.0)
        .collect();

    assert_eq!(fading.len(), 2, "{fading:?}");
    assert!(
        fading.iter().all(|opacity| (*opacity - 0.5).abs() < 0.05),
        "{fading:?}"
    );

    let during = window.tree.len();

    set_frame_time(102.0);

    // Over: what is painted is no more than what is there, and the layout that follows removes it.
    window.tree.paint(window.root, 1.0);
    layout(&mut window);

    assert!(window.tree.len() < during, "what left is removed");
    assert!(opacities(&window).iter().all(|opacity| *opacity == 1.0));

    set_frame_time(0.0);
}

#[test]
fn a_view_that_goes_in_place_is_gone_at_once_in_an_animated_change() {
    set_frame_time(100.0);

    let on = State::new(false);
    let comes_only = Transition::asymmetric(Transition::opacity(), Transition::identity());
    let mut window = Window::fill(VStack::new().child(If::new(
        on,
        square().frame(40.0, 40.0).transition(comes_only),
    )));

    layout(&mut window);

    let without = window.tree.len();

    with_animation(Animation::linear(1.0), || on.set(true));
    layout(&mut window);
    set_frame_time(100.5);

    // It still comes in as its transition says.
    assert!(
        opacities(&window)
            .iter()
            .any(|opacity| (*opacity - 0.5).abs() < 0.05)
    );

    set_frame_time(102.0);
    with_animation(Animation::linear(1.0), || on.set(false));
    layout(&mut window);

    assert_eq!(window.tree.len(), without);

    set_frame_time(0.0);
}

#[test]
fn a_view_that_is_leaving_takes_no_presses() {
    set_frame_time(100.0);

    let on = State::new(true);
    let clicks = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = clicks.clone();
    let mut window = Window::fill(If::new(
        on,
        elg_ui::EventExt::on_click(square().frame(50.0, 50.0), move |_| {
            counted.set(counted.get() + 1)
        }),
    ));

    with_animation(Animation::linear(1.0), || on.set(false));
    layout(&mut window);
    set_frame_time(100.5);
    window.click(10.0, 10.0);

    assert_eq!(clicks.get(), 0);

    set_frame_time(0.0);
}

#[test]
fn the_transition_of_a_view_says_how_it_comes_in() {
    set_frame_time(100.0);

    let on = State::new(false);
    let mut window = Window::fill(
        VStack::new().child(If::new(
            on,
            square()
                .frame(40.0, 40.0)
                .transition(Transition::offset(100.0, 0.0)),
        )),
    );

    layout(&mut window);

    with_animation(Animation::linear(1.0), || on.set(true));
    layout(&mut window);
    set_frame_time(100.5);

    let rect = window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .find_map(|command| match command {
            Command::Rect(rect) => Some(rect.rect),
            _ => None,
        })
        .expect("the view is drawn");

    // Half way in from 100 points away.
    assert!(
        (rect.x - 50.0 - window.tree.frame(window.root).unwrap().x).abs() < 3.0,
        "{rect:?}"
    );

    set_frame_time(0.0);
}

fn list(items: &State<Vec<i32>>) -> Window {
    Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        *items,
        |item| *item,
        |_| square().frame(20.0, 20.0),
    )))
}

#[test]
fn an_item_that_goes_in_an_animated_change_fades_out_and_takes_no_room() {
    set_frame_time(100.0);

    let items = State::new(vec![1, 2, 3]);
    let mut window = list(&items);

    layout(&mut window);
    assert_eq!(size(&window).height, 60.0);

    with_animation(Animation::linear(1.0), || items.set(vec![1, 3]));
    layout(&mut window);

    assert_eq!(size(&window).height, 40.0);

    set_frame_time(100.5);

    let fading = opacities(&window)
        .into_iter()
        .filter(|opacity| *opacity < 1.0)
        .count();

    assert_eq!(fading, 1);

    let during = window.tree.len();

    set_frame_time(102.0);
    window.tree.paint(window.root, 1.0);
    layout(&mut window);

    assert!(window.tree.len() < during, "what left is removed");
    assert!(opacities(&window).iter().all(|opacity| *opacity == 1.0));

    set_frame_time(0.0);
}

#[test]
fn an_item_that_goes_with_no_animation_is_gone_at_once() {
    let items = State::new(vec![1, 2, 3]);
    let mut window = list(&items);

    layout(&mut window);

    let before = window.tree.len();

    items.set(vec![1, 3]);
    layout(&mut window);

    assert!(window.tree.len() < before);
    assert_eq!(size(&window).height, 40.0);
}

#[test]
fn an_item_that_comes_into_an_empty_list_in_an_animated_change_fades_in() {
    set_frame_time(100.0);

    let items = State::new(Vec::new());
    let mut window = list(&items);

    layout(&mut window);

    with_animation(Animation::linear(1.0), || items.set(vec![1]));
    layout(&mut window);
    set_frame_time(100.5);

    let fading: Vec<f32> = opacities(&window)
        .into_iter()
        .filter(|opacity| *opacity < 1.0)
        .collect();

    assert_eq!(fading.len(), 1, "{fading:?}");
    assert!((fading[0] - 0.5).abs() < 0.05, "{fading:?}");

    set_frame_time(0.0);
}

#[test]
fn a_transition_of_ones_own_turns_and_blurs_the_view_on_its_way() {
    set_frame_time(100.0);

    let on = State::new(false);
    let mut window = Window::fill(
        VStack::new().child(If::new(
            on,
            square()
                .frame(40.0, 40.0)
                .transition_with(|away| away.opacity(0).rotation(90).blur(8)),
        )),
    );

    layout(&mut window);
    with_animation(Animation::linear(1.0), || on.set(true));
    layout(&mut window);
    set_frame_time(100.5);

    let commands = window.tree.paint(window.root, 1.0).commands;
    let Some(Command::Layer(layer)) = commands.first() else {
        panic!("it is drawn as one: {commands:?}");
    };

    assert!((layer.opacity - 0.5).abs() < 0.01);
    assert!((layer.blur - 4.0).abs() < 0.01);
    assert!(layer.transform.is_some(), "it is turned");

    set_frame_time(102.0);

    let commands = window.tree.paint(window.root, 1.0).commands;

    assert!(matches!(commands.first(), Some(Command::Rect(_))));

    set_frame_time(0.0);
}

const FIRST: Color = Color::new(1.0, 0.0, 0.0, 1.0);
const SECOND: Color = Color::new(0.0, 0.0, 1.0, 1.0);

/// Two pages of 100 points, one in the place of the other, that come and go with `transition`.
fn pages(second: State<bool>, transition: impl Fn() -> Transition) -> Window {
    let page = |color: Color| -> View {
        Rectangle
            .fill(color)
            .frame(100.0, 100.0)
            .transition(transition())
    };

    Window::fill(ZStack::new().child(If::new(second, page(SECOND)).otherwise(page(FIRST))))
}

/// The left edges of what is drawn, from the one at the back to the one in front.
fn drawn(window: &Window) -> Vec<(f32, bool)> {
    fn collect(commands: &[Command], into: &mut Vec<(f32, bool)>) {
        for command in commands {
            match command {
                Command::Layer(layer) => collect(&layer.children, into),
                Command::Rect(rect) => {
                    let ShapeStyle::Color(color) = rect.fill else {
                        continue;
                    };

                    into.push((rect.rect.x.round(), color.b > color.r));
                }
                _ => {}
            }
        }
    }

    let mut found = Vec::new();

    collect(&window.tree.paint(window.root, 1.0).commands, &mut found);

    found
}

#[test]
fn a_page_slides_over_another_outside_of_a_router_too() {
    set_frame_time(100.0);

    let second = State::new(false);
    let mut window = pages(second, Transition::page_slide);

    layout(&mut window);
    with_animation(Animation::linear(1.0), || second.set(true));
    layout(&mut window);
    set_frame_time(100.5);

    // The first one has gone half of its third, and the second half of its width, in front of it.
    assert_eq!(drawn(&window), [(-15.0, false), (50.0, true)]);

    set_frame_time(0.0);

    // The way back: the second goes from over the first.
    set_frame_time(100.0);

    let second = State::new(true);
    let mut window = pages(second, || Transition::page_slide().reversed());

    layout(&mut window);
    with_animation(Animation::linear(1.0), || second.set(false));
    layout(&mut window);
    set_frame_time(100.5);

    assert_eq!(drawn(&window), [(-15.0, false), (50.0, true)]);

    set_frame_time(0.0);
}

#[test]
fn a_view_that_goes_behind_another_is_there_until_that_has_come() {
    set_frame_time(100.0);

    let second = State::new(false);
    let mut window = pages(second, || {
        Transition::asymmetric(
            Transition::new(|away| away.slide_y(1)),
            Transition::new(|away| away.z_index(-1)),
        )
    });

    layout(&mut window);
    with_animation(Animation::linear(1.0), || second.set(true));
    layout(&mut window);
    set_frame_time(100.5);

    assert_eq!(drawn(&window), [(0.0, false), (0.0, true)]);

    set_frame_time(102.0);
    window.tree.paint(window.root, 1.0);
    layout(&mut window);

    assert_eq!(drawn(&window), [(0.0, true)]);

    set_frame_time(0.0);
}

/// The rectangles that are drawn of `view` halfway through leaving, in a window where it was drawn until then: where
/// it was, and after the view that it is in has gone 30 points down.
fn drawn_while_leaving(view: impl IntoView) -> [Vec<RectCommand>; 2] {
    fn rects(commands: Vec<Command>, found: &mut Vec<RectCommand>) {
        for command in commands {
            match command {
                Command::Rect(rect) => found.push(rect),
                Command::Layer(layer) => rects(layer.children, found),
                Command::Clip(clip) => rects(clip.children, found),
                _ => {}
            }
        }
    }

    set_frame_time(100.0);

    let (on, above) = (State::new(true), State::new(0.0));
    let around = VStack::new()
        .spacing(0.0)
        .child(If::new(on, view).otherwise(View::empty()));
    let mut window = Window::fill(
        VStack::new()
            .alignment(HorizontalAlignment::Leading)
            .spacing(0.0)
            .child(View::empty().frame(10.0, above))
            .child(around)
            .child(Spacer::new()),
    );

    window.tree.paint(window.root, 1.0);
    with_animation(Animation::linear(1.0), || on.set(false));
    layout(&mut window);
    set_frame_time(100.5);

    let drawn = [0.0, 30.0].map(|height| {
        above.set(height);
        layout(&mut window);

        let mut found = Vec::new();

        rects(window.tree.paint(window.root, 1.0).commands, &mut found);

        found
    });

    set_frame_time(0.0);

    drawn
}

#[test]
fn a_canvas_that_is_leaving_is_drawn_as_it_was_last() {
    let own = View::component(|| {
        // It ends as the view begins to leave.
        let width = State::new(12.0);

        canvas(move |context| {
            context.fill_rect(Rect::new(1.0, 2.0, width.get(), 5.0), Color::BLACK);
        })
        .frame(20.0, 20.0)
    });
    let drawn = drawn_while_leaving(own).map(|all| all.iter().map(|own| own.rect).collect());
    let [before, after]: [Vec<Rect>; 2] = drawn;

    assert_eq!(before, [Rect::new(1.0, 2.0, 12.0, 5.0)]);
    assert_eq!(after, [Rect::new(1.0, 32.0, 12.0, 5.0)]);
}

#[test]
fn a_color_picker_can_leave_in_an_animated_change() {
    let picker = View::component(|| {
        let color = State::new(Color::rgb(1.0, 0.0, 0.0));

        ColorPicker::unlabeled(color).into_view()
    });

    assert!(
        drawn_while_leaving(picker)
            .iter()
            .all(|all| !all.is_empty())
    );
}
