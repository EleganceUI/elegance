//! Frames and aspect ratios. No C++ test pins the numbers of the ratios; these follow from the formulas of the C++
//! code, worked by hand in the comments.

mod common;

use common::{Window, square};
use elg_core::{Error, ErrorKind};
use elg_geometry::{Alignment, Point, ProposedSize, Rect, Size};
use elg_reactive::State;
use elg_ui::{
    ContentMode, ElementId, ElementKind, EnvironmentValues, Layout, LayoutExt, Length,
    LowerContext, Mount, Rectangle, ScrollView, TreeRef, VStack, View, ViewNode,
};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

const INFINITY: f32 = f32::INFINITY;

fn mount(tree: &TreeRef, view: &View) -> Mount {
    Mount::new(tree, view, EnvironmentValues::new())
}

fn offer(width: Option<f32>, height: Option<f32>) -> ProposedSize {
    ProposedSize { width, height }
}

fn both(width: f32, height: f32) -> ProposedSize {
    offer(Some(width), Some(height))
}

fn size_of(view: &View, proposal: ProposedSize) -> Size {
    let tree = TreeRef::new();
    let mounted = mount(&tree, view);

    tree.size_that_fits(mounted.root(), proposal)
}

/// A view of a fixed ideal size that notes every offer it is given.
struct Recorder {
    ideal: Size,
    seen: Rc<RefCell<Vec<ProposedSize>>>,
}

struct RecorderElement {
    ideal: Size,
    seen: Rc<RefCell<Vec<ProposedSize>>>,
}

impl ElementKind for RecorderElement {
    fn name(&self) -> &'static str {
        "Recorder"
    }

    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        self.seen.borrow_mut().push(proposal);

        self.ideal
    }
}

impl ViewNode for Recorder {
    fn lower(&self, context: &LowerContext) -> ElementId {
        context.tree().insert(RecorderElement {
            ideal: self.ideal,
            seen: self.seen.clone(),
        })
    }
}

fn recorder(width: f32, height: f32) -> (View, Rc<RefCell<Vec<ProposedSize>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let view = View::new(Recorder {
        ideal: Size::new(width, height),
        seen: seen.clone(),
    });

    (view, seen)
}

/// The width of `view` where `offered` is offered, and what its content was offered last.
fn width_in(
    view: &View,
    seen: &Rc<RefCell<Vec<ProposedSize>>>,
    offered: Option<f32>,
) -> (f32, Option<f32>) {
    let width = size_of(view, offer(offered, Some(50.0))).width;

    (width, seen.borrow().last().expect("it was asked").width)
}

#[test]
fn a_frame_without_lengths_is_as_large_as_its_content() {
    let (content, seen) = recorder(70.0, 20.0);
    let view = content.frame_with(|o| o);

    assert_eq!(width_in(&view, &seen, Some(100.0)), (70.0, Some(100.0)));
    assert_eq!(width_in(&view, &seen, Some(50.0)), (70.0, Some(50.0)));
    assert_eq!(width_in(&view, &seen, None), (70.0, None));
}

#[test]
fn a_length_in_points_is_the_one_of_the_frame_and_what_its_content_is_offered() {
    let (content, seen) = recorder(70.0, 20.0);
    let view = content.frame(40, 30.0);

    assert_eq!(size_of(&view, both(100.0, 100.0)), Size::new(40.0, 30.0));
    assert_eq!(seen.borrow().last(), Some(&both(40.0, 30.0)));
    assert_eq!(
        size_of(&view, ProposedSize::unspecified()),
        Size::new(40.0, 30.0)
    );

    // Less than nothing is nothing, and what is no number is no length.
    let (content, seen) = recorder(70.0, 20.0);
    let view = content.frame(f32::NAN, -5.0);

    assert_eq!(size_of(&view, both(100.0, 100.0)), Size::new(70.0, 0.0));
    assert_eq!(seen.borrow().last(), Some(&both(100.0, 0.0)));
}

