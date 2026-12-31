//! Split views: panes side by side, or one above the other, with a divider between each two that
//! can be dragged.

use crate::environment::EnvironmentValues;
use crate::environment::prop::{IntoProp, Number, Prop};
use crate::events::event_element::handler_ref;
use crate::events::gestures::{AxisDragTracker, AxisDragUpdate, DragAxis};
use crate::events::target::EventBinding;
use crate::events::{
    EventHandler, EventResult, HoverDelay, PointerEvent, PointerKind, PointerStyle, contains,
};
use crate::ext::BasicView;
use crate::graphics::paint::{DisplayList, translate};
use crate::layout::Layout;
use crate::layout::modifiers::{LayoutChild, LayoutModifier};
use crate::styles::theme::{ThemeColor, TintKey};
use crate::tree::{Change, ElementId, ElementKind, TreeRef, WeakTreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_core::{AppCode, run_app_code};
use elg_geometry::{Axis, CornerRadii, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{PointerButton, PointerSource};
use elg_reactive::{Binding, Tracker, tracker, untrack};
use elg_render::display::{Clip, Command, RectCommand};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// How far beside a line a divider can still be grabbed.
const GRAB: f32 = 4.0;

/// How the dividers of a split view look.
#[derive(Clone)]
pub struct SplitViewOptions {
    /// The colour of the line.
    pub divider: Prop<Color>,
    /// The colour while the pointer is on it or it is dragged: the tint unless set.
    pub active_divider: Option<Prop<Color>>,
    /// The width of the line; below nothing is none.
    pub thickness: f32,
    /// The width of the line drawn over it while the pointer is on it or it is dragged.
    pub active_thickness: f32,
}

impl Default for SplitViewOptions {
    fn default() -> Self {
        Self {
            divider: ThemeColor::Outline.into_prop(),
            active_divider: None,
            thickness: 1.0,
            active_thickness: 3.0,
        }
    }
}

#[crate::dot_helpers]
impl SplitViewOptions {
    /// The colour of the line.
    pub fn divider(mut self, color: impl IntoProp<Color>) -> Self {
        self.divider = color.into_prop();

        self
    }

    /// The colour while the pointer is on it or it is dragged.
    pub fn active_divider(mut self, color: impl IntoProp<Color>) -> Self {
        self.active_divider = Some(color.into_prop());

        self
    }

    /// The width of the line, in points.
    pub fn thickness(mut self, thickness: impl Number) -> Self {
        self.thickness = thickness.to_f32();

        self
    }

    /// The width of the line drawn over it while the pointer is on it or it is dragged.
    pub fn active_thickness(mut self, thickness: impl Number) -> Self {
        self.active_thickness = thickness.to_f32();

        self
    }
}

/// How small and how large a divider can make a pane, in the place of what its content can be. Both accept numbers, state
/// and closures.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PaneSizeOptions {
    /// The least the pane can be.
    pub min: Option<Prop<f32>>,
    /// The most it can be.
    pub max: Option<Prop<f32>>,
}

#[crate::dot_helpers]
impl PaneSizeOptions {
    /// At least this large.
    pub fn min(mut self, size: impl IntoProp<f32>) -> Self {
        self.min = Some(size.into_prop());

        self
    }

    /// At most this large. A least size above it wins.
    pub fn max(mut self, size: impl IntoProp<f32>) -> Self {
        self.max = Some(size.into_prop());

        self
    }
}

/// What a view says about its size as a pane of a split view: see
/// [`Placement::pane_size_with`](crate::Placement::pane_size_with).
#[derive(Clone)]
pub struct PaneSize {
    /// The size it has, and none for its ideal one.
    pub size: Binding<Option<f32>>,
    pub limits: PaneSizeOptions,
}

/// What the dividers look like now.
#[derive(Clone, Copy)]
struct DividerLook {
    thickness: f32,
    active_thickness: f32,
    color: Color,
    active: Color,
}

/// What a pane can be: the least, the most, and what it starts at.
#[derive(Clone, Copy)]
struct Limits {
    min: f32,
    max: f32,
    ideal: f32,
}

/// Which pane beside the dragged divider was closed during the current drag.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CollapsedSide {
    First,
    Second,
}

/// What a drag remembers across frames while the pointer is held, including across collapse and
/// reopen of either pane beside the divider.
struct ActiveDrag {
    first_pane: ElementId,
    second_pane: ElementId,
    first_slot: ElementId,
    second_slot: ElementId,
    first_start: f32,
    second_start: f32,
    first_limits: Limits,
    second_limits: Limits,
    first_given: Option<Binding<Option<f32>>>,
    second_given: Option<Binding<Option<f32>>>,
    first_given_start: Option<f32>,
    second_given_start: Option<f32>,
    first_visible: Option<Binding<bool>>,
    second_visible: Option<Binding<bool>>,
    collapsed: Option<CollapsedSide>,
}

/// What `read_bindings` gathers for one layout pass.
struct PaneBindings {
    open: Vec<ElementId>,
    hidden: Vec<ElementId>,
    given_sizes: Vec<(ElementId, Option<f32>)>,
}

/// What a drag move asks the divider handler to write once the borrow of `SplitState` ends.
enum DragStep {
    None,
    Resize(Vec<(Binding<Option<f32>>, Option<f32>)>),
    Collapse {
        side: CollapsedSide,
        target: Binding<bool>,
        reopen: Option<Binding<bool>>,
        restore_sizes: Vec<(Binding<Option<f32>>, Option<f32>)>,
    },
    Reopen {
        target: Binding<bool>,
    },
}

/// What the split view and its dividers share.
struct SplitState {
    axis: Axis,
    look: DividerLook,
    /// All the panes in their order, the hidden ones too.
    order: Vec<ElementId>,
    /// The open panes, as layouts around them see them, and the dividers between them.
    panes: Vec<ElementId>,
    /// Closable panes whose `pane_visible` binding is currently false.
    hidden: Vec<ElementId>,
    dividers: Vec<ElementId>,
    /// The size each pane keeps unless the room says otherwise: where it started or was dragged.
    preferred: HashMap<ElementId, f32>,
    /// Saved sizes of closable panes keyed by their persistent slot, so reopening restores the size
    /// from before closing even when an `If` remounts it.
    remembered: HashMap<ElementId, f32>,
    /// The sizes of the panes that were given one with [`Placement::pane_size`](crate::Placement::pane_size).
    given: HashMap<ElementId, Binding<Option<f32>>>,
    /// The visibility bindings of panes made closable with [`Placement::pane_visible`](crate::Placement::pane_visible).
    closable: HashMap<ElementId, Binding<bool>>,
    /// Tells when what was read of the given sizes or visibility bindings changes.
    reads: Tracker,
    sizes: Vec<f32>,
    /// The active divider drag, if any.
    active_drag: Option<ActiveDrag>,
    across: f32,
    /// What the split view is, for the layout that a drag changes.
    id: Option<ElementId>,
    tree: Option<WeakTreeRef>,
    environment: EnvironmentValues,
}

