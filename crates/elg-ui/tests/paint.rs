//! What views draw. The shape and stack numbers are those of the C++ golden display lists; the
//! effects, which no C++ test pins, are traced by hand from the C++ code.

use elg_geometry::{
    Alignment, CornerRadii, FillRule, Path, Point, ProposedSize, Rect, Size, StrokeStyle,
};
use elg_paint::{BlendMode, Color, Shadow, ShapeStyle};
use elg_reactive::{State, flush_effects};
use elg_render::display::{Clip, Command};
use elg_ui::{
    ColorScheme, ColorSchemeKey, DecorationExt, EffectsExt, EnvironmentValues, HStack, IntoShape,
    IntoView, Mount, Rectangle, Shape, ShapeExt, ThemeColor, TreeRef, VStack, View, ViewExt,
    ZStack, build_frame,
};

fn red() -> Color {
    Color::hex(0xFF3B30)
}

fn green() -> Color {
    Color::hex(0x34C759)
}

fn blue() -> Color {
    Color::hex(0x0A84FF)
}

fn style(color: Color) -> ShapeStyle {
    ShapeStyle::Color(color)
}

/// Lays the view out at the origin in `proposal` and paints it at `scale`.
fn paint_in(view: &View, proposal: ProposedSize, scale: f32) -> Vec<Command> {
    paint_with(view, proposal, scale, EnvironmentValues::new())
}

fn paint_with(
    view: &View,
    proposal: ProposedSize,
    scale: f32,
    environment: EnvironmentValues,
) -> Vec<Command> {
    let tree = TreeRef::new();
    let mounted = Mount::new(&tree, view, environment);

    tree.size_that_fits(mounted.root(), proposal);
    tree.place(mounted.root(), Point::default(), proposal);

    tree.paint(mounted.root(), scale).commands
}

fn paint(view: &View) -> Vec<Command> {
    paint_in(view, ProposedSize::unspecified(), 1.0)
}

fn rect_of(command: &Command) -> &elg_render::display::RectCommand {
    match command {
        Command::Rect(rect) => rect,
        other => panic!("not a rectangle: {other:?}"),
    }
}

#[test]
fn stacks_of_boxes_are_drawn_as_the_c_plus_plus_golden_list_has_them() {
    let boxed = |color| Rectangle.fill(color).frame(40.0, 20.0);
    let view = ZStack::new()
        .alignment(Alignment::TOP_LEADING)
        .child(
            VStack::new()
                .child(
                    HStack::new()
                        .child(boxed(red()))
                        .child(boxed(green()))
                        .child(boxed(blue())),
                )
                .child(
                    HStack::new()
                        .child(boxed(blue()))
                        .child(boxed(red()))
                        .child(boxed(green())),
                ),
        )
        .into_view();
    let window = ProposedSize {
        width: Some(200.0),
        height: Some(60.0),
    };
    let commands = paint_in(&view, window, 1.0);

    let expected = [
        (0.0, 0.0, red()),
        (48.0, 0.0, green()),
        (96.0, 0.0, blue()),
        (0.0, 28.0, blue()),
        (48.0, 28.0, red()),
        (96.0, 28.0, green()),
    ];

    assert_eq!(commands.len(), expected.len());

    for (command, (x, y, color)) in commands.iter().zip(expected) {
        let rect = rect_of(command);

        assert_eq!(rect.rect, Rect::new(x, y, 40.0, 20.0));
        assert_eq!(rect.radii, CornerRadii::default());
        assert_eq!(rect.fill, style(color));
        assert_eq!(rect.border, Color::CLEAR);
        assert_eq!(rect.border_width, 0.0);
    }
}