#[test]
fn a_frame_that_fills_has_what_is_offered_up_to_its_limit() {
    let (content, seen) = recorder(10.0, 10.0);
    let filling = content.frame_with(|o| o.width(Length::Fill));

    assert_eq!(width_in(&filling, &seen, Some(100.0)), (100.0, Some(100.0)));
    assert_eq!(width_in(&filling, &seen, Some(5.0)), (5.0, Some(5.0)));
    assert_eq!(width_in(&filling, &seen, None), (10.0, None));
    assert_eq!(width_in(&filling, &seen, Some(INFINITY)).0, INFINITY);

    let (content, seen) = recorder(10.0, 10.0);
    let limited = content.frame_with(|o| o.width(Length::Fill).min_width(20).max_width(60));

    assert_eq!(width_in(&limited, &seen, Some(100.0)), (60.0, Some(60.0)));
    assert_eq!(width_in(&limited, &seen, Some(40.0)), (40.0, Some(40.0)));
    assert_eq!(width_in(&limited, &seen, Some(5.0)), (20.0, Some(20.0)));
    assert_eq!(width_in(&limited, &seen, None), (20.0, Some(20.0)));
}

#[test]
fn limits_alone_do_not_fill() {
    let (content, seen) = recorder(30.0, 10.0);
    let limited = content.frame_with(|o| o.min_width(20).max_width(60));

    // The content is offered no more than it can have, and has what it takes of that.
    assert_eq!(width_in(&limited, &seen, Some(100.0)), (30.0, Some(60.0)));
    assert_eq!(width_in(&limited, &seen, Some(5.0)), (30.0, Some(20.0)));
    assert_eq!(width_in(&limited, &seen, None), (30.0, None));

    let (content, seen) = recorder(10.0, 10.0);
    let at_least = content.frame_with(|o| o.min_width(20));

    assert_eq!(width_in(&at_least, &seen, Some(100.0)), (20.0, Some(100.0)));
    assert_eq!(width_in(&at_least, &seen, None), (20.0, Some(20.0)));

    // Content that is too long is not longer than the limit, and is told so where nothing is offered.
    let (content, seen) = recorder(90.0, 10.0);
    let at_most = content.frame_with(|o| o.max_width(60));

    assert_eq!(width_in(&at_most, &seen, Some(100.0)), (60.0, Some(60.0)));
    assert_eq!(width_in(&at_most, &seen, None), (60.0, Some(60.0)));

    // Of two limits that cannot both be kept it is the least length.
    let (content, _) = recorder(90.0, 10.0);
    let crossed = content.frame_with(|o| o.min_width(80).max_width(20));

    assert_eq!(size_of(&crossed, both(50.0, 50.0)).width, 80.0);
}

#[test]
fn limits_are_kept_by_a_length_in_points() {
    let wide = Rectangle.frame_with(|o| o.width(500).max_width(200));
    let narrow = Rectangle.frame_with(|o| o.width(50).min_width(80));

    assert_eq!(size_of(&wide, both(1000.0, 10.0)).width, 200.0);
    assert_eq!(size_of(&narrow, both(1000.0, 10.0)).width, 80.0);
}

