//! Transitions: what a view does as it comes into a view that is changing or goes out of it.

use crate::graphics::paint::{DisplayList, append_faded, scaled, translate};
use crate::layout::Layout;
use crate::tree::{ElementId, ElementKind, TreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_animation::{Animated, Animation, ImplicitAnimation, Transition};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::{Binding, State, effect};
use std::rc::Rc;

/// The element of a view that has a transition. It lays out as what is inside it, and draws it as the
/// transition says while it comes in or goes out.
pub(crate) struct TransitionElement {
    transition: Transition,
    /// 0 is out and 1 is in.
    progress: Animated<f32>,
    removing: bool,
}

impl TransitionElement {
    fn new(transition: Transition) -> Self {
        Self {
            transition,
            progress: Animated::new(1.0),
            removing: false,
        }
    }
}

impl ElementKind for TransitionElement {
    fn name(&self) -> &'static str {
        "Transition"
    }

    fn exit_finished(&self) -> Option<bool> {
        Some(self.removing && !self.progress.animating())
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        layout
            .children(id)
            .first()
            .map_or(Size::default(), |content| {
                layout.size_that_fits(*content, proposal)
            })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(content) = layout.children(id).first().copied() {
            layout.place(content, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn grid_cell(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> crate::stacks::grid_view::GridCell {
        layout
            .children(id)
            .first()
            .copied()
            .map_or_else(Default::default, |content| layout.grid_cell(content))
    }

    fn pane_size(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
    ) -> Option<elg_reactive::Binding<Option<f32>>> {
        layout
            .children(id)
            .first()
            .copied()
            .and_then(|content| layout.pane_size(content))
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        layout
            .children(id)
            .first()
            .map_or(0.0, |content| layout.layout_priority(*content))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        layout
            .children(id)
            .first()
            .map_or(0.0, |content| layout.z_index(*content))
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        layout
            .children(id)
            .first()
            .is_some_and(|content| layout.is_spacer(*content))
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let Some(content) = layout.children(id).first().copied() else {
            return;
        };
        let progress = self.progress.current();

        if self.progress.animating() {
            list.animating = true;
        } else if self.removing {
            // It is over: whatever holds it takes it away after the layout, which needs a frame.
            if let Some(holder) = layout.parent_of(id) {
                layout.request_sync(holder);
            }

            list.animating = true;
        }

        if progress >= 1.0 && !self.removing {
            layout.paint(content, list);

            return;
        }

        let bounds = layout.frame_of(id);
        let pose = self.transition.pose(progress, self.removing, bounds.size());
        let mut inside = list.scratch();

        layout.paint(content, &mut inside);
        inside.draw_rings();
        list.absorb(&inside);

        let mut commands = inside.commands;

        // Scaled about its anchor, then moved.
        let pivot = Point::new(
            bounds.x + bounds.width * pose.anchor_x,
            bounds.y + bounds.height * pose.anchor_y,
        );

        if (pose.scale - 1.0).abs() > f32::EPSILON {
            scaled(&mut commands, pose.scale, pivot);
        }

        translate(&mut commands, pose.x, pose.y);
        append_faded(list, commands, pose.opacity);
    }

    /// What is leaving takes no input.
    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        !self.removing
            && layout
                .children(id)
                .first()
                .copied()
                .is_some_and(|content| layout.hit_test(content, point, path))
    }
}

impl TreeRef {
    /// Wraps `element` in a transition, unless it is one, and returns what is to be attached.
    pub(crate) fn with_transition(&self, element: ElementId, default: Transition) -> ElementId {
        // What takes no place of its own (an empty view, a branch) has nothing to animate.
        if self.is_transition(element) || self.is_flattened(element) {
            return element;
        }

        let wrapper = self.insert(TransitionElement::new(default));

        self.attach(wrapper, element);

        wrapper
    }

    fn is_flattened(&self, id: ElementId) -> bool {
        self.is_flattened_by_layouts(id)
    }

    pub(crate) fn is_transition(&self, id: ElementId) -> bool {
        self.with_kind_mut::<TransitionElement, _>(id, |_| ())
            .is_some()
    }

    /// Whether the element is a transition that finished leaving.
    pub(crate) fn exit_is_over(&self, id: ElementId) -> bool {
        self.with_kind_mut::<TransitionElement, _>(id, |element| {
            element.removing && !element.progress.animating()
        })
        .unwrap_or(true)
    }

    /// The element comes in with `animation`; with none it is there at once.
    pub(crate) fn transition_in(&self, id: ElementId, animation: Option<&Animation>) {
        if let Some(animation) = animation {
            self.with_kind_mut::<TransitionElement, _>(id, |element| {
                element.progress.set(0.0, None);
                element.progress.set(1.0, Some(animation));
            });
            self.invalidate_paint(id);
        }
    }

    /// The element starts to leave with `animation`. False when there is nothing to animate: it is
    /// not a transition, or there is no animation, and it is to be removed now.
    pub(crate) fn transition_out(&self, id: ElementId, animation: Option<&Animation>) -> bool {
        let Some(animation) = animation else {
            return false;
        };
        let started = self.with_kind_mut::<TransitionElement, _>(id, |element| {
            element.removing = true;
            element.progress.set(0.0, Some(animation));
        });

        if started.is_some() {
            // End child owned scopes immediately while the element animates out.
            self.end_subtree_scopes(id);
        }

        self.invalidate_paint(id);

        started.is_some()
    }
}

struct TransitionNode {
    content: View,
    transition: Transition,
}

impl ViewNode for TransitionNode {
    fn same_as(&self, other: &dyn ViewNode) -> bool {
        other
            .as_any()
            .and_then(|other| other.downcast_ref::<TransitionNode>())
            .is_some_and(|other| {
                self.transition == other.transition && self.content.same_as(&other.content)
            })
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    /// The transition is how the element comes and goes, which an element that is shown has done: only the
    /// content is updated, and a transition that changed makes it again.
    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        old.as_any()
            .and_then(|old| old.downcast_ref::<TransitionNode>())
            .filter(|old| old.transition == self.transition)
            .is_some_and(|old| {
                crate::view::update::update_only_child(&self.content, &old.content, id, context)
            })
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context
            .tree()
            .insert(TransitionElement::new(self.transition));

        crate::view::update::watch_owned_children(context, id);

        let content = self.content.lower_owned(context);

        context.tree().attach(id, content);

        id
    }
}

/// What a view does as it comes in and goes out.
#[crate::dot_helpers]
pub trait TransitionExt: IntoView + Sized {
    /// How this view comes in and goes out of a view that changes, inside `with_animation`.
    fn transition(self, transition: impl Into<Transition>) -> View {
        let transition = transition.into();

        View::new(TransitionNode {
            content: self.into_view(),
            transition,
        })
    }
}

impl<V: IntoView> TransitionExt for V {}

struct LayoutAnimationNode {
    content: View,
    animates: bool,
}

// TODO(update): update in place (`ViewNode::update`): rebind the animation and the value it watches, and update the
// content. Until then it is made again where its view changes.
impl ViewNode for LayoutAnimationNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let content = self.content.lower(context);

        context
            .tree()
            .set_animates_layout(content, Some(self.animates));

        content
    }
}

/// Whether the layout of a view glides when it is animated.
#[crate::dot_helpers]
pub trait LayoutAnimationExt: IntoView + Sized {
    /// With `false`, this view and what is inside it are placed at once when the layout around
    /// them is animated; what they do by themselves, as transitions and offsets, still animates.
    fn animates_layout(self, animates: bool) -> View {
        View::new(LayoutAnimationNode {
            content: self.into_view(),
            animates,
        })
    }
}

impl<V: IntoView> LayoutAnimationExt for V {}

/// What an `animation` modifier watches: a state, a binding or a function of values. It is read
/// where the modifier is made, and a change of what it gives, from one read to the next, is what
/// makes the animation fire.
pub trait AnimationValue: 'static {
    /// Reads the value, tracked, and says whether it is not what it was at the read before.
    fn into_watcher(self) -> Box<dyn FnMut() -> bool>;
}