#[test]
fn a_filled_shape_is_one_rectangle_and_a_shape_with_a_line_is_a_border() {
    let filled = paint(&Rectangle.fill(red()).frame(40.0, 30.0));

    assert_eq!(filled.len(), 1);
    assert_eq!(rect_of(&filled[0]).rect, Rect::new(0.0, 0.0, 40.0, 30.0));

    // A line inside the edge: one rectangle with a border, not filled unless asked.
    let inside = paint(&Rectangle.stroke_border(blue(), 3.0).frame(40.0, 30.0));
    let border = rect_of(&inside[0]);

    assert_eq!(inside.len(), 1);
    assert_eq!(border.fill, style(Color::CLEAR));
    assert_eq!((border.border, border.border_width), (blue(), 3.0));
    assert_eq!(border.rect, Rect::new(0.0, 0.0, 40.0, 30.0));

    // On the edge: a border on a rectangle grown by half the width, rounder by as much.
    let centred = paint(
        &Shape::rounded_rectangle(5.0)
            .stroke(blue(), 4.0)
            .frame(40.0, 30.0),
    );
    let ring = rect_of(&centred[0]);

    assert_eq!(centred.len(), 1);
    assert_eq!(ring.rect, Rect::new(-2.0, -2.0, 44.0, 34.0));
    assert_eq!(ring.radii, CornerRadii::all(7.0));
    assert_eq!((ring.border, ring.border_width), (blue(), 4.0));

    // Filled and on the edge: the fill first, then the line.
    let both = paint(
        &Rectangle
            .fill(red())
            .into_shape()
            .stroke(blue(), 2.0)
            .frame(40.0, 30.0),
    );

    assert_eq!(both.len(), 2);
    assert_eq!(rect_of(&both[0]).fill, style(red()));
    assert_eq!(rect_of(&both[1]).border, blue());
}

#[test]
fn a_shape_with_neither_fill_nor_line_is_filled_with_the_foreground() {
    let view = Rectangle.frame(10.0, 10.0);

    let light = paint(&view);

    assert_eq!(rect_of(&light[0]).fill, style(Color::hex(0x000000)));

    let mut environment = EnvironmentValues::new();

    environment.set::<ColorSchemeKey>(ColorScheme::Dark);

    let dark = paint_with(&view, ProposedSize::unspecified(), 1.0, environment);

    assert_eq!(rect_of(&dark[0]).fill, style(Color::hex(0xFFFFFF)));

    // A theme colour is read where the shape is.
    let accent = paint(&Rectangle.fill(ThemeColor::Accent).frame(10.0, 10.0));

    assert_eq!(rect_of(&accent[0]).fill, style(Color::hex(0x0066FF)));
}

#[test]
fn a_shape_with_no_room_draws_nothing() {
    assert!(paint(&Rectangle.fill(red()).frame(0.0, 10.0)).is_empty());
    assert!(paint(&Rectangle.fill(red()).frame(10.0, 0.0)).is_empty());
}

#[test]
fn a_dashed_line_is_a_path_and_a_fill_stays_a_rectangle() {
    let dashed = Rectangle
        .fill(red())
        .into_shape()
        .stroke_styled(
            blue(),
            StrokeStyle {
                width: 2.0,
                dash: vec![4.0, 4.0],
                ..StrokeStyle::default()
            },
        )
        .frame(40.0, 30.0);
    let commands = paint(&dashed);

    assert_eq!(commands.len(), 2);
    assert_eq!(rect_of(&commands[0]).fill, style(red()));

    let Command::Path(line) = &commands[1] else {
        panic!("the line is a path");
    };

    assert_eq!(line.fill, style(blue()));
    assert_eq!(line.rule, FillRule::NonZero);
    assert_eq!(line.offset, Point::new(0.0, 0.0));
    assert!(!line.polygons.is_empty());
}

#[test]
fn a_path_shape_is_a_path_command_at_its_frame() {
    let triangle = Shape::custom(
        |r| {
            let mut path = Path::new();

            path.move_to(Point::new(r.width / 2.0, 0.0))
                .line_to(Point::new(r.width, r.height))
                .line_to(Point::new(0.0, r.height))
                .close();

            path
        },
        FillRule::EvenOdd,
    )
    .fill(green())
    .frame(30.0, 20.0);

    let view = ZStack::new()
        .alignment(Alignment::TOP_LEADING)
        .child(triangle.padding_edges(elg_geometry::Edges::LEADING, 5.0))
        .into_view();
    let commands = paint(&view);

    let Command::Path(path) = &commands[0] else {
        panic!("a path");
    };

    assert_eq!(path.fill, style(green()));
    assert_eq!(path.rule, FillRule::EvenOdd);
    assert_eq!(path.offset, Point::new(5.0, 0.0));
    assert_eq!(path.scale, 1.0);
    assert_eq!(path.bounds, Rect::new(0.0, 0.0, 30.0, 20.0));
}

