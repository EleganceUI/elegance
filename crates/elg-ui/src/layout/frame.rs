//! The frame of a view: how long it is on each axis, within which limits, and where the view sits in it.

use crate::environment::EnvironmentValues;
use crate::environment::prop::{IntoProp, Prop};
use crate::ext::LayoutExt;
use crate::graphics::paint::DisplayList;
use crate::layout::modifiers::LayoutChild;
use crate::layout::{Layout, aligned_position, aligned_position_in};
use crate::scroll::{ScrollInfo, ScrollInfoKey};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::update::update_only_child;
use crate::view::{LowerContext, View, ViewNode};
use elg_geometry::{Alignment, Axis, Point, ProposedSize, Rect, Size};
use elg_reactive::{Binding, untrack};
use std::rc::Rc;

/// How long something is on one axis: a number of points, or what it goes by. Where one is taken, a number of any
/// type is one, and so is state that holds a number: `.frame(width: 240, height: .fill)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    /// That many points.
    Points(f32),
    /// All that is offered, and the length of the content where nothing is.
    Fill,
    /// The length that the content would like, and no more than is offered.
    Hug,
    /// The length that the content would like, also where that is more than is offered.
    Ideal,
    /// That part of what is offered, `0.5` being half of it. Along an axis that scrolls, where nothing is offered, it is
    /// a part of what shows of the scroll view.
    Fraction(f32),
}

impl<N: crate::Number> From<N> for Length {
    fn from(points: N) -> Self {
        Self::Points(points.to_f32())
    }
}

/// How long a view is on each axis, and where it sits in its frame. An axis without a length has that of the view, which
/// is offered what the frame is. The least and the largest length are limits and nothing else: a view that is to
/// have all the room up to 600 points is `.frame(width: .fill, max_width: 600)`.
///
/// Lengths accept numbers, state and closures.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrameOptions {
    pub width: Option<Prop<Length>>,
    pub min_width: Option<Prop<f32>>,
    pub ideal_width: Option<Prop<f32>>,
    pub max_width: Option<Prop<f32>>,
    pub height: Option<Prop<Length>>,
    pub min_height: Option<Prop<f32>>,
    pub ideal_height: Option<Prop<f32>>,
    pub max_height: Option<Prop<f32>>,
    pub alignment: Alignment,
}

#[crate::dot_helpers]
impl FrameOptions {
    /// This wide: a number, `.fill`, `.hug`, `.ideal` or `.fraction(0.5)`.
    pub fn width(mut self, width: impl IntoProp<Length>) -> Self {
        self.width = Some(width.into_prop());

        self
    }

    /// At least this wide.
    pub fn min_width(mut self, width: impl IntoProp<f32>) -> Self {
        self.min_width = Some(width.into_prop());

        self
    }

    /// The width that the view would like, in the place of its own: what it has where nothing is offered.
    pub fn ideal_width(mut self, width: impl IntoProp<f32>) -> Self {
        self.ideal_width = Some(width.into_prop());

        self
    }

    /// At most this wide.
    pub fn max_width(mut self, width: impl IntoProp<f32>) -> Self {
        self.max_width = Some(width.into_prop());

        self
    }

    /// This high: a number, `.fill`, `.hug`, `.ideal` or `.fraction(0.5)`.
    pub fn height(mut self, height: impl IntoProp<Length>) -> Self {
        self.height = Some(height.into_prop());

        self
    }

    /// At least this high.
    pub fn min_height(mut self, height: impl IntoProp<f32>) -> Self {
        self.min_height = Some(height.into_prop());

        self
    }

    /// The height that the view would like, in the place of its own: what it has where nothing is offered.
    pub fn ideal_height(mut self, height: impl IntoProp<f32>) -> Self {
        self.ideal_height = Some(height.into_prop());

        self
    }

    /// At most this high.
    pub fn max_height(mut self, height: impl IntoProp<f32>) -> Self {
        self.max_height = Some(height.into_prop());

        self
    }

    /// Where the view sits in a frame that is not its size.
    pub fn alignment(mut self, alignment: impl Into<Alignment>) -> Self {
        self.alignment = alignment.into();

        self
    }
}