/// Remembers what `read` gave, and says whether it gives another.
fn watching<T: PartialEq + 'static>(read: impl Fn() -> T + 'static) -> Box<dyn FnMut() -> bool> {
    let mut last: Option<T> = None;

    Box::new(move || {
        let value = read();
        let changed = last.as_ref().is_some_and(|before| *before != value);

        last = Some(value);

        changed
    })
}

impl<T: Clone + PartialEq + 'static> AnimationValue for State<T> {
    fn into_watcher(self) -> Box<dyn FnMut() -> bool> {
        watching(move || self.get())
    }
}

impl<T: Clone + PartialEq + 'static> AnimationValue for Binding<T> {
    fn into_watcher(self) -> Box<dyn FnMut() -> bool> {
        watching(move || self.get())
    }
}

/// A value that a function gives.
#[derive(Clone)]
pub struct Watch<F>(pub F);

impl<T: PartialEq + 'static, F: Fn() -> T + 'static> AnimationValue for Watch<F> {
    fn into_watcher(self) -> Box<dyn FnMut() -> bool> {
        watching(self.0)
    }
}

struct ImplicitAnimationNode {
    content: View,
    animation: Animation,
    make: Rc<dyn Fn() -> Box<dyn FnMut() -> bool>>,
}

// TODO(update): update in place (`ViewNode::update`): rebind the animation and the value it watches, and update the
// content. Until then it is made again where its view changes.
impl ViewNode for ImplicitAnimationNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let implicit = Rc::new(ImplicitAnimation::new(self.animation.clone()));
        let fired = implicit.clone();
        let mut watcher = (self.make)();

        // Read once now, so that the first change is a change from something.
        effect(move || {
            if watcher() {
                fired.fire();
            }
        });

        let content = self.content.lower(context);

        context.tree().set_implicit_animation(content, implicit);

        content
    }
}

/// Animation of what a change of a value moves.
#[crate::dot_helpers]
pub trait ImplicitAnimationExt: IntoView + Sized {
    /// When `watching` (a `State`, a `Binding`, or `Watch(|| value)`) changes, what is placed
    /// somewhere else by that update inside this view moves there with `animation`, and the opacity,
    /// offset, blur, filters, rotation, scale, fills, strokes and text colours bound inside it glide
    /// to their new values, with no `with_animation` around the change. A layout that is animated by
    /// `with_animation` keeps its own animation. What is outside this view is not reached.
    fn animation(
        self,
        animation: impl Into<Animation>,
        watching: impl AnimationValue + Clone,
    ) -> View {
        let animation = animation.into();

        View::new(ImplicitAnimationNode {
            content: self.into_view(),
            animation,
            make: Rc::new(move || watching.clone().into_watcher()),
        })
    }
}

impl<V: IntoView> ImplicitAnimationExt for V {}