#[test]
fn opacity_fades_a_single_shape_by_its_colours_and_anything_else_in_a_layer() {
    let one = paint(&Rectangle.fill(red()).frame(40.0, 30.0).opacity(0.5));

    assert_eq!(one.len(), 1);
    assert_eq!(rect_of(&one[0]).fill, style(red().with_opacity(0.5)));

    // A border fades with it.
    let bordered = paint(
        &Rectangle
            .fill(red())
            .into_shape()
            .stroke_border(blue(), 2.0)
            .frame(40.0, 30.0)
            .opacity(0.5),
    );

    assert_eq!(bordered.len(), 1);
    assert_eq!(rect_of(&bordered[0]).border, blue().with_opacity(0.5));

    // A shape with a border only is not a filled one, so it fades in a layer.
    let line_only = paint(
        &Rectangle
            .stroke_border(blue(), 2.0)
            .frame(40.0, 30.0)
            .opacity(0.5),
    );

    assert!(matches!(line_only[0], Command::Layer(_)));

    // Two shapes are a group, which fades as one.
    let two = VStack::new()
        .spacing(0.0)
        .child(Rectangle.fill(red()).frame(40.0, 10.0))
        .child(Rectangle.fill(blue()).frame(40.0, 10.0))
        .opacity(0.5);
    let commands = paint(&two);

    assert_eq!(commands.len(), 1);

    let Command::Layer(layer) = &commands[0] else {
        panic!("a layer");
    };

    assert_eq!(layer.opacity, 0.5);
    assert_eq!(layer.bounds, Rect::new(0.0, 0.0, 40.0, 20.0));
    assert_eq!(layer.children.len(), 2);
    assert_eq!(layer.blend, BlendMode::Normal);

    // Opaque is as it was, and nothing at all is nothing.
    assert_eq!(
        paint(&Rectangle.fill(red()).frame(40.0, 30.0).opacity(1.0)).len(),
        1
    );
    assert!(paint(&Rectangle.fill(red()).frame(40.0, 30.0).opacity(0.0)).is_empty());
    assert_eq!(
        rect_of(&paint(&Rectangle.fill(red()).frame(4.0, 4.0).opacity(7.0))[0]).fill,
        style(red())
    );
}

#[test]
fn a_shadow_of_a_single_shape_is_a_box_shadow_beneath_it() {
    // As the switch of the C++ golden lists has its thumb: the shadow 1 down, then the shape.
    let shadow = Shadow {
        color: Color::BLACK.with_alpha(0.25),
        radius: 3.0,
        x: 0.0,
        y: 1.0,
        spread: 0.0,
    };
    let thumb = Shape::rounded_rectangle(10.0)
        .fill(Color::WHITE)
        .frame(20.0, 20.0)
        .shadow(shadow);
    let commands = paint(&thumb);

    assert_eq!(commands.len(), 2);

    let Command::BoxShadow(box_shadow) = &commands[0] else {
        panic!("a shadow first");
    };

    assert_eq!(box_shadow.rect, Rect::new(0.0, 1.0, 20.0, 20.0));
    assert_eq!(box_shadow.radii, CornerRadii::all(10.0));
    assert_eq!(box_shadow.color, Color::BLACK.with_alpha(0.25));
    assert_eq!(box_shadow.radius, 3.0);
    assert_eq!(rect_of(&commands[1]).rect, Rect::new(0.0, 0.0, 20.0, 20.0));

    // A spread grows the shadow, and the radii with it.
    let spread = Shadow {
        spread: 2.0,
        ..shadow
    };
    let grown = paint(
        &Shape::rounded_rectangle(10.0)
            .fill(Color::WHITE)
            .frame(20.0, 20.0)
            .shadow(spread),
    );
    let Command::BoxShadow(grown) = &grown[0] else {
        panic!("a shadow");
    };

    assert_eq!(grown.rect, Rect::new(-2.0, -1.0, 24.0, 24.0));
    assert_eq!(grown.radii, CornerRadii::all(12.0));

    // An inner shadow comes after the shape, and both fade with it.
    let inner = paint(
        &Rectangle
            .fill(red())
            .frame(20.0, 20.0)
            .inner_shadow(shadow)
            .shadow(shadow)
            .opacity(0.5),
    );

    // The shadow beneath, then the shape, then the shadow inside, all at half.
    assert_eq!(inner.len(), 3);

    let Command::BoxShadow(outer) = &inner[0] else {
        panic!("a shadow first");
    };
    let Command::InnerShadow(inside) = &inner[2] else {
        panic!("a shadow inside last");
    };

    assert_eq!(outer.color, shadow.color.with_opacity(0.5));
    assert_eq!(inside.color, shadow.color.with_opacity(0.5));
    assert_eq!(rect_of(&inner[1]).fill, style(red().with_opacity(0.5)));
}