type Shared = Rc<RefCell<SplitState>>;

fn along(axis: Axis, size: Size) -> f32 {
    match axis {
        Axis::Horizontal => size.width,
        Axis::Vertical => size.height,
    }
}

/// Where `rect` starts and ends along the axis.
fn span(axis: Axis, rect: Rect) -> (f32, f32) {
    match axis {
        Axis::Horizontal => (rect.x, rect.x + rect.width),
        Axis::Vertical => (rect.y, rect.y + rect.height),
    }
}

fn proposal(axis: Axis, along: Option<f32>, across: Option<f32>) -> ProposedSize {
    match axis {
        Axis::Horizontal => ProposedSize {
            width: along,
            height: across,
        },
        Axis::Vertical => ProposedSize {
            width: across,
            height: along,
        },
    }
}

/// What `pane` can be: what it was given with its size, and where it was given nothing, what its content can be.
fn limits(
    layout: &mut Layout<'_>,
    axis: Axis,
    pane: ElementId,
    across: Option<f32>,
    environment: &EnvironmentValues,
) -> Limits {
    let (least, most) = layout
        .pane_size(pane)
        .map(|given| untrack(|| read_limits(&given.limits, environment)))
        .unwrap_or_default();
    let fit = |layout: &mut Layout<'_>, offered: Option<f32>| {
        along(
            axis,
            layout.size_that_fits(pane, proposal(axis, offered, across)),
        )
    };
    let min = least.unwrap_or_else(|| fit(layout, Some(0.0)).max(0.0));
    let max = most
        .unwrap_or_else(|| fit(layout, Some(f32::INFINITY)))
        .max(min);
    let ideal = fit(layout, None).clamp(min, max);

    Limits { min, max, ideal }
}

fn read_visible(binding: Binding<bool>) -> bool {
    let mut visible = true;

    // The binding is the app's: one that panics is reported and counts as visible.
    run_app_code(AppCode::Layout, || visible = binding.get());

    visible
}

fn read_given_size(binding: Binding<Option<f32>>) -> Option<f32> {
    let mut size = None;

    // The binding is the app's: one that panics is reported and counts as none.
    run_app_code(AppCode::Layout, || size = binding.get());

    size.filter(|size| size.is_finite())
}

/// The least and the most that a pane was given.
fn read_limits(
    limits: &PaneSizeOptions,
    environment: &EnvironmentValues,
) -> (Option<f32>, Option<f32>) {
    let read = |limit: &Option<Prop<f32>>| {
        let mut size = None;

        // What gives it is the app's: one that panics is reported and counts as none.
        run_app_code(AppCode::Layout, || {
            size = limit.as_ref().map(|limit| limit.get(environment));
        });

        size.filter(|size| !size.is_nan()).map(|size| size.max(0.0))
    };

    (
        read(&limits.min).filter(|size| size.is_finite()),
        read(&limits.max),
    )
}

/// Whether dragging a closable pane to `proposed` size closes it.
fn should_collapse(proposed: f32, min: f32) -> bool {
    if min > 0.0 {
        proposed < min * 0.5
    } else {
        proposed <= 0.0
    }
}

/// The element whose identity persists while a closable pane is hidden and shown again:
/// if the pane is directly inside an `If` branch, that branch element; otherwise the pane element
/// itself.
fn pane_slot(layout: &Layout<'_>, split_id: ElementId, pane: ElementId) -> ElementId {
    if let Some(parent) = layout.parent_of(pane)
        && parent != split_id
        && layout.with_kind(parent, |kind| kind.name()) == Some("If")
    {
        return parent;
    }

    pane
}

impl SplitState {
    /// The total width of the lines between the panes.
    fn lines(&self) -> f32 {
        if self.panes.is_empty() {
            0.0
        } else {
            self.look.thickness * (self.panes.len() - 1) as f32
        }
    }

    /// The sizes of the panes for `available` room: each at what it prefers, held to what it can
    /// be, and then the difference given to the panes with the highest layout priority first, the
    /// last of equals first. Where there is no room for the least of each, they give way below it in
    /// the same order.
    fn resolve(
        &mut self,
        layout: &mut Layout<'_>,
        available: f32,
        across: Option<f32>,
    ) -> Vec<f32> {
        let axis = self.axis;
        let mut ranges = Vec::new();
        let mut sizes = Vec::new();
        let mut total = 0.0;

        for pane in &self.panes {
            let range = limits(layout, axis, *pane, across, &self.environment);
            let size = self
                .preferred
                .get(pane)
                .copied()
                .unwrap_or(range.ideal)
                .clamp(range.min, range.max);

            ranges.push(range);
            sizes.push(size);

            total += size;
        }

        let priorities: Vec<f32> = self
            .panes
            .iter()
            .map(|pane| layout.layout_priority(*pane))
            .collect();
        let mut order: Vec<usize> = (0..sizes.len()).rev().collect();

        order.sort_by(|a, b| priorities[*b].total_cmp(&priorities[*a]));

        let mut difference = available - total;

        for &index in &order {
            if difference.abs() < 0.01 {
                break;
            }

            let next = (sizes[index] + difference).clamp(ranges[index].min, ranges[index].max);

            difference -= next - sizes[index];
            sizes[index] = next;
        }

        for index in order {
            if difference > -0.01 {
                break;
            }

            let next = (sizes[index] + difference).max(0.0);

            difference -= next - sizes[index];
            sizes[index] = next;
        }

        sizes
    }

    /// Starts dragging `divider`, recording the two panes beside it and their sizes and limits.
    fn start_drag(&mut self, layout: &mut Layout<'_>, id: ElementId, divider: usize) {
        if divider + 1 >= self.panes.len() || self.sizes.len() != self.panes.len() {
            self.active_drag = None;

            return;
        }

        let first_pane = self.panes[divider];
        let second_pane = self.panes[divider + 1];
        let first_slot = pane_slot(layout, id, first_pane);
        let second_slot = pane_slot(layout, id, second_pane);
        let across = Some(self.across);
        let first_limits = limits(layout, self.axis, first_pane, across, &self.environment);
        let second_limits = limits(layout, self.axis, second_pane, across, &self.environment);
        let first_given = self.given.get(&first_pane).copied();
        let second_given = self.given.get(&second_pane).copied();
        let first_given_start =
            first_given.and_then(|binding| untrack(|| read_given_size(binding)));
        let second_given_start =
            second_given.and_then(|binding| untrack(|| read_given_size(binding)));

        self.active_drag = Some(ActiveDrag {
            first_pane,
            second_pane,
            first_slot,
            second_slot,
            first_start: self.sizes[divider],
            second_start: self.sizes[divider + 1],
            first_limits,
            second_limits,
            first_given,
            second_given,
            first_given_start,
            second_given_start,
            first_visible: self.closable.get(&first_pane).copied(),
            second_visible: self.closable.get(&second_pane).copied(),
            collapsed: None,
        });
    }