/// Gives the options of a panel, which hold a [`FrameOptions`] as `frame`, the lengths of it for what the panel shows.
macro_rules! framed_content {
    ($options:ty) => {
        #[crate::dot_helpers]
        impl $options {
            /// How wide what it shows is, as in [`frame`](crate::LayoutExt::frame). What the style puts around that
            /// comes on top, for this and the others.
            pub fn width(mut self, width: impl IntoProp<crate::Length>) -> Self {
                self.frame = self.frame.width(width);

                self
            }

            /// What it shows is at least this wide.
            pub fn min_width(mut self, width: impl IntoProp<f32>) -> Self {
                self.frame = self.frame.min_width(width);

                self
            }

            /// What it shows is at most this wide.
            pub fn max_width(mut self, width: impl IntoProp<f32>) -> Self {
                self.frame = self.frame.max_width(width);

                self
            }

            /// How high what it shows is, as in [`frame`](crate::LayoutExt::frame).
            pub fn height(mut self, height: impl IntoProp<crate::Length>) -> Self {
                self.frame = self.frame.height(height);

                self
            }

            /// What it shows is at least this high.
            pub fn min_height(mut self, height: impl IntoProp<f32>) -> Self {
                self.frame = self.frame.min_height(height);

                self
            }

            /// What it shows is at most this high.
            pub fn max_height(mut self, height: impl IntoProp<f32>) -> Self {
                self.frame = self.frame.max_height(height);

                self
            }
        }
    };
}

pub(crate) use framed_content;

impl FrameOptions {
    /// `view` in this frame, or as it is where that says nothing.
    pub(crate) fn around(&self, view: View) -> View {
        if *self == Self::default() {
            return view;
        }

        view.frame_with(|_| self.clone())
    }

    fn limits(&self) -> [&Option<Prop<f32>>; 6] {
        [
            &self.min_width,
            &self.ideal_width,
            &self.max_width,
            &self.min_height,
            &self.ideal_height,
            &self.max_height,
        ]
    }

    fn lengths(&self) -> [&Option<Prop<Length>>; 2] {
        [&self.width, &self.height]
    }

    fn any(&self, length: fn(&Prop<Length>) -> bool, limit: fn(&Prop<f32>) -> bool) -> bool {
        self.lengths().into_iter().flatten().any(length)
            || self.limits().into_iter().flatten().any(limit)
    }

    fn read(&self, environment: &EnvironmentValues) -> Lengths {
        let length = |prop: &Option<Prop<Length>>| prop.as_ref().map(|prop| prop.get(environment));
        let limit = |prop: &Option<Prop<f32>>| prop.as_ref().map(|prop| prop.get(environment));

        Lengths {
            width: AxisLengths::new(
                length(&self.width),
                limit(&self.min_width),
                limit(&self.ideal_width),
                limit(&self.max_width),
            ),
            height: AxisLengths::new(
                length(&self.height),
                limit(&self.min_height),
                limit(&self.ideal_height),
                limit(&self.max_height),
            ),
            alignment: self.alignment,
        }
    }

    /// All of it as one prop, so that a frame is one binding however much of it follows state.
    fn as_prop(&self) -> Prop<Lengths> {
        if self.any(Prop::is_reactive, Prop::is_reactive) {
            let options = self.clone();

            return Prop::from_environment(move |environment| options.read(environment));
        }

        Prop::Value(self.read(&EnvironmentValues::new()))
    }

    fn needs_environment(&self) -> bool {
        self.any(Prop::needs_environment, Prop::needs_environment)
    }
}

fn finite(length: f32) -> Option<f32> {
    length.is_finite().then(|| length.max(0.0))
}

/// The lengths of one axis, none of them negative or not a number.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct AxisLengths {
    length: Option<Length>,
    min: Option<f32>,
    ideal: Option<f32>,
    max: Option<f32>,
}

impl AxisLengths {
    fn new(length: Option<Length>, min: Option<f32>, ideal: Option<f32>, max: Option<f32>) -> Self {
        let length = length.and_then(|length| match length {
            Length::Points(points) => finite(points).map(Length::Points),
            Length::Fraction(part) => finite(part).map(Length::Fraction),
            by => Some(by),
        });

        Self {
            length,
            min: min.and_then(finite),
            ideal: ideal.and_then(finite),
            max: max.and_then(finite),
        }
    }

    /// `length` within the limits. A least length above the largest one wins.
    fn limited(&self, length: f32) -> f32 {
        let length = self.max.map_or(length, |max| length.min(max));

        self.min.map_or(length, |min| length.max(min))
    }

    /// The length of the frame for content of `length`.
    fn around(&self, length: f32, offered: Option<f32>) -> f32 {
        // Not a number is no length.
        let length = length.max(0.0);

        match (self.length, offered) {
            (Some(Length::Hug), Some(offered)) => self.limited(length.min(offered)),
            _ => self.limited(length),
        }
    }