#[test]
fn a_frame_that_hugs_is_as_long_as_its_content_would_like_and_no_longer_than_there_is_room() {
    let (content, seen) = recorder(70.0, 10.0);
    let hugging = content.frame_with(|o| o.width(Length::Hug));

    assert_eq!(width_in(&hugging, &seen, Some(100.0)), (70.0, None));
    assert_eq!(width_in(&hugging, &seen, Some(50.0)), (50.0, Some(50.0)));
    assert_eq!(width_in(&hugging, &seen, None), (70.0, None));

    let limited = |ideal: f32| {
        let (content, seen) = recorder(ideal, 10.0);

        (
            content.frame_with(|o| o.width(Length::Hug).min_width(40).max_width(60)),
            seen,
        )
    };
    let (long, seen) = limited(70.0);

    assert_eq!(width_in(&long, &seen, Some(100.0)), (60.0, Some(60.0)));
    assert_eq!(width_in(&long, &seen, None), (60.0, Some(60.0)));

    let (short, seen) = limited(10.0);

    assert_eq!(width_in(&short, &seen, Some(100.0)), (40.0, Some(40.0)));

    // What fills whatever it is offered does not when it is hugged: a rectangle would like 10 by 10.
    let square = Rectangle.frame(Length::Hug, Length::Hug);

    assert_eq!(size_of(&square, both(100.0, 90.0)), Size::new(10.0, 10.0));
}

#[test]
fn a_list_that_hugs_is_as_high_as_its_rows_until_it_scrolls() {
    let list = |rows: usize| {
        let rows = VStack::new()
            .spacing(0.0)
            .children((0..rows).map(|_| Rectangle.frame(50.0, 20.0)));

        ScrollView::new(rows).frame_with(|o| o.height(Length::Hug).max_height(100))
    };

    assert_eq!(size_of(&list(3), both(50.0, 400.0)).height, 60.0);
    assert_eq!(size_of(&list(9), both(50.0, 400.0)).height, 100.0);
    assert_eq!(size_of(&list(9), both(50.0, 70.0)).height, 70.0);
    assert_eq!(size_of(&list(9), offer(Some(50.0), None)).height, 100.0);
}

#[test]
fn an_ideal_length_is_that_of_the_content_whatever_is_offered() {
    let (content, seen) = recorder(70.0, 10.0);
    let ideal = content.frame_with(|o| o.width(Length::Ideal));

    assert_eq!(width_in(&ideal, &seen, Some(100.0)), (70.0, None));
    assert_eq!(width_in(&ideal, &seen, Some(50.0)), (70.0, None));

    // On one axis it leaves the other as it is.
    let wide = Rectangle.frame_with(|o| o.width(Length::Ideal));

    assert_eq!(size_of(&wide, both(100.0, 90.0)), Size::new(10.0, 90.0));

    // The width decides how high the content would like to be.
    let (content, seen) = recorder(70.0, 10.0);
    let limited = content.frame_with(|o| {
        o.width(Length::Ideal)
            .max_width(40)
            .height(Length::Ideal)
            .max_height(8)
    });

    assert_eq!(size_of(&limited, both(100.0, 100.0)), Size::new(40.0, 8.0));
    assert_eq!(seen.borrow().last(), Some(&both(40.0, 8.0)));
    assert!(seen.borrow().contains(&offer(Some(40.0), None)));
}

#[test]
fn an_ideal_length_that_is_given_takes_the_place_of_the_contents() {
    let (content, seen) = recorder(70.0, 10.0);
    let view = content.frame_with(|o| o.ideal_width(30));

    // Offered something it is the content that decides.
    assert_eq!(width_in(&view, &seen, None), (30.0, Some(30.0)));
    assert_eq!(width_in(&view, &seen, Some(50.0)), (70.0, Some(50.0)));

    let of = |length: Length| Rectangle.frame_with(|o| o.width(length).ideal_width(30));

    assert_eq!(size_of(&of(Length::Ideal), both(20.0, 9.0)).width, 30.0);
    assert_eq!(size_of(&of(Length::Hug), both(20.0, 9.0)).width, 20.0);
    assert_eq!(size_of(&of(Length::Hug), both(50.0, 9.0)).width, 30.0);
    assert_eq!(size_of(&of(Length::Fill), both(50.0, 9.0)).width, 50.0);
    assert_eq!(size_of(&of(Length::Fill), offer(None, None)).width, 30.0);
}

