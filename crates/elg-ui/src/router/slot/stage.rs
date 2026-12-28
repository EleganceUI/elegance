//! What a slot draws: the page that is shown, and while pages change the one that comes or goes with it.

use super::swipe::Swipe;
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

/// The elements of the pages of a slot, by what is done with them.
pub(super) struct Stage {
    /// The page that is shown, which alone takes input.
    pub current: Option<ElementId>,
    /// The page that Back shows, where it is alive.
    pub below: Option<ElementId>,
    /// The pages that their transition takes out of sight.
    pub leaving: Vec<Leaving>,
    pub slide: Option<Slide>,
    pub swipe: Swipe,
    /// What is behind a page that slides.
    pub background: Color,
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
            progress,
        }
    }
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            current: None,
            below: None,
            leaving: Vec::new(),
            slide: None,
            swipe: Swipe::default(),
            background: Color::CLEAR,
        }
    }
}

/// Two pages, one of which is `over` the other by `progress` of the way.
struct Pair {
    under: ElementId,
    over: ElementId,
    progress: f32,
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
        let progress = slide.progress.current();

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

    /// The page over the other moves in, opaque and with a shadow on the one below, which moves a little and dims.
    fn paint_pair(
        layout: &mut Layout<'_>,
        bounds: Rect,
        background: Color,
        pair: &Pair,
        list: &mut DisplayList,
    ) {
        let mut children = Vec::new();
        let mut moved = Self::paint_page(layout, pair.under, list);

        list.absorb(&moved);
        translate(
            &mut moved.commands,
            -bounds.width * UNDERNEATH_SHIFT * pair.progress,
            0.0,
        );
        children.extend(moved.commands);
        children.push(fill(
            bounds,
            Color::new(0.0, 0.0, 0.0, UNDERNEATH_DIM * pair.progress),
        ));

        let by = bounds.width * (1.0 - pair.progress);
        let over = bounds.translated(by, 0.0);

        children.push(Command::BoxShadow(BoxShadowCommand {
            rect: over,
            radii: CornerRadii::default(),
            color: Color::new(0.0, 0.0, 0.0, 0.18),
            radius: 12.0,
        }));
        children.push(fill(over, background));

        let mut moved = Self::paint_page(layout, pair.over, list);

        list.absorb(&moved);
        translate(&mut moved.commands, by, 0.0);
        children.extend(moved.commands);

        list.commands.push(Command::Clip(Clip {
            rect: bounds,
            radii: CornerRadii::default(),
            children,
        }));
    }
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
        let current = self.stage.borrow().current;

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

        if let Some(page) = current {
            layout.place(page, at, proposal);
        }

        if let Some(pair) = pair {
            let whole = ProposedSize {
                width: Some(bounds.width),
                height: Some(bounds.height),
            };

            for page in [pair.under, pair.over] {
                if Some(page) != current {
                    layout.place(page, at, whole);
                }
            }
        }

        if slide_is_over {
            layout.request_sync(id);
        }
    }

    fn wrapped_child(&self, _: &Layout<'_>, _: ElementId) -> Option<ElementId> {
        self.stage.borrow().current
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let (pair, background, moving, over) = {
            let stage = self.stage.borrow();

            (
                stage.pair(),
                stage.background,
                stage.is_sliding() || stage.swipe.is_moving(),
                stage.slide.is_some() && !stage.is_sliding(),
            )
        };

        list.animating |= moving;

        if let Some(pair) = pair {
            Self::paint_pair(layout, layout.frame_of(id), background, &pair, list);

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

        current.is_some_and(|page| layout.hit_test(page, point, path))
            || ((self.catch_bounds || takes_swipes)
                && crate::events::contains(layout.frame_of(id), point))
    }
}