    /// The length that the frame has whatever its content is. `room` is what a fraction is a part of.
    fn known(&self, offered: Option<f32>, room: impl FnOnce() -> Option<f32>) -> Option<f32> {
        let length = match self.length {
            Some(Length::Points(points)) => Some(points),
            Some(Length::Fraction(part)) => {
                room().map(|room| match room {
                    _ if part == 0.0 => 0.0,
                    f32::INFINITY => room,
                    // A part of what there is has an end, however many times it is.
                    _ => (room * part).min(f32::MAX),
                })
            }
            Some(Length::Fill) => offered.or(self.ideal),
            Some(Length::Ideal) => self.ideal,
            Some(Length::Hug) => self
                .ideal
                .map(|ideal| offered.map_or(ideal, |offered| ideal.min(offered))),
            None => self.ideal.filter(|_| offered.is_none()),
        };

        length.map(|length| self.limited(length))
    }

    /// Whether the content is asked how long it would like to be, and not given a length to be.
    fn asks(&self, offered: Option<f32>) -> bool {
        offered.is_none() || matches!(self.length, Some(Length::Hug | Length::Ideal))
    }

    /// Whether what the content would like can be more or less than it gets.
    fn restrains(&self, offered: Option<f32>) -> bool {
        self.min.is_some()
            || self.max.is_some()
            || (self.length == Some(Length::Hug) && offered.is_some())
    }