    /// Decides whether dragging the active divider by `offset` resizes, collapses, or reopens a
    /// pane beside it.
    fn plan_drag(&mut self, layout: &mut Layout<'_>, offset: f32) -> DragStep {
        let Some(drag) = self.active_drag.as_mut() else {
            return DragStep::None;
        };

        if drag.collapsed.is_none()
            && self.panes.contains(&drag.first_pane)
            && self.panes.contains(&drag.second_pane)
        {
            let across = Some(self.across);

            drag.first_limits = limits(
                layout,
                self.axis,
                drag.first_pane,
                across,
                &self.environment,
            );
            drag.second_limits = limits(
                layout,
                self.axis,
                drag.second_pane,
                across,
                &self.environment,
            );
        }

        let raw_first = drag.first_start + offset;
        let raw_second = drag.second_start - offset;
        let want_collapse = if drag.first_visible.is_some()
            && offset < 0.0
            && should_collapse(raw_first, drag.first_limits.min)
        {
            Some(CollapsedSide::First)
        } else if drag.second_visible.is_some()
            && offset > 0.0
            && should_collapse(raw_second, drag.second_limits.min)
        {
            Some(CollapsedSide::Second)
        } else {
            None
        };

        match (drag.collapsed, want_collapse) {
            (Some(current), Some(wanted)) if current == wanted => DragStep::None,
            (previous, Some(wanted)) => {
                let target = match wanted {
                    CollapsedSide::First => drag.first_visible,
                    CollapsedSide::Second => drag.second_visible,
                };
                let Some(target) = target else {
                    return DragStep::Resize(self.drag_clamped(layout, offset));
                };
                let reopen = previous.and_then(|side| match side {
                    CollapsedSide::First => drag.first_visible,
                    CollapsedSide::Second => drag.second_visible,
                });
                let mut restore_sizes = Vec::new();

                if let Some(given) = drag.first_given {
                    restore_sizes.push((given, drag.first_given_start));
                }

                if let Some(given) = drag.second_given {
                    restore_sizes.push((given, drag.second_given_start));
                }

                DragStep::Collapse {
                    side: wanted,
                    target,
                    reopen,
                    restore_sizes,
                }
            }
            (Some(previous), None) => {
                let target = match previous {
                    CollapsedSide::First => drag.first_visible,
                    CollapsedSide::Second => drag.second_visible,
                };

                match target {
                    Some(target) => DragStep::Reopen { target },
                    None => {
                        drag.collapsed = None;

                        DragStep::Resize(self.drag_clamped(layout, offset))
                    }
                }
            }
            (None, None) => DragStep::Resize(self.drag_clamped(layout, offset)),
        }
    }

    /// Commits a collapse after the visibility binding accepted `false`, restoring the pre-drag
    /// sizes so reopening later brings the pane back at the size it had before closing.
    fn commit_collapse(&mut self, side: CollapsedSide) {
        let Some(drag) = self.active_drag.as_mut() else {
            return;
        };

        drag.collapsed = Some(side);
        self.preferred.insert(drag.first_pane, drag.first_start);
        self.preferred.insert(drag.second_pane, drag.second_start);

        if drag.first_visible.is_some() {
            self.remembered.insert(drag.first_slot, drag.first_start);
        }

        if drag.second_visible.is_some() {
            self.remembered.insert(drag.second_slot, drag.second_start);
        }
    }

    /// Clears the collapsed state of the active drag after its visibility binding accepted `true`.
    fn commit_reopen(&mut self) {
        if let Some(drag) = self.active_drag.as_mut() {
            drag.collapsed = None;
        }
    }

    /// Resizes the two panes beside the active divider within their limits. Returns the sizes to
    /// write for those that were given a `pane_size`.
    fn drag_clamped(
        &mut self,
        layout: &mut Layout<'_>,
        offset: f32,
    ) -> Vec<(Binding<Option<f32>>, Option<f32>)> {
        let Some(drag) = self.active_drag.as_mut() else {
            return Vec::new();
        };

        if self.panes.contains(&drag.first_pane) && self.panes.contains(&drag.second_pane) {
            let across = Some(self.across);

            drag.first_limits = limits(
                layout,
                self.axis,
                drag.first_pane,
                across,
                &self.environment,
            );
            drag.second_limits = limits(
                layout,
                self.axis,
                drag.second_pane,
                across,
                &self.environment,
            );
        }

        let first = drag.first_limits;
        let second = drag.second_limits;
        let (a, b) = (drag.first_start, drag.second_start);
        let lowest = (first.min - a).max(b - second.max);
        let highest = (first.max - a).min(b - second.min);
        let delta = if lowest <= highest {
            offset.clamp(lowest, highest)
        } else {
            0.0
        };
        let next_first = a + delta;
        let next_second = b - delta;
        let first_pane = drag.first_pane;
        let second_pane = drag.second_pane;
        let first_slot = drag.first_slot;
        let second_slot = drag.second_slot;
        let first_closable = drag.first_visible.is_some();
        let second_closable = drag.second_visible.is_some();
        let first_given = drag.first_given;
        let second_given = drag.second_given;

        self.preferred.insert(first_pane, next_first);
        self.preferred.insert(second_pane, next_second);

        if first_closable {
            self.remembered.insert(first_slot, next_first);
        }

        if second_closable {
            self.remembered.insert(second_slot, next_second);
        }

        let mut written = Vec::new();

        if let Some(given) = first_given {
            written.push((given, Some(next_first)));
        }

        if let Some(given) = second_given {
            written.push((given, Some(next_second)));
        }

        written
    }

    /// Resets the two panes beside `divider` to their ideal sizes, returning any `pane_size`
    /// bindings to write back to `None`.
    fn reset_divider(
        &mut self,
        layout: &Layout<'_>,
        id: ElementId,
        divider: usize,
    ) -> Vec<Binding<Option<f32>>> {
        if divider + 1 >= self.panes.len() {
            return Vec::new();
        }

        let mut cleared = Vec::new();

        for pane in [self.panes[divider], self.panes[divider + 1]] {
            let slot = pane_slot(layout, id, pane);

            self.preferred.remove(&pane);
            self.remembered.remove(&slot);

            if let Some(given) = self.given.get(&pane) {
                cleared.push(*given);
            }
        }

        cleared
    }