#[test]
fn a_shadow_of_several_shapes_is_a_layer_with_the_shadow_of_its_alpha() {
    let shadow = Shadow::default();
    let two = VStack::new()
        .spacing(0.0)
        .child(Rectangle.fill(red()).frame(40.0, 10.0))
        .child(Rectangle.fill(blue()).frame(40.0, 10.0))
        .shadow(shadow);
    let commands = paint(&two);

    let Command::Layer(layer) = &commands[0] else {
        panic!("a layer");
    };

    assert_eq!(layer.shadow, Some(shadow));
    assert_eq!(layer.opacity, 1.0);
    assert_eq!(layer.children.len(), 2);
}

#[test]
fn an_offset_moves_what_is_drawn_and_a_clip_goes_with_it() {
    let moved = paint(&Rectangle.fill(red()).frame(40.0, 30.0).offset(10.0, 5.0));

    assert_eq!(rect_of(&moved[0]).rect, Rect::new(10.0, 5.0, 40.0, 30.0));

    // The clip is part of what moves.
    let clipped = paint(
        &Rectangle
            .fill(red())
            .frame(40.0, 30.0)
            .corner_radius(8.0)
            .offset(10.0, 5.0),
    );

    let Command::Clip(Clip {
        rect,
        radii,
        children,
    }) = &clipped[0]
    else {
        panic!("a clip");
    };

    assert_eq!(*rect, Rect::new(10.0, 5.0, 40.0, 30.0));
    assert_eq!(*radii, CornerRadii::all(8.0));
    assert_eq!(rect_of(&children[0]).rect, Rect::new(10.0, 5.0, 40.0, 30.0));
}

#[test]
fn a_clip_to_a_rounded_shape_is_a_clip_and_to_a_path_is_a_layer_with_a_mask() {
    let rounded = paint(
        &Rectangle
            .fill(red())
            .frame(40.0, 30.0)
            .clip_shape(Shape::circle()),
    );

    let Command::Clip(clip) = &rounded[0] else {
        panic!("a clip");
    };

    // The circle that fits, centred.
    assert_eq!(clip.rect, Rect::new(5.0, 0.0, 30.0, 30.0));
    assert_eq!(clip.radii, CornerRadii::all(15.0));
    assert_eq!(clip.children.len(), 1);

    let triangle = Shape::custom(
        |r| {
            let mut path = Path::new();

            path.move_to(Point::new(r.width / 2.0, 0.0))
                .line_to(Point::new(r.width, r.height))
                .line_to(Point::new(0.0, r.height))
                .close();

            path
        },
        FillRule::NonZero,
    );
    let masked = paint(&Rectangle.fill(red()).frame(40.0, 30.0).clip_shape(triangle));

    let Command::Layer(layer) = &masked[0] else {
        panic!("a layer");
    };

    assert_eq!(layer.bounds, Rect::new(0.0, 0.0, 40.0, 30.0));
    assert_eq!(layer.mask.as_ref().map(Vec::len), Some(1));
    assert!(matches!(layer.children[0], Command::Clip(_)));
}

#[test]
fn a_background_is_drawn_first_an_overlay_last_and_a_mask_limits_what_is_between() {
    let content = Rectangle.fill(red()).frame(40.0, 30.0);

    let behind = paint(&content.clone().background(blue()));

    assert_eq!(rect_of(&behind[0]).fill, style(blue()));
    assert_eq!(rect_of(&behind[1]).fill, style(red()));
    // Sized to the content, and aligned in it.
    assert_eq!(rect_of(&behind[0]).rect, Rect::new(0.0, 0.0, 40.0, 30.0));

    let front = paint(
        &content
            .clone()
            .overlay(Rectangle.fill(blue()).frame(10.0, 10.0)),
    );

    assert_eq!(rect_of(&front[0]).fill, style(red()));
    assert_eq!(rect_of(&front[1]).rect, Rect::new(15.0, 10.0, 10.0, 10.0));

    let border = paint(&content.clone().border(blue(), 2.0));

    assert_eq!(rect_of(&border[1]).border_width, 2.0);

    let masked = paint(&content.mask(Rectangle.fill(Color::WHITE).frame(20.0, 30.0)));

    let Command::Layer(layer) = &masked[0] else {
        panic!("a layer");
    };

    assert_eq!(layer.bounds, Rect::new(0.0, 0.0, 40.0, 30.0));
    assert_eq!(layer.mask.as_ref().map(Vec::len), Some(1));
    assert_eq!(layer.children.len(), 1);
}