    fn inspect(
        &self,
        [name, min, ideal, max]: [&'static str; 4],
        out: &mut crate::accessibility::inspect::Inspection,
    ) {
        if let Some(length) = self.length {
            let length = match length {
                Length::Points(points) => format!("{points:.0}"),
                Length::Fill => "fill".to_owned(),
                Length::Hug => "hug".to_owned(),
                Length::Ideal => "ideal".to_owned(),
                Length::Fraction(part) => format!("{:.0}%", part * 100.0),
            };

            out.property(name, length);
        }

        for (name, limit) in [(min, self.min), (ideal, self.ideal), (max, self.max)] {
            if let Some(limit) = limit {
                out.property(name, format!("{limit:.0}"));
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Lengths {
    width: AxisLengths,
    height: AxisLengths,
    alignment: Alignment,
}

impl Lengths {
    fn has_fraction(&self) -> bool {
        [self.width, self.height]
            .iter()
            .any(|axis| matches!(axis.length, Some(Length::Fraction(_))))
    }
}

/// What there is on one axis to have a part of: what is offered, or else what shows of the scroll view that it is in.
pub(crate) fn room_on(
    axis: Axis,
    offered: Option<f32>,
    scroll_info: Option<&Rc<dyn ScrollInfo>>,
) -> Option<f32> {
    if let Some(length) = offered.filter(|length| !length.is_nan()) {
        return Some(length.max(0.0));
    }

    let shows = scroll_info?.visible_rect();
    let length = match axis {
        Axis::Horizontal => shows.width,
        Axis::Vertical => shows.height,
    };

    (length.is_finite() && length > 0.0).then_some(length)
}

/// What a frame offers its content, and how long it is.
struct Fitted {
    offer: ProposedSize,
    content: Size,
    size: Size,
}

struct FrameElement {
    lengths: Lengths,
    scroll_info: Option<Rc<dyn ScrollInfo>>,
    /// The element that the scroll view knows this one by, while a length is a part of what shows of it.
    watched: Option<ElementId>,
}

impl Drop for FrameElement {
    fn drop(&mut self) {
        self.watch(None);
    }
}

impl FrameElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<LayoutChild> {
        layout.children(id).first().copied().map(LayoutChild::new)
    }

    fn watch(&mut self, id: Option<ElementId>) {
        let Some(info) = self.scroll_info.as_ref().filter(|_| self.watched != id) else {
            return;
        };

        if let Some(watched) = self.watched {
            info.unwatch(watched);
        }

        if let Some(id) = id {
            info.watch(id);
        }

        self.watched = id;
    }

    fn fit(&self, layout: &mut Layout<'_>, proposal: ProposedSize, content: LayoutChild) -> Fitted {
        let Lengths { width, height, .. } = &self.lengths;
        let offer_of = |length: Option<f32>| {
            length
                .filter(|length| !length.is_nan())
                .map(|length| length.max(0.0))
        };
        let offered = ProposedSize {
            width: offer_of(proposal.width),
            height: offer_of(proposal.height),
        };
        let room = |axis, offered| room_on(axis, offered, self.scroll_info.as_ref());
        let known_width = width.known(offered.width, || room(Axis::Horizontal, offered.width));
        let known_height = height.known(offered.height, || room(Axis::Vertical, offered.height));
        let plain = |axis: &AxisLengths, known: Option<f32>, offered: Option<f32>| {
            known.or_else(|| {
                offered
                    .filter(|_| !axis.asks(offered))
                    .map(|offered| axis.limited(offered))
            })
        };
        let mut offer = ProposedSize {
            width: plain(width, known_width, offered.width),
            height: plain(height, known_height, offered.height),
        };

        // Content that would like more or less than it gets is offered what it gets, or it would be laid out for a
        // length that it does not have. Its width comes first: how high it is depends on that.
        if offer.width.is_none() && width.restrains(offered.width) {
            let ideal = content.size_that_fits(layout, offer).width;
            let held = width.around(ideal, offered.width);

            offer.width = (held != ideal).then_some(held);
        }

        if offer.height.is_none() && height.restrains(offered.height) {
            let ideal = content.size_that_fits(layout, offer).height;
            let held = height.around(ideal, offered.height);

            offer.height = (held != ideal).then_some(held);
        }

        let content = content.size_that_fits(layout, offer);

        Fitted {
            offer,
            content,
            size: Size::new(
                known_width.unwrap_or_else(|| width.around(content.width, offered.width)),
                known_height.unwrap_or_else(|| height.around(content.height, offered.height)),
            ),
        }
    }
}

impl ElementKind for FrameElement {
    fn name(&self) -> &'static str {
        "Frame"
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        let widths = ["width", "min width", "ideal width", "max width"];
        let heights = ["height", "min height", "ideal height", "max height"];

        self.lengths.width.inspect(widths, out);
        self.lengths.height.inspect(heights, out);
        out.property("alignment", format!("{:?}", self.lengths.alignment));
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        match Self::content(layout, id) {
            Some(content) => self.fit(layout, proposal, content).size,
            None => Size::default(),
        }
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        let Some(content) = Self::content(layout, id) else {
            return;
        };

        let fitted = self.fit(layout, proposal, content);
        let direction = layout.layout_direction();
        let position =
            aligned_position_in(bounds, fitted.content, self.lengths.alignment, direction);

        content.place(layout, position, fitted.offer);
    }

    fn text_baseline(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        proposal: ProposedSize,
        last: bool,
    ) -> Option<f32> {
        let content = Self::content(layout, id)?;
        let fitted = self.fit(layout, proposal, content);
        let bounds = Rect::new(0.0, 0.0, fitted.size.width, fitted.size.height);
        let position = aligned_position(bounds, fitted.content, self.lengths.alignment);

        content
            .text_baseline(layout, fitted.offer, last)
            .map(|y| position.y + y)
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::content(layout, id).map_or(0.0, |content| content.layout_priority(layout))
    }

    fn pane_size(&mut self, layout: &mut Layout<'_>, id: ElementId) -> Option<crate::PaneSize> {
        Self::content(layout, id).and_then(|content| layout.pane_size(content.element()))
    }

    fn pane_visible(&mut self, layout: &mut Layout<'_>, id: ElementId) -> Option<Binding<bool>> {
        Self::content(layout, id).and_then(|content| layout.pane_visible(content.element()))
    }

    fn grid_cell(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> crate::stacks::grid_view::GridCell {
        Self::content(layout, id).map_or_else(Default::default, |content| content.grid_cell(layout))
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        Self::content(layout, id).is_some_and(|content| content.is_spacer(layout))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        layout
            .children(id)
            .first()
            .map_or(0.0, |&content| layout.z_index(content))
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(&content) = layout.children(id).first() {
            layout.paint(content, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        layout
            .children(id)
            .first()
            .is_some_and(|&content| layout.hit_test(content, point, path))
    }
}

pub(crate) struct Framed {
    pub(crate) content: View,
    pub(crate) options: FrameOptions,
}

impl ViewNode for Framed {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<Framed>())
            .is_some_and(|other| {
                self.options == other.options && self.content.same_as(&other.content)
            })
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(FrameElement {
            lengths: Lengths::default(),
            scroll_info: untrack(|| context.environment().get::<ScrollInfoKey>()),
            watched: None,
        });

        context.bind_as(
            id,
            "frame",
            self.options.as_prop(),
            move |element: &mut FrameElement, lengths: Lengths| {
                if element.lengths == lengths {
                    return Change::None;
                }

                element.lengths = lengths;
                element.watch(lengths.has_fraction().then_some(id));

                Change::Layout
            },
        );

        crate::view::update::watch_owned_children(context, id);

        let content = self.content.lower_owned(context);

        context.tree().attach(id, content);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Framed>()) else {
            return false;
        };
        let same = self.options == old.options && !self.options.needs_environment();

        (same || context.rebind::<FrameElement, Lengths>(id, "frame", self.options.as_prop()))
            && update_only_child(&self.content, &old.content, id, context)
    }
}