    /// Puts each hidden pane out of sight, right before the next open pane, or past the end where there is none: a pane
    /// that is hidden or shown in an animated change slides there or from there.
    fn place_hidden(&self, layout: &mut Layout<'_>, bounds: Rect, room: f32) {
        let (start, across_start) = match self.axis {
            Axis::Horizontal => (bounds.x, bounds.y),
            Axis::Vertical => (bounds.y, bounds.x),
        };
        let mut edge = start + along(self.axis, bounds.size());

        for pane in self.order.iter().rev() {
            if !self.hidden.contains(pane) {
                edge = span(self.axis, layout.target_of(*pane)).0;

                continue;
            }

            let placed = along(self.axis, layout.target_of(*pane).size());
            let size = if placed > 0.0 {
                placed
            } else {
                let ideal = self.preferred.get(pane).copied();

                ideal
                    .unwrap_or_else(|| {
                        limits(
                            layout,
                            self.axis,
                            *pane,
                            Some(self.across),
                            &self.environment,
                        )
                        .ideal
                    })
                    .min(room.max(0.0))
            };
            let is_last = !self
                .order
                .iter()
                .skip_while(|other| *other != pane)
                .any(|other| self.panes.contains(other));
            let position = if is_last { edge } else { edge - size };
            let origin = match self.axis {
                Axis::Horizontal => Point::new(position, across_start),
                Axis::Vertical => Point::new(across_start, position),
            };

            layout.place(
                *pane,
                origin,
                proposal(self.axis, Some(size), Some(self.across)),
            );
        }
    }

    /// Where `pane` is drawn along the axis, without what reaches past its room: a pane that was given less than the
    /// least it can be is laid out at that least.
    fn drawn(&self, layout: &Layout<'_>, pane: ElementId) -> (f32, f32) {
        let (start, end) = span(self.axis, layout.frame_of(pane));
        let room = self
            .panes
            .iter()
            .position(|open| *open == pane)
            .and_then(|index| self.sizes.get(index));
        let over = room.map_or(0.0, |room| {
            (along(self.axis, layout.target_of(pane).size()) - room).max(0.0)
        });

        (start, (end - over).max(start))
    }

    /// The room between the open panes around `pane` as they are drawn, without the dividers, from its start to its end.
    fn gap(&self, layout: &Layout<'_>, split: Rect, pane: ElementId) -> (f32, f32) {
        let at = self.order.iter().position(|other| *other == pane);
        let (before, after) = self.order.split_at(at.unwrap_or(0));
        let is_open = |other: &&ElementId| **other != pane && self.panes.contains(other);
        let previous = before.iter().rev().find(is_open);
        let next = after.iter().find(is_open);
        let is_hidden = self.hidden.contains(&pane);
        let (mut start, mut end) = span(self.axis, split);

        if let Some(previous) = previous {
            start = self.drawn(layout, *previous).1;

            // There is no divider after the last open pane.
            if !is_hidden || next.is_some() {
                start += self.look.thickness;
            }
        }

        if let Some(next) = next {
            end = self.drawn(layout, *next).0;

            if !is_hidden {
                end -= self.look.thickness;
            }
        }

        (start, end)
    }

    /// The dividers, and how far from its own place each is drawn: at the start of the pane after it, which one that was
    /// made as a pane slides in is not on the way with.
    fn drawn_dividers(&self, layout: &Layout<'_>) -> Vec<(ElementId, Point)> {
        let behind = |id: ElementId| {
            span(self.axis, layout.frame_of(id)).0 - span(self.axis, layout.target_of(id)).0
        };

        self.dividers
            .iter()
            .enumerate()
            .map(|(index, divider)| {
                let by = self
                    .panes
                    .get(index + 1)
                    .map_or(0.0, |pane| behind(*pane) - behind(*divider));

                match self.axis {
                    Axis::Horizontal => (*divider, Point::new(by, 0.0)),
                    Axis::Vertical => (*divider, Point::new(0.0, by)),
                }
            })
            .collect()
    }

    /// What is seen of `pane`: its drawn frame, over the whole of the split view across. One that slides in or out is
    /// seen only between the panes around it. `None` where nothing is.
    fn seen(&self, layout: &Layout<'_>, split: Rect, pane: ElementId) -> Option<Rect> {
        let (mut start, mut end) = self.drawn(layout, pane);
        let slides = self.hidden.contains(&pane)
            || (self.closable.contains_key(&pane) && layout.is_moving(pane));

        if slides {
            let gap = self.gap(layout, split, pane);

            start = start.max(gap.0);
            end = end.min(gap.1);

            if end - start < 0.01 {
                return None;
            }
        }

        Some(match self.axis {
            Axis::Horizontal => Rect::new(start, split.y, end - start, split.height),
            Axis::Vertical => Rect::new(split.x, start, split.width, end - start),
        })
    }

    /// Reads the `pane_visible` and `pane_size` bindings for all panes, and their limits, subscribing to changes.
    /// Returns the open panes, hidden closable panes, and given sizes for all panes.
    fn read_bindings(&mut self, layout: &mut Layout<'_>, all_panes: &[ElementId]) -> PaneBindings {
        self.closable = all_panes
            .iter()
            .filter_map(|pane| Some((*pane, layout.pane_visible(*pane)?)))
            .collect();

        let mut limits = Vec::new();

        self.given = all_panes
            .iter()
            .filter_map(|pane| Some((*pane, layout.pane_size(*pane)?)))
            .map(|(pane, given)| {
                limits.push(given.limits);

                (pane, given.size)
            })
            .collect();

        let mut visibility = HashMap::new();
        let mut given_sizes = Vec::new();

        self.reads.track(|| {
            visibility = self
                .closable
                .iter()
                .map(|(pane, binding)| (*pane, read_visible(*binding)))
                .collect();
            given_sizes = self
                .given
                .iter()
                .map(|(pane, given)| (*pane, read_given_size(*given)))
                .collect();

            // Only to hear of their changes: they are read again where they are used.
            for limits in &limits {
                read_limits(limits, &self.environment);
            }
        });

        let mut open = Vec::with_capacity(all_panes.len());
        let mut hidden = Vec::new();

        for &pane in all_panes {
            if visibility.get(&pane).copied().unwrap_or(true) {
                open.push(pane);
            } else {
                hidden.push(pane);
            }
        }

        PaneBindings {
            open,
            hidden,
            given_sizes,
        }
    }
}

/// What is shared by a divider's handler and its element, which tell whether it is in use.
#[derive(Default)]
struct DividerFlags {
    hovered: Cell<bool>,
    dragging: Cell<bool>,
}

