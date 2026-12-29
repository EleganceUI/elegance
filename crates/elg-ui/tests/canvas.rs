//! Immediate-mode drawing: a canvas runs its function when it is drawn, with its frame, and again
//! after what it read changed.

mod common;

use common::Window;
use elg_core::{AppCode, ErrorAction, begin_app_errors, end_app_errors, handle_app_errors};
use elg_geometry::{CornerRadii, FillRule, Path, Point, Rect, Size, StrokeStyle};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{GraphicsContext, LayoutExt, Length, canvas};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn black() -> Color {
    Color::new(0.0, 0.0, 0.0, 1.0)
}

fn commands(window: &Window, scale: f32) -> Vec<Command> {
    window.tree.paint(window.root, scale).commands
}

#[test]
fn the_function_runs_only_when_the_canvas_is_drawn_with_its_frame_and_the_scale() {
    let draws = Rc::new(Cell::new(0));
    let seen: Rc<Cell<Option<(Size, f32)>>> = Rc::default();
    let (counted, record) = (draws.clone(), seen.clone());
    let window = Window::fill(
        canvas(move |context| {
            counted.set(counted.get() + 1);
            record.set(Some((context.size(), context.scale())));
        })
        .frame(40.0, 30.0),
    );

    assert_eq!(draws.get(), 0, "not when it is made or laid out");

    commands(&window, 2.0);

    assert_eq!(draws.get(), 1);
    assert_eq!(seen.get(), Some((Size::new(40.0, 30.0), 2.0)));
}

#[test]
fn it_asks_for_a_frame_when_what_it_read_changes_and_draws_once_in_it() {
    let (count, unread) = (State::new(0), State::new(0));
    let (draws, last) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (counted, read, seen) = (draws.clone(), count, last.clone());
    let mut window = Window::fill(
        canvas(move |_| {
            counted.set(counted.get() + 1);
            seen.set(read.get());
        })
        .frame(40.0, 30.0),
    );

    commands(&window, 1.0);
    window.tree.take_changed();
    window.frame();

    // Not what it did not read.
    unread.set(1);
    window.frame();

    assert!(!window.tree.take_changed());

    count.set(1);
    count.set(2);
    window.frame();

    assert!(window.tree.take_changed(), "a frame is needed");
    assert_eq!(draws.get(), 1, "and it has not drawn yet");

    commands(&window, 1.0);

    assert_eq!((draws.get(), last.get()), (2, 2));

    // It reads again each time it draws, so what it read now is what it follows.
    window.tree.take_changed();
    count.set(3);
    window.frame();

    assert!(window.tree.take_changed());
}

#[test]
fn it_takes_what_is_proposed_and_ten_points_where_nothing_is() {
    let window = Window::fill(canvas(|_| {}));

    assert_eq!(
        window.tree.frame(window.root).unwrap().size(),
        Size::new(100.0, 100.0)
    );

    let window =
        Window::fill(canvas(|_| {}).frame_with(|o| o.width(Length::Ideal).height(Length::Ideal)));

    assert_eq!(
        window.tree.frame(window.root).unwrap().size(),
        Size::new(10.0, 10.0)
    );
}

#[test]
fn rectangles_are_drawn_from_the_corner_of_the_canvas_and_empty_ones_not_at_all() {
    let window = Window::fill(
        canvas(|context| {
            context.fill_rect(Rect::new(1.0, 2.0, 10.0, 8.0), black());
            context.fill_rect(Rect::new(0.0, 0.0, 0.0, 8.0), black());
            context.fill_rect(Rect::new(0.0, 0.0, -4.0, 8.0), black());
            context.fill_rect(Rect::new(0.0, 0.0, f32::NAN, 8.0), black());
            context.stroke_rect(Rect::new(0.0, 0.0, 20.0, 10.0), black(), -3.0);
            context.draw_rect(
                Rect::new(5.0, 5.0, 20.0, 10.0),
                CornerRadii::all(3.0),
                ShapeStyle::Color(black()),
                Color::new(1.0, 0.0, 0.0, 1.0),
                2.0,
            );
        })
        .frame(40.0, 30.0),
    );
    let drawn = commands(&window, 1.0);
    let rects: Vec<_> = drawn
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect),
            _ => None,
        })
        .collect();

    // The canvas is in the middle of the window; its frame is where it was laid out.
    let frame = window.tree.frame(window.root).unwrap();

    assert_eq!(rects.len(), 3);
    assert_eq!(
        rects[0].rect,
        Rect::new(frame.x + 1.0, frame.y + 2.0, 10.0, 8.0)
    );
    assert_eq!(rects[1].border_width, 0.0, "a width below nothing is none");
    assert_eq!(rects[2].border_width, 2.0);
    assert_eq!(rects[2].radii, CornerRadii::all(3.0));
}