#[test]
fn a_fraction_is_a_part_of_what_is_offered() {
    let (content, seen) = recorder(70.0, 10.0);
    let half = content.frame_with(|o| o.width(Length::Fraction(0.5)).max_width(80));

    assert_eq!(width_in(&half, &seen, Some(100.0)), (50.0, Some(50.0)));
    assert_eq!(width_in(&half, &seen, Some(400.0)), (80.0, Some(80.0)));

    // A part of nothing in particular is as long as the content.
    let (content, _) = recorder(70.0, 10.0);
    let half = content.frame_with(|o| o.width(Length::Fraction(0.5)));

    assert_eq!(size_of(&half, ProposedSize::unspecified()).width, 70.0);
}

#[test]
fn a_frame_aligns_its_content() {
    let tree = TreeRef::new();
    let view = Rectangle.frame(20.0, 20.0).frame_with(|o| {
        o.width(Length::Fill)
            .height(Length::Fill)
            .alignment(Alignment::BOTTOM_TRAILING)
    });
    let mounted = mount(&tree, &view);
    let root = mounted.root();

    tree.place(root, Point::default(), both(100.0, 80.0));

    let content = tree.children(root)[0];

    assert_eq!(tree.frame(root), Some(Rect::new(0.0, 0.0, 100.0, 80.0)));
    assert_eq!(tree.frame(content), Some(Rect::new(80.0, 60.0, 20.0, 20.0)));
}

#[test]
fn a_frame_follows_the_state_of_each_of_its_lengths() {
    let (width, most) = (State::new(Length::Fill), State::new(60.0_f32));
    let high = State::new(20.0_f32);
    let mut window = Window::sized(
        square().frame_with(|o| o.width(width).max_width(most).height(high)),
        100.0,
        100.0,
    );
    let mut size = || {
        window.frame();
        window.relayout();

        window.tree.frame(window.root).expect("placed").size()
    };

    assert_eq!(size(), Size::new(60.0, 20.0));

    most.set(80.0);
    assert_eq!(size(), Size::new(80.0, 20.0));

    width.set(Length::Hug);
    assert_eq!(size(), Size::new(10.0, 20.0));

    width.set(Length::Points(30.0));
    high.set(40.0);
    assert_eq!(size(), Size::new(30.0, 40.0));

    width.set(Length::Fraction(0.25));
    assert_eq!(size(), Size::new(25.0, 40.0));
}

#[test]
fn an_aspect_ratio_sizes_the_content_to_fit_or_to_cover() {
    let fit = Rectangle.aspect_ratio(2.0, ContentMode::Fit);
    let fill = Rectangle.aspect_ratio(2.0, ContentMode::Fill);

    // In 100 by 100: fit is 100 wide (the smaller of 100 and 100 * 2), and fill 200.
    assert_eq!(size_of(&fit, both(100.0, 100.0)), Size::new(100.0, 50.0));
    assert_eq!(size_of(&fill, both(100.0, 100.0)), Size::new(200.0, 100.0));

    // In a wide strip fit is limited by the height.
    assert_eq!(size_of(&fit, both(400.0, 50.0)), Size::new(100.0, 50.0));

    // With one side offered the other follows from the ratio.
    assert_eq!(
        size_of(&fit, offer(Some(100.0), None)),
        Size::new(100.0, 50.0)
    );
    assert_eq!(
        size_of(&fit, offer(None, Some(100.0))),
        Size::new(200.0, 100.0)
    );

    // An unbounded side is no side: the height decides.
    assert_eq!(
        size_of(&fit, offer(Some(INFINITY), Some(40.0))),
        Size::new(80.0, 40.0)
    );

    // With nothing to fit into the content's ideal width is kept: 10 wide and 5 high.
    assert_eq!(
        size_of(&fit, ProposedSize::unspecified()),
        Size::new(10.0, 5.0)
    );
    assert_eq!(
        size_of(&fit, ProposedSize::infinite()),
        Size::new(10.0, 5.0)
    );
}