/// The handler of a divider: a press on it starts a drag, and moving drags it.
struct DividerHandler {
    shared: Shared,
    index: usize,
    flags: Rc<DividerFlags>,
    start: f32,
    touch: AxisDragTracker<Point>,
}

impl DividerHandler {
    fn along(&self, point: Point) -> f32 {
        match self.shared.borrow().axis {
            Axis::Horizontal => point.x,
            Axis::Vertical => point.y,
        }
    }

    fn tree_and_id(&self) -> Option<(TreeRef, ElementId)> {
        let state = self.shared.borrow();

        state
            .tree
            .as_ref()
            .and_then(|tree| tree.upgrade())
            .zip(state.id)
    }

    fn begin_drag(&mut self, start_along: f32) {
        self.flags.dragging.set(true);
        self.start = start_along;

        if let Some((tree, id)) = self.tree_and_id() {
            let shared = self.shared.clone();
            let index = self.index;

            tree.layout(|layout| shared.borrow_mut().start_drag(layout, id, index));
        }
    }

    fn apply_drag_move(&self, tree: &TreeRef, id: ElementId, offset: f32) {
        let shared = self.shared.clone();
        let step = tree.layout(|layout| shared.borrow_mut().plan_drag(layout, offset));

        // The app hears of changes with nothing borrowed, as what it does may come back here.
        match step {
            DragStep::None => {}
            DragStep::Resize(written) => {
                tree.invalidate_layout(id);

                for (given, size) in written {
                    given.set(size);
                }
            }
            DragStep::Collapse {
                side,
                target,
                reopen,
                restore_sizes,
            } => {
                if let Some(other) = reopen {
                    other.set(true);
                }

                target.set(false);

                if !untrack(|| read_visible(target)) {
                    shared.borrow_mut().commit_collapse(side);
                    tree.invalidate_layout(id);

                    for (given, size) in restore_sizes {
                        given.set(size);
                    }
                } else {
                    if let Some(other) = reopen
                        && untrack(|| read_visible(other))
                    {
                        shared.borrow_mut().commit_reopen();
                    }

                    let written =
                        tree.layout(|layout| shared.borrow_mut().drag_clamped(layout, offset));

                    tree.invalidate_layout(id);

                    for (given, size) in written {
                        given.set(size);
                    }
                }
            }
            DragStep::Reopen { target } => {
                target.set(true);

                if untrack(|| read_visible(target)) {
                    let written = tree.layout(|layout| {
                        let mut state = shared.borrow_mut();

                        state.commit_reopen();
                        state.drag_clamped(layout, offset)
                    });

                    tree.invalidate_layout(id);

                    for (given, size) in written {
                        given.set(size);
                    }
                }
            }
        }
    }
}

impl EventHandler for DividerHandler {
    fn pointer(&mut self, event: &PointerEvent, _frame: Rect) -> EventResult {
        if event.button != PointerButton::Left && event.kind != PointerKind::Cancel {
            return EventResult::NONE;
        }

        let redraw = EventResult {
            consumed: true,
            redraw: true,
            cancellable: false,
        };

        match event.kind {
            PointerKind::Down => {
                // A double click resets the panes beside the divider to their ideal sizes.
                if event.click_count >= 2 && event.click_count.is_multiple_of(2) {
                    self.flags.dragging.set(false);
                    self.touch.take_pending();
                    self.shared.borrow_mut().active_drag = None;

                    if let Some((tree, id)) = self.tree_and_id() {
                        let shared = self.shared.clone();
                        let index = self.index;
                        let cleared = tree
                            .layout(|layout| shared.borrow_mut().reset_divider(layout, id, index));

                        tree.invalidate_layout(id);

                        for given in cleared {
                            given.set(None);
                        }
                    }

                    return redraw;
                }

                // On touch, defer locking the divider drag until finger motion moves along the
                // split axis, so perpendicular touch scrolling over a divider can still scroll.
                if event.source == PointerSource::Touch {
                    self.touch.begin(event.window_location, event.location);

                    return EventResult {
                        consumed: true,
                        redraw: false,
                        cancellable: true,
                    };
                }

                self.begin_drag(self.along(event.location));

                redraw
            }
            PointerKind::Move => {
                let drag_axis = match self.shared.borrow().axis {
                    Axis::Horizontal => DragAxis::Horizontal,
                    Axis::Vertical => DragAxis::Vertical,
                };

                match self.touch.check_move(event.window_location, drag_axis) {
                    AxisDragUpdate::Pending => {
                        return EventResult {
                            consumed: true,
                            redraw: false,
                            cancellable: true,
                        };
                    }
                    AxisDragUpdate::Locked(_, start_local) => {
                        self.begin_drag(self.along(start_local));
                    }
                    AxisDragUpdate::Idle => {}
                }

                if !self.flags.dragging.get() {
                    return EventResult::NONE;
                }

                let offset = self.along(event.location) - self.start;

                if let Some((tree, id)) = self.tree_and_id() {
                    self.apply_drag_move(&tree, id, offset);
                }

                redraw
            }
            PointerKind::Up | PointerKind::Cancel => {
                let was_dragging = self.flags.dragging.replace(false);
                let was_pending = self.touch.take_pending().is_some();

                if was_dragging {
                    self.shared.borrow_mut().active_drag = None;

                    if let Some((tree, id)) = self.tree_and_id() {
                        tree.invalidate_layout(id);
                    }
                }

                if was_dragging || was_pending {
                    redraw
                } else {
                    EventResult::NONE
                }
            }
            _ => EventResult::NONE,
        }
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        self.flags.hovered.set(inside);

        EventResult {
            redraw: true,
            ..EventResult::NONE
        }
    }

    fn pointer_style(&self, _location: Point) -> PointerStyle {
        match self.shared.borrow().axis {
            Axis::Horizontal => PointerStyle::ResizeHorizontal,
            Axis::Vertical => PointerStyle::ResizeVertical,
        }
    }

    /// The pointer changes at once.
    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(HoverDelay::default())
    }
}

/// A divider: the area around the line that can be grabbed, and the line.
struct DividerElement {
    shared: Shared,
    flags: Rc<DividerFlags>,
    binding: EventBinding,
}