#[test]
fn views_are_drawn_back_to_front_by_z_index_and_then_in_order() {
    let view = ZStack::new()
        .child(Rectangle.fill(red()).frame(10.0, 10.0).z_index(1.0))
        .child(Rectangle.fill(green()).frame(10.0, 10.0))
        .child(Rectangle.fill(blue()).frame(10.0, 10.0).z_index(-1.0))
        .into_view();
    let fills: Vec<ShapeStyle> = paint(&view)
        .iter()
        .map(|c| rect_of(c).fill.clone())
        .collect();

    assert_eq!(fills, vec![style(blue()), style(green()), style(red())]);
}

#[test]
fn a_frame_is_the_root_laid_out_centred_and_painted_on_the_background() {
    let tree = TreeRef::new();
    let mounted = Mount::new(
        &tree,
        &Rectangle.fill(red()).frame(40.0, 20.0),
        EnvironmentValues::new(),
    );
    let background = Color::hex(0xF5F5F7);
    let frame = build_frame(
        &tree,
        mounted.root(),
        Size::new(200.0, 60.0),
        2.0,
        background,
    );

    assert_eq!(frame.scene.size, Size::new(200.0, 60.0));
    assert_eq!(frame.scene.scale, 2.0);
    assert_eq!(frame.scene.background, background);
    assert!(!frame.animating);
    assert_eq!(
        rect_of(&frame.scene.commands[0]).rect,
        Rect::new(80.0, 20.0, 40.0, 20.0)
    );
}

fn nothing_changed(tree: &TreeRef) -> bool {
    !tree.take_changed()
}

#[test]
fn a_change_of_what_is_drawn_says_a_frame_is_needed_and_nothing_else_does() {
    let tree = TreeRef::new();
    let color = State::new(red());
    let offset = State::new(0.0_f32);
    let view = Rectangle.fill(color).frame(10.0, 10.0).offset(offset, 0.0);
    let mounted = Mount::new(&tree, &view, EnvironmentValues::new());

    // Making elements is a change.
    assert!(tree.take_changed());
    assert!(nothing_changed(&tree));

    // Laying out and painting are not.
    tree.place(
        mounted.root(),
        Point::default(),
        ProposedSize::unspecified(),
    );
    tree.paint(mounted.root(), 1.0);

    assert!(nothing_changed(&tree));

    // A fill that follows state, and an offset, are.
    color.set(blue());
    flush_effects();

    assert!(tree.take_changed());

    offset.set(5.0);
    flush_effects();

    assert!(tree.take_changed());

    // And a fill that is set to what it was is not.
    color.set(blue());
    flush_effects();

    assert!(nothing_changed(&tree));

    // Nor is one that reads state and says the same thing again, which the bind has to notice.
    let reads = State::new(0);
    let read = |reads: &State<i32>| {
        let reads = *reads;

        move || {
            reads.get();
        }
    };
    let steady = {
        let (fill, offset, opacity) = (read(&reads), read(&reads), read(&reads));

        Rectangle
            .fill(move || {
                fill();

                ShapeStyle::Color(blue())
            })
            .frame(10.0, 10.0)
            .offset(
                move || {
                    offset();

                    3.0_f32
                },
                0.0,
            )
            .opacity(move || {
                opacity();

                0.5_f32
            })
    };
    let line = {
        let stroke = read(&reads);

        Rectangle
            .into_shape()
            .stroke(
                move || {
                    stroke();

                    blue()
                },
                2.0,
            )
            .frame(10.0, 10.0)
    };
    let kept = Mount::new(&tree, &steady, EnvironmentValues::new());
    let kept_line = Mount::new(&tree, &line, EnvironmentValues::new());

    tree.take_changed();
    reads.set(1);
    flush_effects();

    assert!(nothing_changed(&tree));

    drop(kept);
    drop(kept_line);
    tree.take_changed();

    // Taking the elements away is.
    drop(mounted);

    assert!(tree.take_changed());
}

#[test]
fn a_clip_to_a_path_with_nothing_in_it_shows_nothing_and_is_hit_nowhere() {
    let nothing = Shape::custom(|_| Path::new(), FillRule::NonZero);
    let view = Rectangle.fill(red()).frame(40.0, 30.0).clip_shape(nothing);

    assert!(paint(&view).is_empty());
}