#[test]
fn an_aspect_ratio_without_a_ratio_keeps_that_of_the_contents_ideal_size() {
    // A 40 by 20 content is 2 to 1, so in 100 by 100 it is offered 100 by 50.
    let (content, seen) = recorder(40.0, 20.0);
    let view = content.aspect_ratio_with(|o| o.mode(ContentMode::Fit));

    size_of(&view, both(100.0, 100.0));

    assert_eq!(seen.borrow().last(), Some(&both(100.0, 50.0)));

    // A square one is offered the smaller side.
    let square = Rectangle.aspect_ratio_with(|o| o.mode(ContentMode::Fit));

    assert_eq!(size_of(&square, both(100.0, 50.0)), Size::new(50.0, 50.0));

    // A content with no width has no shape to keep, and the offer goes on as it is.
    let (flat, seen) = recorder(0.0, 10.0);
    let kept = flat.aspect_ratio_with(|o| o.mode(ContentMode::Fit));

    size_of(&kept, both(100.0, 50.0));

    assert_eq!(seen.borrow().last(), Some(&both(100.0, 50.0)));
}

#[test]
fn an_aspect_ratio_places_the_content_at_its_origin_with_the_offer_at_the_ratio() {
    let tree = TreeRef::new();
    let view = Rectangle.aspect_ratio(2.0, ContentMode::Fit);
    let mounted = mount(&tree, &view);
    let root = mounted.root();

    tree.place(root, Point::new(5.0, 6.0), both(100.0, 100.0));

    let content = tree.children(root)[0];

    assert_eq!(tree.frame(root), Some(Rect::new(5.0, 6.0, 100.0, 50.0)));
    assert_eq!(tree.frame(content), Some(Rect::new(5.0, 6.0, 100.0, 50.0)));
}

#[test]
fn an_aspect_ratio_that_is_not_positive_and_finite_is_refused() {
    for ratio in [0.0, -1.0, f32::NAN, INFINITY] {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            Rectangle.aspect_ratio(ratio, ContentMode::Fit)
        }));

        let Err(payload) = outcome else {
            panic!("{ratio} was accepted");
        };
        let error = payload.downcast_ref::<Error>().expect("a usage error");

        assert_eq!(error.kind(), ErrorKind::Usage);
    }
}

#[test]
fn a_frame_makes_a_length_of_whatever_it_is_offered_and_its_content_says() {
    let sizes = |view: &View, width: f32| size_of(view, both(width, 10.0)).width;

    // Less than nothing is nothing, and not a number is no offer.
    for length in [Length::Fill, Length::Hug] {
        let (content, _) = recorder(30.0, 10.0);
        let view = content.frame_with(|o| o.width(length));

        assert_eq!(sizes(&view, -20.0), 0.0, "{length:?}");
        assert_eq!(sizes(&view, -INFINITY), 0.0, "{length:?}");
        assert_eq!(sizes(&view, f32::NAN), 30.0, "{length:?}");
    }

    let (content, seen) = recorder(30.0, 10.0);

    sizes(&content.frame_with(|o| o.min_height(5.0)), -INFINITY);
    assert_eq!(seen.borrow()[0].width, Some(0.0));

    // The same goes for what the content says.
    for odd in [f32::NAN, -INFINITY, -5.0] {
        let (content, _) = recorder(odd, 10.0);

        assert_eq!(sizes(&content.frame_with(|o| o.height(10.0)), 50.0), 0.0);
    }

    // Many times what there is has an end, and all of what has none does not.
    let part = |part: f32, width: f32| {
        let (content, _) = recorder(30.0, 10.0);

        sizes(
            &content.frame_with(|o| o.width(Length::Fraction(part))),
            width,
        )
    };

    assert!(part(f32::MAX, 100.0).is_finite());
    assert_eq!(part(0.5, INFINITY), INFINITY);
    assert_eq!(part(0.0, INFINITY), 0.0);
}