impl ElementKind for DividerElement {
    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        info.hidden = true;
    }

    fn name(&self) -> &'static str {
        "SplitDivider"
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
    }

    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        proposal.replacing_unspecified(Size::default())
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let bounds = layout.frame_of(id);
        let state = self.shared.borrow();
        let look = state.look;
        let active = self.flags.hovered.get() || self.flags.dragging.get();
        let width = if active {
            look.active_thickness
        } else {
            look.thickness
        };

        if width <= 0.0 || bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }

        let color = if active {
            look.active
                .with_opacity(if self.flags.dragging.get() { 0.9 } else { 0.6 })
        } else {
            look.color
        };
        // Position the visible line at the center of the divider's drawn frame so it stays in sync
        // with animated layouts instead of reading target rects saved in `arrange`.
        let line = match state.axis {
            Axis::Horizontal => {
                let middle = bounds.x + bounds.width / 2.0;

                Rect::new(middle - width / 2.0, bounds.y, width, bounds.height)
            }
            Axis::Vertical => {
                let middle = bounds.y + bounds.height / 2.0;

                Rect::new(bounds.x, middle - width / 2.0, bounds.width, width)
            }
        };

        list.commands.push(Command::Rect(RectCommand {
            rect: line,
            radii: CornerRadii::default(),
            fill: ShapeStyle::Color(color),
            border: Color::CLEAR,
            border_width: 0.0,
        }));
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        _: &mut Vec<ElementId>,
    ) -> bool {
        contains(layout.frame_of(id), point)
    }
}

/// Panes with dividers between.
struct SplitElement {
    shared: Shared,
}

