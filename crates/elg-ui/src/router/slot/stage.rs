//! What a slot draws: the page that is shown, and while pages change the one that comes or goes with it.

use super::room::Surroundings;
use super::swipe::Swipe;
use crate::events::contains;
use crate::events::target::EventBinding;
use crate::graphics::paint::{DisplayList, translate};
use crate::layout::Layout;
use crate::tree::{DragRegionRole, ElementId, ElementKind, TreeRef};
use elg_animation::{Animated, Animation};
use elg_geometry::{CornerRadii, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{BoxShadowCommand, Clip, Command, RectCommand};
use std::cell::RefCell;
use std::rc::Rc;

/// How far the page below moves, as a share of the width, while another slides over it.
const UNDERNEATH_SHIFT: f32 = 0.3;
/// How dark the page below is once it is covered.
const UNDERNEATH_DIM: f32 = 0.08;
/// How much of its way a slide has gone that another swipe need not wait for.
const NEARLY_THERE: f32 = 0.95;

/// The elements of the pages of a slot, by what is done with them.
#[derive(Default)]
pub(super) struct Stage {
    /// The page that is shown, which alone takes input.
    pub current: Option<ElementId>,
    /// The page that Back shows, where it is alive.
    pub below: Option<ElementId>,
    /// The pages that their transition takes out of sight.
    pub leaving: Vec<Leaving>,
    pub slide: Option<Slide>,
    pub swipe: Swipe,
    /// What is around the slot, which pages slide across and a swipe can begin in.
    pub around: Surroundings,
    /// Whether the slot goes from the size of one page to that of another as they move.
    pub is_resizing: bool,
}

pub(super) type SharedStage = Rc<RefCell<Stage>>;

/// A page on its way out.
pub(super) struct Leaving {
    pub element: ElementId,
    /// Whether the page is kept for Back when it is out of sight, and not removed.
    pub kept: bool,
    /// Whether it is drawn over the current page and not under it.
    pub above: bool,
}

/// One page that slides over another.
pub(super) struct Slide {
    pub from: Leaving,
    /// Whether `from` slides out from over the current page, and not the current page in over it.
    pub back: bool,
    /// How much of the way the page had gone as this began.
    start: f32,
    progress: Animated<f32>,
}

impl Slide {
    /// A slide that has gone `start` of its way.
    pub(super) fn new(from: Leaving, back: bool, start: f32, animation: &Animation) -> Self {
        let mut progress = Animated::new(start);

        progress.set(1.0, Some(animation));

        Self {
            from,
            back,
            start,
            progress,
        }
    }

    /// How much of the way the page has gone. A page stops at its place where its animation goes past the end.
    fn gone(&self) -> f32 {
        self.progress.current().clamp(0.0, 1.0)
    }
}

/// Two pages, one of which is `over` the other by `progress` of the way.
struct Pair {
    under: ElementId,
    over: ElementId,
    progress: f32,
}

/// The size of the slot while one page takes the place of another: from that of `from` to that of `to`.
struct Resize {
    from: ElementId,
    to: ElementId,
    /// How much of what it grows by it has grown.
    grown: f32,
    /// How much of what it shrinks by it has shrunk. A swipe that can still be taken back does not shrink it: a scroll
    /// view around it would lose its place.
    shrunk: f32,
}

impl Resize {
    fn size(&self, from: Size, to: Size) -> Size {
        let between = |from: f32, to: f32| {
            let share = if to > from { self.grown } else { self.shrunk };

            from + (to - from) * share
        };

        Size::new(
            between(from.width, to.width),
            between(from.height, to.height),
        )
    }
}

impl Stage {
    /// Whether pages are on their way, which a swipe waits for.
    pub(super) fn is_changing(&self) -> bool {
        self.is_sliding() || !self.leaving.is_empty()
    }

    pub(super) fn is_sliding(&self) -> bool {
        self.slide
            .as_ref()
            .is_some_and(|slide| slide.progress.animating())
    }

    /// Whether what is drawn moves by itself, and not by fingers.
    fn is_moving(&self) -> bool {
        self.is_sliding() || self.swipe.is_moving()
    }

    /// Whether the slot is to be laid out for this frame, as its size is another one than in the last.
    pub(super) fn takes_new_size(&self) -> bool {
        self.is_resizing && (self.is_moving() || !self.swipe.is_shown())
    }

    /// Ends a slide that is all but over. Whether pages are at rest now.
    pub(super) fn hurry(&mut self) -> bool {
        if let Some(slide) = &mut self.slide
            && slide.progress.current() > NEARLY_THERE
        {
            slide.progress.set(1.0, None);
        }

        !self.is_changing()
    }

    fn resize(&self) -> Option<Resize> {
        let current = self.current?;

        if self.swipe.is_shown() {
            return Some(Resize {
                from: current,
                to: self.below?,
                grown: self.swipe.offset(),
                shrunk: 0.0,
            });
        }

        let slide = self
            .slide
            .as_ref()
            .filter(|slide| slide.progress.animating())?;
        let progress = slide.gone();

        Some(Resize {
            from: slide.from.element,
            to: current,
            grown: progress,
            shrunk: (progress - slide.start) / (1.0 - slide.start).max(0.001),
        })
    }

    /// The pages that are drawn over each other now, for a swipe or a slide.
    fn pair(&self) -> Option<Pair> {
        let current = self.current?;

        if self.swipe.is_shown()
            && let Some(below) = self.below
        {
            return Some(Pair {
                under: below,
                over: current,
                progress: 1.0 - self.swipe.offset(),
            });
        }

        let slide = self
            .slide
            .as_ref()
            .filter(|slide| slide.progress.animating())?;
        let progress = slide.gone();

        Some(if slide.back {
            Pair {
                under: current,
                over: slide.from.element,
                progress: 1.0 - progress,
            }
        } else {
            Pair {
                under: slide.from.element,
                over: current,
                progress,
            }
        })
    }

    /// The page that is on its way out with `element`, if one is.
    pub(super) fn leaving_mut(&mut self, element: ElementId) -> Option<&mut Leaving> {
        self.leaving
            .iter_mut()
            .chain(self.slide.as_mut().map(|slide| &mut slide.from))
            .find(|leaving| leaving.element == element)
    }

    /// Has `element` stay, if it is on its way out.
    pub(super) fn call_back(&mut self, element: ElementId) {
        self.leaving.retain(|leaving| leaving.element != element);
        self.slide.take_if(|slide| slide.from.element == element);
    }
}

/// Sees what is around the slot, where a swipe can begin. Runs after a frame is painted, outside the pass.
pub(super) fn look_around(tree: &TreeRef, slot: ElementId, stage: &SharedStage) {
    let is_needed = {
        let stage = stage.borrow();

        stage.below.is_some() && stage.pair().is_none()
    };

    if is_needed {
        let around = Surroundings::of(tree, slot);

        stage.borrow_mut().around = around;
    }
}

/// Lets go of the pages that are out of sight now. Runs after a layout, outside it.
pub(super) fn finish(tree: &TreeRef, slot: ElementId, stage: &SharedStage) {
    let mut gone = Vec::new();
    let mut covered = Vec::new();

    {
        let mut stage = stage.borrow_mut();

        stage.leaving.retain_mut(|leaving| {
            let over = tree.exit_is_over(leaving.element);

            if over {
                let list = if leaving.kept {
                    &mut covered
                } else {
                    &mut gone
                };

                list.push(leaving.element);
            }

            !over
        });

        if let Some(slide) = stage.slide.take_if(|slide| !slide.progress.animating())
            && !slide.from.kept
        {
            gone.push(slide.from.element);
        }
    }

    for element in gone {
        tree.remove(element);
    }

    // Under a swipe back it shows where it is, and not where its transition took it.
    for element in covered {
        tree.transition_to_rest(element);
    }

    tree.invalidate_layout(slot);
}

/// The holder of the pages. Only the current one is part of the layout, of focus and of what a screen reader is told.
pub(super) struct SlotElement {
    pub stage: SharedStage,
    /// What takes a swipe back.
    pub binding: Option<EventBinding>,
    /// Whether the whole slot is hit, also where the page has nothing.
    pub catch_bounds: bool,
}

impl SlotElement {
    fn paint_page(layout: &mut Layout<'_>, page: ElementId, list: &DisplayList) -> DisplayList {
        let mut content = list.scratch();

        layout.paint(page, &mut content);
        content.draw_rings();

        content
    }

    /// The page over the other moves in across `room`, with a shadow on the one below, which moves a little and dims.
    /// The one below shows only where the other is not, so that what is behind both stays as it is.
    fn paint_pair(layout: &mut Layout<'_>, room: Rect, pair: &Pair, list: &mut DisplayList) {
        let by = room.width * (1.0 - pair.progress);
        let mut under = Self::paint_page(layout, pair.under, list);
        let mut over = Self::paint_page(layout, pair.over, list);

        list.absorb(&under);
        list.absorb(&over);
        translate(
            &mut under.commands,
            -room.width * UNDERNEATH_SHIFT * pair.progress,
            0.0,
        );
        translate(&mut over.commands, by, 0.0);

        let mut below = under.commands;

        below.push(fill(
            room,
            Color::new(0.0, 0.0, 0.0, UNDERNEATH_DIM * pair.progress),
        ));
        below.push(Command::BoxShadow(BoxShadowCommand {
            rect: room.translated(by, 0.0),
            radii: CornerRadii::default(),
            color: Color::new(0.0, 0.0, 0.0, 0.18),
            radius: 12.0,
        }));

        list.commands.push(clip(Rect { width: by, ..room }, below));
        list.commands.push(clip(room, over.commands));
    }
}

fn clip(rect: Rect, children: Vec<Command>) -> Command {
    Command::Clip(Clip {
        rect,
        radii: CornerRadii::default(),
        children,
    })
}

fn fill(rect: Rect, color: Color) -> Command {
    Command::Rect(RectCommand {
        rect,
        radii: CornerRadii::default(),
        fill: ShapeStyle::Color(color),
        border: Color::CLEAR,
        border_width: 0.0,
    })
}

impl ElementKind for SlotElement {
    fn name(&self) -> &'static str {
        "Slot"
    }

    fn event_binding(&self) -> Option<EventBinding> {
        self.binding.clone()
    }

    /// The slot only listens for swipes: a window is dragged by it as by what is around it.
    fn drag_region_role(&self) -> DragRegionRole {
        DragRegionRole::Pass
    }

    fn exiting_children(&self) -> Vec<ElementId> {
        let stage = self.stage.borrow();

        stage
            .leaving
            .iter()
            .chain(stage.slide.as_ref().map(|slide| &slide.from))
            .map(|leaving| leaving.element)
            .collect()
    }

    fn active_children(&self, _: &[ElementId]) -> Vec<ElementId> {
        self.stage.borrow().current.into_iter().collect()
    }

    fn measure(&mut self, layout: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        let (current, resize) = {
            let stage = self.stage.borrow();

            (stage.current, stage.resize())
        };

        if let Some(resize) = resize {
            let from = layout.size_that_fits(resize.from, proposal);
            let to = layout.size_that_fits(resize.to, proposal);

            return resize.size(from, to);
        }

        current.map_or(Size::default(), |page| {
            layout.size_that_fits(page, proposal)
        })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        let (current, pair, slide_is_over) = {
            let stage = self.stage.borrow();

            (
                stage.current,
                stage.pair(),
                stage.slide.is_some() && !stage.is_sliding(),
            )
        };
        let at = Point::new(bounds.x, bounds.y);
        let mut is_resizing = false;

        if let Some(pair) = pair {
            // Both are what they are by themselves, whatever the size of the other.
            layout.place(pair.under, at, proposal);
            layout.place(pair.over, at, proposal);

            is_resizing = layout.target_of(pair.under).size() != layout.target_of(pair.over).size();
        } else if let Some(page) = current {
            layout.place(page, at, proposal);
        }

        self.stage.borrow_mut().is_resizing = is_resizing;

        if slide_is_over {
            layout.request_sync(id);
        }
    }

    fn wrapped_child(&self, _: &Layout<'_>, _: ElementId) -> Option<ElementId> {
        self.stage.borrow().current
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let (pair, room, moving, over) = {
            let stage = self.stage.borrow();
            let pair = stage.pair();
            let room = pair.as_ref().map(|_| stage.around.area(layout, id));

            (
                pair,
                room,
                stage.is_moving(),
                stage.slide.is_some() && !stage.is_sliding(),
            )
        };

        list.animating |= moving;

        if let Some((pair, room)) = pair.zip(room) {
            Self::paint_pair(layout, room, &pair, list);

            return;
        }

        let (above, under, current) = {
            let stage = self.stage.borrow();
            let (above, under): (Vec<_>, Vec<_>) = stage
                .leaving
                .iter()
                .map(|leaving| (leaving.element, leaving.above))
                .partition(|(_, above)| *above);

            (above, under, stage.current)
        };

        for (page, _) in &under {
            layout.paint(*page, list);
        }

        if let Some(page) = current {
            layout.paint(page, list);
        }

        for (page, _) in &above {
            layout.paint(*page, list);
        }

        let mut leaving = under.iter().chain(&above);

        if over || leaving.any(|(page, _)| layout.exit_finished(*page)) {
            layout.request_sync(id);
            list.animating = true;
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let (current, takes_swipes) = {
            let stage = self.stage.borrow();

            (
                stage.current,
                self.binding.is_some() && stage.below.is_some(),
            )
        };

        if current.is_some_and(|page| layout.hit_test(page, point, path)) {
            return true;
        }

        if (self.catch_bounds || takes_swipes) && contains(layout.frame_of(id), point) {
            return true;
        }

        // A swipe begins wherever the pages would slide, also where they have nothing.
        takes_swipes
            && layout.hit_scrolls()
            && contains(self.stage.borrow().around.area(layout, id), point)
    }
}
