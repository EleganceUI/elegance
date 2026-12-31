//! A leading-dot value is a value of the type the parameter wants, for the modifiers and builder methods
//! that take an enum or a flag set: `.padding_edges(.horizontal, 8)`, `.overlay_aligned(.., .top_leading)`.

use eleganceui::prelude::*;
use elg_geometry::{Point, ProposedSize};
use elg_ui::{EnvironmentValues, Mount, TreeRef};

fn size_of(view: View) -> (f32, f32) {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(200.0),
        height: Some(300.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let frame = tree.frame(mount.root()).expect("it is placed");

    (frame.width, frame.height)
}

#[test]
fn edges_of_a_padding_are_a_dot_value() {
    let horizontal = elg! { Rectangle().frame(10, 10).padding_edges(.horizontal, 8) };
    let top = elg! { Rectangle().frame(10, 10).padding_edges(.top, 5) };
    let all = elg! { Rectangle().frame(10, 10).padding_edges(.all, 1) };

    assert_eq!(size_of(horizontal.into_view()), (26.0, 10.0));
    assert_eq!(size_of(top.into_view()), (10.0, 15.0));
    assert_eq!(size_of(all.into_view()), (12.0, 12.0));
}

#[test]
fn alignments_of_an_overlay_and_a_frame_are_dot_values() {
    let overlay = elg! { Rectangle().frame(40, 20).overlay_aligned(Text("x"), .top_leading) };
    let framed = elg! { Rectangle().frame(10, 10).frame(width: 50, height: 50, alignment: .bottom_trailing) };

    assert_eq!(size_of(overlay.into_view()), (40.0, 20.0));
    assert_eq!(size_of(framed.into_view()), (50.0, 50.0));
}

#[test]
fn the_content_mode_of_an_aspect_ratio_is_a_dot_value() {
    let fit = elg! { Rectangle().aspect_ratio(2.0, .fit) };
    let fill = elg! { Rectangle().aspect_ratio(2.0, .fill) };

    // Fit stays inside the 200 by 300 that is offered, fill covers it.
    assert_eq!(size_of(fit.into_view()), (200.0, 100.0));
    assert_eq!(size_of(fill.into_view()), (600.0, 300.0));
}

#[test]
fn transitions_and_animations_are_dot_values() {
    let watched = State::new(1);
    let view = elg! {
        Rectangle()
            .frame(10, 10)
            .transition(.opacity)
            .animation(.ease_in_out, watched)
    };

    assert_eq!(size_of(view.into_view()), (10.0, 10.0));

    // One of your own is said in place.
    let own = elg! {
        VStack {
            Rectangle()
                .frame(10, 10)
                .transition(opacity: 0, scale: 0.8, rotation: -8, anchor: .top_leading)
            Rectangle().frame(10, 10).transition(slide_to: .bottom, z_index: 1)
            Rectangle().frame(10, 10).transition(.page_slide)
        }
        .spacing(0)
    };

    assert_eq!(size_of(own.into_view()), (10.0, 30.0));
}

#[test]
fn the_axes_of_a_scroll_view_are_a_dot_value() {
    let across = elg! {
        ScrollView {
            Rectangle().aspect_ratio(1.0, .fit)
        }
        .axes(.horizontal)
    };
    let along = elg! {
        ScrollView {
            Rectangle().aspect_ratio(1.0, .fit)
        }
        .axes(.vertical)
    };

    // A square that fits is as wide as the width that is offered where the view scrolls along, and as tall
    // as the height where it scrolls across, which is not what it is offered in the other axis.
    assert_eq!(content_width_of(along.into_view()), 200.0);
    assert_eq!(content_width_of(across.into_view()), 300.0);
}

#[test]
fn the_fit_of_a_scroll_view_is_a_dot_value() {
    let open = State::new(false);
    let floats = elg! {
        Text("teh")
            .popover(open, || Text("the").into_view(), dismiss: .never)
            .menu(open, || Text("the").into_view(), dismiss: .never)
    };
    let level = State::new(0.5);
    let levels = elg! { Slider(level, axis: .vertical) };
    let lines = elg! {
        VStack(spacing: 20, separators: Separator().inset(8)) {
            HStack(separators: Separator()) { Text("a") Text("b") }
            LazyVStack(separators: Text("·")) {
                ForEach(vec![1, 2], id: |item| *item) { item in
                    Text(item.to_string())
                }
            }
        }
    };

    assert!(
        !levels.into_view().is_empty()
            && !floats.into_view().is_empty()
            && !lines.into_view().is_empty()
    );

    let struck = elg! {
        Text("teh")
            .underline(true, color: .danger, style: StrokeStyle::dotted(1.0, 2.0))
            .strikethrough(true, color: .accent)
    };
    let views = elg! {
        VStack { Text("teh") }.underline(true, color: .danger, style: StrokeStyle::solid(2.0))
    };

    assert!(!struck.into_view().is_empty() && !views.is_empty());

    let log = elg! {
        ScrollView(anchor: .bottom, indicators: .always) { Rectangle().frame(10, 400) }
    };

    assert_eq!(size_of(log.into_view()), (200.0, 300.0));

    let ideal = elg! { ScrollView(fit: .ideal) { Rectangle().frame(10, 40) } };
    let fill = elg! { ScrollView(fit: .fill) { Rectangle().frame(10, 40) } };
    let hug = elg! { ScrollView(fit: .hug) { Rectangle().frame(10, 40) } };

    // Only a view that hugs is no longer than its content.
    assert_eq!(size_of(ideal.into_view()), (200.0, 300.0));
    assert_eq!(size_of(fill.into_view()), (200.0, 300.0));
    assert_eq!(size_of(hug.into_view()), (200.0, 40.0));
}

#[test]
fn image_interpolation_rendering_mode_and_focal_content_mode_use_dot_values() {
    let view = elg! {
        Image(Vec::<u8>::new())
            .interpolation(.nearest)
            .rendering_mode(.template)
            .content_mode(.fill, anchor: .top)
            .crop(Rect::new(0.0, 0.0, 0.5, 0.5))
    };

    assert_eq!(size_of(view.into_view()), (200.0, 300.0));

    let linear_original = elg! {
        Image(Vec::<u8>::new())
            .interpolation(.linear)
            .rendering_mode(.original)
            .content_mode(.fit)
            .content_position(.bottom_trailing)
    };

    assert_eq!(size_of(linear_original.into_view()), (200.0, 300.0));
}

fn content_width_of(view: View) -> f32 {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(200.0),
        height: Some(300.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let mut widest = 0.0_f32;
    let mut stack = vec![mount.root()];

    while let Some(id) = stack.pop() {
        widest = widest.max(tree.frame(id).map_or(0.0, |frame| frame.width));
        stack.extend(tree.children(id));
    }

    widest
}