impl ElementKind for SplitElement {
    fn name(&self) -> &'static str {
        "Split"
    }

    fn active_children(&self, children: &[ElementId]) -> Vec<ElementId> {
        // What the bindings say now, and not what the last layout read: a view in a pane that opens can
        // ask for focus before the pane has its place.
        let state = self.shared.borrow();

        children
            .iter()
            .copied()
            .filter(|child| {
                state
                    .closable
                    .get(child)
                    .is_none_or(|visible| untrack(|| read_visible(*visible)))
            })
            .collect()
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, offered: ProposedSize) -> Size {
        let (axis, dividers, environment) = {
            let state = self.shared.borrow();

            (
                state.axis,
                state.dividers.clone(),
                state.environment.clone(),
            )
        };
        let panes: Vec<ElementId> = layout
            .layout_children(id)
            .into_iter()
            .filter(|child| !dividers.contains(child))
            .filter(|pane| {
                layout
                    .pane_visible(*pane)
                    .is_none_or(|binding| untrack(|| read_visible(binding)))
            })
            .collect();
        let (offered_along, offered_across) = match axis {
            Axis::Horizontal => (offered.width, offered.height),
            Axis::Vertical => (offered.height, offered.width),
        };
        let lines = if panes.is_empty() {
            0.0
        } else {
            self.shared.borrow().look.thickness * (panes.len() - 1) as f32
        };
        let pane_limits: Vec<Limits> = panes
            .iter()
            .map(|pane| limits(layout, axis, *pane, offered_across, &environment))
            .collect();
        let min_total = pane_limits.iter().map(|l| l.min).sum::<f32>() + lines;
        let max_total = pane_limits.iter().map(|l| l.max).sum::<f32>() + lines;
        let ideal_total = pane_limits.iter().map(|l| l.ideal).sum::<f32>() + lines;
        let along_size = match offered_along {
            Some(0.0) => min_total,
            Some(length) if length.is_infinite() => max_total,
            Some(length) if length.is_finite() => length.max(0.0),
            _ => ideal_total,
        };
        let cross_measure = |layout: &mut Layout<'_>, offer: Option<f32>| {
            panes
                .iter()
                .map(|pane| {
                    let size = layout.size_that_fits(*pane, proposal(axis, None, offer));

                    match axis {
                        Axis::Horizontal => size.height,
                        Axis::Vertical => size.width,
                    }
                })
                .fold(0.0_f32, f32::max)
        };
        let across_size = match offered_across {
            Some(0.0) => cross_measure(layout, Some(0.0)),
            Some(length) if length.is_infinite() => cross_measure(layout, Some(f32::INFINITY)),
            Some(length) if length.is_finite() => {
                let min_across = cross_measure(layout, Some(0.0));

                length.max(min_across)
            }
            _ => cross_measure(layout, None),
        };

        match axis {
            Axis::Horizontal => Size::new(along_size, across_size),
            Axis::Vertical => Size::new(across_size, along_size),
        }
    }

    fn arrange(&mut self, layout: &mut Layout<'_>, id: ElementId, bounds: Rect, _: ProposedSize) {
        let axis = self.shared.borrow().axis;
        let dividers = self.shared.borrow().dividers.clone();
        let all_panes: Vec<ElementId> = layout
            .layout_children(id)
            .into_iter()
            .filter(|child| !dividers.contains(child))
            .collect();
        let across = along(
            match axis {
                Axis::Horizontal => Axis::Vertical,
                Axis::Vertical => Axis::Horizontal,
            },
            bounds.size(),
        );

        let mut state = self.shared.borrow_mut();
        let PaneBindings {
            open: open_panes,
            hidden: hidden_panes,
            given_sizes,
        } = state.read_bindings(layout, &all_panes);

        // A pane that goes is forgotten unless it is closable (its persistent slot keeps its size);
        // a hidden closable pane stays in `all_panes` so it keeps its preferred size too.
        state.preferred.retain(|pane, _| all_panes.contains(pane));
        state.remembered.retain(|slot, _| layout.contains(*slot));
        state.panes = open_panes;
        state.hidden = hidden_panes;
        state.order.clone_from(&all_panes);
        state.across = across;

        for pane in state.panes.clone() {
            let slot = pane_slot(layout, id, pane);

            // If an `If`-wrapped closable pane remounted during an active drag, refresh its handles.
            let given = state.given.get(&pane).copied();
            let closable = state.closable.get(&pane).copied();

            if let Some(drag) = state.active_drag.as_mut() {
                if drag.first_slot == slot {
                    drag.first_pane = pane;
                    drag.first_given = given;
                    drag.first_visible = closable;
                } else if drag.second_slot == slot {
                    drag.second_pane = pane;
                    drag.second_given = given;
                    drag.second_visible = closable;
                }
            }

            if !state.preferred.contains_key(&pane) {
                let initial = if closable.is_some()
                    && let Some(&saved) = state.remembered.get(&slot)
                {
                    saved
                } else {
                    limits(layout, axis, pane, Some(across), &state.environment).ideal
                };

                state.preferred.insert(pane, initial);
            }
        }

        for (pane, size) in given_sizes {
            if !state.panes.contains(&pane) {
                continue;
            }

            let size = size.unwrap_or_else(|| {
                limits(layout, axis, pane, Some(across), &state.environment).ideal
            });

            state.preferred.insert(pane, size);
        }

        let room = along(axis, bounds.size()) - state.lines();
        let sizes = state.resolve(layout, room, Some(across));

        for pane in state.panes.clone() {
            if state.closable.contains_key(&pane)
                && let Some(&size) = state.preferred.get(&pane)
            {
                let slot = pane_slot(layout, id, pane);

                state.remembered.insert(slot, size);
            }
        }

        let thickness = state.look.thickness;
        let needed = state.panes.len().saturating_sub(1);
        let mut position = match axis {
            Axis::Horizontal => bounds.x,
            Axis::Vertical => bounds.y,
        };

        for (index, size) in sizes.iter().enumerate() {
            let rect = match axis {
                Axis::Horizontal => Rect::new(position, bounds.y, *size, bounds.height),
                Axis::Vertical => Rect::new(bounds.x, position, bounds.width, *size),
            };

            layout.place(
                state.panes[index],
                Point::new(rect.x, rect.y),
                proposal(axis, Some(*size), Some(across)),
            );

            position += size;

            if index < needed
                && let Some(divider) = state.dividers.get(index)
            {
                let start = position - GRAB;
                let origin = match axis {
                    Axis::Horizontal => Point::new(start, bounds.y),
                    Axis::Vertical => Point::new(bounds.x, start),
                };

                layout.place(
                    *divider,
                    origin,
                    proposal(axis, Some(thickness + 2.0 * GRAB), Some(across)),
                );

                position += thickness;
            }
        }

        state.place_hidden(layout, bounds, room);

        // Extra dividers kept alive during an active drag collapse to zero size so they stay out of
        // painting and hit testing without losing pointer capture.
        for divider in state.dividers.iter().skip(needed) {
            layout.place(
                *divider,
                Point::default(),
                ProposedSize {
                    width: Some(0.0),
                    height: Some(0.0),
                },
            );
        }

        state.sizes = sizes;

        // There is a divider between each two visible panes: dividers are made and ended outside
        // the layout, except removals wait while a drag is active so capture is never dropped.
        let needs_sync = if state.active_drag.is_some() {
            state.dividers.len() < needed
        } else {
            state.dividers.len() != needed
        };

        if needs_sync {
            drop(state);
            layout.request_sync(id);
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let split_frame = layout.frame_of(id);
        let (seen, dividers) = {
            let state = self.shared.borrow();
            let seen: Vec<(ElementId, Rect)> = state
                .hidden
                .iter()
                .chain(&state.panes)
                .filter_map(|pane| Some((*pane, state.seen(layout, split_frame, *pane)?)))
                .collect();

            (seen, state.drawn_dividers(layout))
        };

        for (pane, clip) in seen {
            let mut inside = list.scratch();

            layout.paint(pane, &mut inside);
            list.absorb(&inside);
            list.hold_rings_of(&mut inside, clip, Point::default());
            list.commands.push(Command::Clip(Clip {
                rect: clip,
                radii: CornerRadii::default(),
                children: inside.commands,
            }));
        }

        // A pane that is going is drawn where it is, uncut, behind the dividers.
        layout.paint_exiting(id, list);

        // The dividers are over the panes, which they reach into.
        for (divider, by) in dividers {
            let mut line = list.scratch();

            layout.paint(divider, &mut line);
            list.absorb(&line);
            translate(&mut line.commands, by.x, by.y);
            list.commands.append(&mut line.commands);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let split_frame = layout.frame_of(id);
        let (panes, dividers) = {
            let state = self.shared.borrow();
            let panes: Vec<(ElementId, Rect)> = state
                .panes
                .iter()
                .filter_map(|pane| Some((*pane, state.seen(layout, split_frame, *pane)?)))
                .collect();

            (panes, state.dividers.clone())
        };

        for divider in dividers {
            if layout.hit_test(divider, point, path) {
                return true;
            }
        }

        panes
            .into_iter()
            .any(|(pane, seen)| contains(seen, point) && layout.hit_test(pane, point, path))
    }
}

struct SplitNode {
    axis: Axis,
    panes: Vec<View>,
    options: SplitViewOptions,
}

impl ViewNode for SplitNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let look = DividerLook {
            thickness: self.options.thickness.max(0.0),
            active_thickness: self.options.active_thickness,
            color: Color::CLEAR,
            active: Color::CLEAR,
        };
        // The sizes that panes were given are read as they are laid out: when one changes, they are laid out again.
        let element: Rc<Cell<Option<ElementId>>> = Rc::default();
        let (tree, slot) = (context.tree().downgrade(), element.clone());
        let reads = tracker(move || {
            if let (Some(id), Some(tree)) = (slot.get(), tree.upgrade()) {
                tree.invalidate_layout(id);
            }
        });
        let shared: Shared = Rc::new(RefCell::new(SplitState {
            axis: self.axis,
            look,
            order: Vec::new(),
            panes: Vec::new(),
            hidden: Vec::new(),
            dividers: Vec::new(),
            preferred: HashMap::new(),
            remembered: HashMap::new(),
            given: HashMap::new(),
            closable: HashMap::new(),
            reads,
            sizes: Vec::new(),
            active_drag: None,
            across: 0.0,
            id: None,
            tree: Some(context.tree().downgrade()),
            environment: context.environment().clone(),
        }));
        let id = context.tree().insert(SplitElement {
            shared: shared.clone(),
        });

        shared.borrow_mut().id = Some(id);
        element.set(Some(id));

        // The look of the dividers follows the environment.
        context.bind_as(
            id,
            "divider",
            self.options.divider.clone(),
            |element: &mut SplitElement, color| {
                element.shared.borrow_mut().look.color = color;

                Change::Paint
            },
        );
        context.bind_as(
            id,
            "active_divider",
            self.options.active_divider.clone().unwrap_or_else(|| {
                Prop::from_environment(|environment| environment.get::<TintKey>())
            }),
            |element: &mut SplitElement, color| {
                element.shared.borrow_mut().look.active = color;

                Change::Paint
            },
        );

        crate::view::update::watch_owned_children(context, id);

        for pane in &self.panes {
            let pane = pane.lower_owned(context);

            context.tree().attach(id, pane);
        }

        // Dividers are made, or ended, after a layout that finds there are too few or too many.
        let tree = context.tree().downgrade();
        let weak = Rc::downgrade(&shared);

        context.tree().register_sync(
            id,
            Rc::new(move || {
                if let (Some(shared), Some(tree)) = (weak.upgrade(), tree.upgrade()) {
                    let environment = shared.borrow().environment.clone();

                    fit_dividers(&tree, id, &shared, &environment);
                }
            }),
        );

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<SplitNode>()) else {
            return false;
        };

        if self.axis != old.axis || self.panes.len() != old.panes.len() {
            return false;
        }

        let Some(shared) = context
            .tree()
            .with_kind_mut(id, |element: &mut SplitElement| element.shared.clone())
        else {
            return false;
        };

        let (dividers, thickness_changed, active_changed) = {
            let mut s = shared.borrow_mut();
            let thickness = self.options.thickness.max(0.0);
            let active_thickness = self.options.active_thickness;
            let thickness_changed = s.look.thickness.to_bits() != thickness.to_bits();
            let active_changed = s.look.active_thickness.to_bits() != active_thickness.to_bits();

            s.look.thickness = thickness;
            s.look.active_thickness = active_thickness;
            s.environment = context.environment().clone();

            (s.dividers.clone(), thickness_changed, active_changed)
        };

        let pane_elements: Vec<ElementId> = context
            .tree()
            .children(id)
            .into_iter()
            .filter(|child| !dividers.contains(child))
            .collect();

        if pane_elements.len() != self.panes.len() {
            return false;
        }

        for divider in &dividers {
            let env = context.environment().clone();

            context
                .tree()
                .with_kind_mut(*divider, |element: &mut DividerElement| {
                    element.binding.environment = env;
                });
        }

        if thickness_changed {
            context.tree().invalidate_layout(id);
        } else if active_changed {
            context.tree().invalidate_paint(id);
        }

        let mut ok =
            context.rebind::<SplitElement, Color>(id, "divider", self.options.divider.clone());
        ok &= context.rebind::<SplitElement, Color>(
            id,
            "active_divider",
            self.options.active_divider.clone().unwrap_or_else(|| {
                Prop::from_environment(|environment| environment.get::<TintKey>())
            }),
        );

        if !ok {
            return false;
        }

        for ((new_pane, old_pane), pane_el) in self.panes.iter().zip(&old.panes).zip(pane_elements)
        {
            let slot = context
                .tree()
                .children(id)
                .iter()
                .position(|child| *child == pane_el);

            new_pane.update_child(old_pane, id, pane_el, context);

            // Preserve user-dragged preferred size if the pane replaced its root element.
            if let Some(next_el) =
                slot.and_then(|idx| context.tree().children(id).get(idx).copied())
                && next_el != pane_el
            {
                let mut s = shared.borrow_mut();

                if let Some(size) = s.preferred.remove(&pane_el) {
                    s.preferred.insert(next_el, size);
                }

                if let Some(size) = s.remembered.remove(&pane_el) {
                    s.remembered.insert(next_el, size);
                }

                if let Some(drag) = s.active_drag.as_mut() {
                    if drag.first_pane == pane_el {
                        drag.first_pane = next_el;
                    }

                    if drag.first_slot == pane_el {
                        drag.first_slot = next_el;
                    }

                    if drag.second_pane == pane_el {
                        drag.second_pane = next_el;
                    }

                    if drag.second_slot == pane_el {
                        drag.second_slot = next_el;
                    }
                }
            }
        }

        true
    }
}