#[test]
fn a_shadow_with_spread_keeps_sharp_corners_sharp_and_rounds_round_ones_more() {
    let shadow = Shadow {
        spread: 3.0,
        ..Shadow::default()
    };
    let sharp = paint(&Rectangle.fill(red()).frame(20.0, 20.0).shadow(shadow));

    let Command::BoxShadow(sharp) = &sharp[0] else {
        panic!("a shadow");
    };

    assert_eq!(sharp.radii, CornerRadii::default());

    let round = paint(
        &Shape::rounded_rectangle(4.0)
            .fill(red())
            .frame(20.0, 20.0)
            .shadow(shadow),
    );
    let Command::BoxShadow(round) = &round[0] else {
        panic!("a shadow");
    };

    assert_eq!(round.radii, CornerRadii::all(7.0));
}

#[test]
fn laying_out_again_and_adding_to_a_placed_tree_ask_for_a_frame() {
    let tree = TreeRef::new();
    let view = VStack::new()
        .child(Rectangle.fill(red()).frame(10.0, 10.0))
        .into_view();
    let mounted = Mount::new(&tree, &view, EnvironmentValues::new());
    let root = mounted.root();

    tree.place(root, Point::default(), ProposedSize::unspecified());
    tree.take_changed();

    assert!(nothing_changed(&tree));

    tree.invalidate_layout(tree.children(root)[0]);

    assert!(tree.take_changed());

    // Putting an element under another one that was already placed.
    let more = Mount::new(
        &tree,
        &Rectangle.fill(blue()).frame(5.0, 5.0),
        EnvironmentValues::new(),
    );

    tree.take_changed();
    tree.attach(root, more.root());

    assert!(tree.take_changed());
}

#[test]
fn a_removal_that_waited_for_a_dispatch_asks_for_a_frame_when_it_happens() {
    let tree = TreeRef::new();
    let mounted = Mount::new(
        &tree,
        &Rectangle.fill(red()).frame(10.0, 10.0),
        EnvironmentValues::new(),
    );

    tree.take_changed();

    let guard = tree.begin_dispatch();

    drop(mounted);

    // Nothing has gone yet, and nothing is shown differently.
    assert!(nothing_changed(&tree));

    drop(guard);

    assert!(tree.take_changed());
}

#[test]
fn a_mask_that_draws_nothing_masks_everything_away_and_still_draws_the_content_in_a_layer() {
    let view = Rectangle
        .fill(red())
        .frame(40.0, 30.0)
        .mask(Rectangle.fill(Color::WHITE).frame(0.0, 0.0));
    let commands = paint(&view);

    let Command::Layer(layer) = &commands[0] else {
        panic!("a layer");
    };

    assert_eq!(layer.mask.as_ref().map(Vec::len), Some(0));
    assert_eq!(layer.children.len(), 1);
}

#[test]
fn a_list_keeps_the_earliest_time_a_frame_was_asked_for() {
    let mut list = elg_ui::DisplayList::new(1.0);

    assert_eq!(list.wake_at, None);

    list.wake_at(5.0);
    list.wake_at(3.0);
    list.wake_at(4.0);

    assert_eq!(list.wake_at, Some(3.0));
}

#[test]
fn a_path_clip_keeps_its_mask_while_its_size_and_the_scale_stay_and_makes_it_again_when_the_scale_changes()
 {
    let triangle = Shape::custom(
        |r| {
            let mut path = Path::new();

            path.move_to(Point::new(r.width / 2.0, 0.0))
                .line_to(Point::new(r.width, r.height))
                .line_to(Point::new(0.0, r.height))
                .close();

            path
        },
        FillRule::NonZero,
    );
    let view = Rectangle.fill(red()).frame(40.0, 30.0).clip_shape(triangle);
    let tree = TreeRef::new();
    let mounted = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize::unspecified();

    tree.size_that_fits(mounted.root(), proposal);
    tree.place(mounted.root(), Point::default(), proposal);

    let polygons = |scale: f32| {
        let commands = tree.paint(mounted.root(), scale).commands;
        let Command::Layer(layer) = &commands[0] else {
            panic!("a layer");
        };
        let Some([Command::Path(mask)]) = layer.mask.as_deref() else {
            panic!("a path mask");
        };

        mask.polygons.clone()
    };

    let first = polygons(1.0);

    assert!(
        std::sync::Arc::ptr_eq(&first, &polygons(1.0)),
        "same frame, same mask"
    );
    assert!(
        !std::sync::Arc::ptr_eq(&first, &polygons(2.0)),
        "another scale, another mask"
    );
}