#[test]
fn clips_nest_and_the_ones_left_open_end_with_the_drawing() {
    let window = Window::fill(
        canvas(|context| {
            context.push_clip(Rect::new(0.0, 0.0, 20.0, 20.0), CornerRadii::default());
            context.fill_rect(Rect::new(0.0, 0.0, 30.0, 30.0), black());
            context.push_clip(Rect::new(5.0, 5.0, 5.0, 5.0), CornerRadii::all(1.0));
            context.fill_rect(Rect::new(0.0, 0.0, 30.0, 30.0), black());
            context.pop_clip();
            context.fill_rect(Rect::new(1.0, 1.0, 3.0, 3.0), black());
            context.push_clip(Rect::new(0.0, 0.0, 1.0, 1.0), CornerRadii::default());
            // The last is not popped.
        })
        .frame(40.0, 30.0),
    );
    let drawn = commands(&window, 1.0);
    let [Command::Clip(outer)] = drawn.as_slice() else {
        panic!("{drawn:?}");
    };

    // The rectangle, the clip with its own, the rectangle after it, and the clip left open.
    assert_eq!(outer.children.len(), 4);
    assert!(matches!(outer.children[1], Command::Clip(ref inner) if inner.children.len() == 1));

    // With nothing to pop, popping does nothing.
    let window = Window::fill(canvas(|context| context.pop_clip()).frame(40.0, 30.0));

    assert!(commands(&window, 1.0).is_empty());
}

#[test]
fn paths_are_filled_and_stroked_from_the_corner_of_the_canvas() {
    let window = Window::fill(
        canvas(|context| {
            let mut circle = Path::new();

            circle.add_circle(Point::new(20.0, 20.0), 10.0);
            context.fill_path(&circle, black(), FillRule::NonZero);

            let mut line = Path::new();

            line.move_to(Point::new(0.0, 0.0));
            line.line_to(Point::new(30.0, 0.0));
            context.stroke_path(
                &line,
                black(),
                &StrokeStyle {
                    width: 4.0,
                    ..StrokeStyle::default()
                },
            );

            // Nothing is enclosed, and nothing is drawn.
            context.fill_path(&Path::new(), black(), FillRule::NonZero);
        })
        .frame(40.0, 30.0),
    );
    let drawn = commands(&window, 1.0);
    let frame = window.tree.frame(window.root).unwrap();

    assert_eq!(drawn.len(), 2, "{drawn:?}");

    let Command::Path(fill) = &drawn[0] else {
        panic!("{drawn:?}");
    };

    assert_eq!(fill.offset, Point::new(frame.x, frame.y));
    assert!(fill.bounds.width > 19.0 && fill.bounds.width < 21.0);
}

#[test]
fn a_drawing_that_asks_for_frames_keeps_the_window_animating() {
    let window = Window::fill(
        canvas(|context| {
            context.fill_rect(Rect::new(0.0, 0.0, 5.0, 5.0), black());
            context.request_frame();
        })
        .frame(40.0, 30.0),
    );

    assert!(window.tree.paint(window.root, 1.0).animating);

    let window = Window::fill(canvas(|_| {}).frame(40.0, 30.0));

    assert!(!window.tree.paint(window.root, 1.0).animating);
}

#[test]
fn a_drawing_that_panics_is_reported_and_leaves_nothing_of_what_it_drew() {
    begin_app_errors();

    let window = Window::fill(
        canvas(|context| {
            context.fill_rect(Rect::new(0.0, 0.0, 5.0, 5.0), black());

            panic!("drawing");
        })
        .frame(20.0, 20.0),
    );

    assert!(commands(&window, 1.0).is_empty());

    let reports: Rc<RefCell<Vec<(String, AppCode)>>> = Rc::default();
    let sink = reports.clone();

    handle_app_errors(&mut |exception, code| {
        sink.borrow_mut().push((exception.message(), code));

        ErrorAction::Resume
    });
    end_app_errors();

    assert_eq!(
        *reports.borrow(),
        [("drawing".to_owned(), AppCode::Drawing)]
    );
}

#[test]
fn the_whole_frame_of_a_canvas_is_hit() {
    let window = Window::fill(canvas(|_| {}).frame(40.0, 30.0));

    assert!(!window.path_at(5.0, 5.0).is_empty());
    assert!(GraphicsContext::time() >= 0.0);
}

#[test]
fn canvas_transforms_wrap_drawing_and_avoid_layers_for_pure_translations() {
    use elg_geometry::Transform2D;

    let window = Window::fill(
        canvas(|context| {
            context.with_transform(Transform2D::translation(5.0, 7.0), |ctx| {
                ctx.fill_rect(Rect::new(0.0, 0.0, 10.0, 10.0), black());
            });
            context.with_transform(Transform2D::skew(45.0, 0.0), |ctx| {
                ctx.fill_rect(Rect::new(0.0, 0.0, 10.0, 10.0), black());
            });
            // Singular transforms draw nothing.
            context.with_transform(Transform2D::scale(0.0, 1.0), |ctx| {
                ctx.fill_rect(Rect::new(0.0, 0.0, 10.0, 10.0), black());
            });
        })
        .frame(40.0, 30.0),
    );
    let drawn = commands(&window, 1.0);
    let frame = window.tree.frame(window.root).unwrap();

    assert_eq!(drawn.len(), 2, "{drawn:?}");

    let Command::Rect(translated) = &drawn[0] else {
        panic!("pure translation should not allocate a layer: {drawn:?}");
    };
    assert_eq!(
        translated.rect,
        Rect::new(frame.x + 5.0, frame.y + 7.0, 10.0, 10.0)
    );

    let Command::Layer(skewed) = &drawn[1] else {
        panic!("skew should emit a transformed layer: {drawn:?}");
    };
    let transform = skewed.transform.expect("layer transform");
    assert!((transform.c - 1.0).abs() < 1e-4);
    assert_eq!(transform.pivot, Point::new(frame.x, frame.y));
}