/// Makes or ends dividers until there is one between each two panes.
fn fit_dividers(tree: &TreeRef, id: ElementId, shared: &Shared, environment: &EnvironmentValues) {
    let (wanted, dragging) = {
        let state = shared.borrow();

        (
            state.panes.len().saturating_sub(1),
            state.active_drag.is_some(),
        )
    };

    loop {
        let have = shared.borrow().dividers.len();

        if have == wanted || (dragging && have > wanted) {
            break;
        }

        if have > wanted {
            let divider = shared.borrow_mut().dividers.pop();

            if let Some(divider) = divider {
                tree.remove(divider);
            }

            continue;
        }

        let flags = Rc::new(DividerFlags::default());
        let binding = EventBinding {
            handler: handler_ref(DividerHandler {
                shared: shared.clone(),
                index: have,
                flags: flags.clone(),
                start: 0.0,
                touch: AxisDragTracker::default(),
            }),
            enabled: true,
            filtered: false,
            environment: environment.clone(),
        };
        let divider = tree.insert(DividerElement {
            shared: shared.clone(),
            flags,
            binding,
        });

        tree.attach(id, divider);
        shared.borrow_mut().dividers.push(divider);
    }

    tree.invalidate_layout(id);
}

/// Says what size a view keeps as a pane.
pub(crate) struct PaneSizeModifier(pub(crate) PaneSize);

impl LayoutModifier for PaneSizeModifier {
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> Size {
        content.size_that_fits(layout, proposal)
    }

    fn place(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        content: LayoutChild,
    ) {
        content.place(layout, Point::new(bounds.x, bounds.y), proposal);
    }

    fn pane_size(&self) -> Option<PaneSize> {
        Some(self.0.clone())
    }
}

/// Says whether a view shows as a closable pane.
pub(crate) struct PaneVisibleModifier(pub(crate) Binding<bool>);

impl LayoutModifier for PaneVisibleModifier {
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> Size {
        content.size_that_fits(layout, proposal)
    }

    fn place(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        content: LayoutChild,
    ) {
        content.place(layout, Point::new(bounds.x, bounds.y), proposal);
    }

    fn pane_visible(&self) -> Option<Binding<bool>> {
        Some(self.0)
    }
}

macro_rules! split_view {
    ($name:ident, $axis:expr, $doc:literal) => {
        #[doc = $doc]
        #[derive(Default)]
        pub struct $name {
            panes: Vec<View>,
            options: SplitViewOptions,
        }

        #[crate::dot_helpers]
        impl $name {
            pub fn new() -> Self {
                Self::default()
            }

            /// Adds a pane after the others.
            pub fn pane(mut self, pane: impl IntoView) -> Self {
                self.panes.push(pane.into_view());

                self
            }

            pub fn options(mut self, options: SplitViewOptions) -> Self {
                self.options = options;

                self
            }

            /// How the dividers look: `.dividers(|o| o.divider(Color::CLEAR).thickness(0))`.
            pub fn dividers(
                mut self,
                options: impl FnOnce(SplitViewOptions) -> SplitViewOptions,
            ) -> Self {
                self.options = options(self.options);

                self
            }
        }

        impl IntoView for $name {
            fn into_view(self) -> View {
                View::new(SplitNode {
                    axis: $axis,
                    panes: self.panes,
                    options: self.options,
                })
            }
        }

        impl BasicView for $name {}
    };
}

split_view!(
    HSplitView,
    Axis::Horizontal,
    "Panes from left to right, with a divider between each two that can be dragged. A pane is at \
     its ideal size at first, and then where it was dragged; what the window gains or loses goes \
     to the pane with the highest layout priority, and to the last of equals, up to what it can \
     be. [`Placement::pane_size`](crate::Placement::pane_size) reads and sets the size of a pane."
);
split_view!(
    VSplitView,
    Axis::Vertical,
    "Panes from top to bottom: like [`HSplitView`], turned."
);
