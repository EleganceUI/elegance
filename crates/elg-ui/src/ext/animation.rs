//! The modifiers that move a view.

use crate::ext::ModifierFn;
use crate::graphics::keyframes::{KeyframeAnimatorOptions, TriggerMode, keyframed};
use crate::layout::matched_geometry::{MatchedGeometryNode, MatchedGeometryOptions, Namespace};
use crate::view::transition::{
    AnimationValue, ImplicitAnimationNode, LayoutAnimationNode, MakeWatcher,
};
use crate::{IntoProp, ItemKey, View};
use elg_animation::{Animation, KeyframeTimeline};
use std::rc::Rc;

/// Animations of the changes of a view, keyframes, and geometry that two views share.
#[crate::modifier_family(add_animation)]
pub trait AnimationExt<Out = Self>: Sized {
    /// Takes one modifier: the only method that an implementation by hand has. The others are made of it.
    fn add_animation(self, modifier: impl ModifierFn) -> Out;

    /// When `watching` (a `State`, a `Binding`, or `Watch(|| value)`) changes, what is placed
    /// somewhere else by that update inside this view moves there with `animation`, and the opacity,
    /// offset, blur, filters, rotation, scale, fills, strokes and text colours bound inside it glide
    /// to their new values, with no `with_animation` around the change. A layout that is animated by
    /// `with_animation` keeps its own animation. What is outside this view is not reached.
    fn animation(
        self,
        animation: impl Into<Animation>,
        watching: impl AnimationValue + Clone,
    ) -> Out {
        let animation = animation.into();
        let make: MakeWatcher = Rc::new(move || watching.clone().into_watcher());

        self.add_animation(move |content| {
            View::new(ImplicitAnimationNode {
                content,
                animation,
                make,
            })
        })
    }

    /// With `false`, this view and what is inside it are placed at once when the layout around
    /// them is animated; what they do by themselves, as transitions and offsets, still animates.
    fn animates_layout(self, animates: bool) -> Out {
        self.add_animation(move |content| View::new(LayoutAnimationNode { content, animates }))
    }

    /// Plays `timeline` once on mount. Pass `repeating: true`, `autoreverses: true`, `delay: ...`,
    /// or `anchor: ...` in `elg!`, or use [`keyframe_animator_with`](Self::keyframe_animator_with).
    fn keyframe_animator(self, timeline: KeyframeTimeline) -> Out {
        self.keyframe_animator_with(timeline, |options| options)
    }

    /// Plays `timeline` on mount with custom [`KeyframeAnimatorOptions`].
    fn keyframe_animator_with(
        self,
        timeline: KeyframeTimeline,
        options: impl FnOnce(KeyframeAnimatorOptions) -> KeyframeAnimatorOptions,
    ) -> Out {
        let options = options(KeyframeAnimatorOptions::default());

        self.add_animation(keyframed(timeline, options, TriggerMode::AutoPlay))
    }

    /// Replays `timeline` from the start whenever `trigger` changes.
    fn keyframe_animator_on(
        self,
        timeline: KeyframeTimeline,
        trigger: impl AnimationValue + Clone,
    ) -> Out {
        self.keyframe_animator_on_with(timeline, trigger, |options| options)
    }

    /// Replays `timeline` from the start whenever `trigger` changes, with custom options.
    fn keyframe_animator_on_with(
        self,
        timeline: KeyframeTimeline,
        trigger: impl AnimationValue + Clone,
        options: impl FnOnce(KeyframeAnimatorOptions) -> KeyframeAnimatorOptions,
    ) -> Out {
        let options = options(KeyframeAnimatorOptions::default());
        let mode = TriggerMode::OnChange(Rc::new(move || trigger.clone().into_watcher()));

        self.add_animation(keyframed(timeline, options, mode))
    }

    /// Plays `timeline` while `active` is `true` and resets to neutral when `false`.
    fn keyframe_animator_when(
        self,
        timeline: KeyframeTimeline,
        active: impl IntoProp<bool>,
    ) -> Out {
        self.keyframe_animator_when_with(timeline, active, |options| options)
    }

    /// Plays `timeline` while `active` is `true` with custom options.
    fn keyframe_animator_when_with(
        self,
        timeline: KeyframeTimeline,
        active: impl IntoProp<bool>,
        options: impl FnOnce(KeyframeAnimatorOptions) -> KeyframeAnimatorOptions,
    ) -> Out {
        let options = options(KeyframeAnimatorOptions::default());
        let mode = TriggerMode::WhileActive(active.into_prop());

        self.add_animation(keyframed(timeline, options, mode))
    }

    /// Matches this view's geometry with other views sharing `id` in `namespace` using the default
    /// options ([`MatchedGeometryProperties::Frame`](crate::MatchedGeometryProperties::Frame), [`UnitPoint::CENTER`](elg_paint::UnitPoint::CENTER), `is_source: true`).
    fn matched_geometry(self, id: impl IntoProp<ItemKey>, namespace: impl Into<Namespace>) -> Out {
        self.matched_geometry_with(id, namespace, |options| options)
    }

    /// Matches this view's geometry with customized [`MatchedGeometryOptions`].
    fn matched_geometry_with(
        self,
        id: impl IntoProp<ItemKey>,
        namespace: impl Into<Namespace>,
        options: impl FnOnce(MatchedGeometryOptions) -> MatchedGeometryOptions,
    ) -> Out {
        let id = id.into_prop();
        let namespace = namespace.into();
        let options = options(MatchedGeometryOptions::default());

        self.add_animation(move |content| {
            View::new(MatchedGeometryNode {
                content,
                id,
                namespace,
                options,
            })
        })
    }
}
