//! Transitions: how a view looks while it is being inserted or removed.

use elg_core::Number;
use elg_geometry::{Alignment, Edges, HorizontalAlignment, Size, VerticalAlignment};

/// How far the page below goes, in its own width, while another slides over it.
const BELOW_A_PAGE_SHIFT: f32 = 0.3;
/// How dark the page below is once it is covered.
const BELOW_A_PAGE_DIM: f32 = 0.08;

/// How a view looks while it is away, or at one moment on its way: what a [`Transition`] is made of. It is in place where
/// nothing is set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Opacity, 0 to 1.
    pub opacity: f32,
    /// Horizontal scale factor around the anchor.
    pub scale_x: f32,
    /// Vertical scale factor around the anchor.
    pub scale_y: f32,
    /// Clockwise turn around the anchor, in degrees.
    pub rotation: f32,
    /// Radius of a blur, in points.
    pub blur: f32,
    /// Added to the brightness: -1 is black, 1 white.
    pub brightness: f32,
    /// Horizontal offset in points.
    pub x: f32,
    /// Vertical offset in points.
    pub y: f32,
    /// Horizontal offset in widths of the view, to the right.
    pub slide_x: f32,
    /// Vertical offset in heights of the view, down.
    pub slide_y: f32,
    /// What scaling and turning are around, 0 (leading) to 1 (trailing).
    pub anchor_x: f32,
    /// What scaling and turning are around, 0 (top) to 1 (bottom).
    pub anchor_y: f32,
    /// Where the view is in front of or behind those beside it for as long as it is on its way, as the modifier of this
    /// name says of one in place.
    pub z_index: f32,
}

impl Default for Pose {
    /// The view in place: opaque, not scaled, turned or moved.
    fn default() -> Self {
        Self {
            opacity: 1.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            blur: 0.0,
            brightness: 0.0,
            x: 0.0,
            y: 0.0,
            slide_x: 0.0,
            slide_y: 0.0,
            anchor_x: 0.5,
            anchor_y: 0.5,
            z_index: 0.0,
        }
    }
}

#[eleganceui_macros::dot_helpers]
impl Pose {
    /// Opacity, 0 to 1.
    pub fn opacity(mut self, opacity: impl Number) -> Self {
        self.opacity = opacity.to_f32();

        self
    }

    /// The size, as a factor of the one in place.
    pub fn scale(self, scale: impl Number) -> Self {
        self.scale_x(scale).scale_y(scale)
    }

    /// The width, as a factor of the one in place.
    pub fn scale_x(mut self, scale: impl Number) -> Self {
        self.scale_x = scale.to_f32();

        self
    }

    /// The height, as a factor of the one in place.
    pub fn scale_y(mut self, scale: impl Number) -> Self {
        self.scale_y = scale.to_f32();

        self
    }

    /// Turned clockwise by this many degrees.
    pub fn rotation(mut self, degrees: impl Number) -> Self {
        self.rotation = degrees.to_f32();

        self
    }

    /// Blurred with a radius in points.
    pub fn blur(mut self, radius: impl Number) -> Self {
        self.blur = radius.to_f32();

        self
    }

    /// Darker below 0 and brighter above: -1 is black, 1 white.
    pub fn brightness(mut self, amount: impl Number) -> Self {
        self.brightness = amount.to_f32();

        self
    }

    /// Moved to the right, in points.
    pub fn x(mut self, points: impl Number) -> Self {
        self.x = points.to_f32();

        self
    }

    /// Moved down, in points.
    pub fn y(mut self, points: impl Number) -> Self {
        self.y = points.to_f32();

        self
    }

    /// Moved by its whole width or height, to beyond where the given edges are. Opposite edges cancel.
    pub fn slide_to(mut self, edges: impl Into<Edges>) -> Self {
        let edges = edges.into();
        let towards = |start, end| {
            let is = |edge| if edges.contains(edge) { 1.0 } else { 0.0 };

            is(end) - is(start)
        };

        self.slide_x = towards(Edges::LEADING, Edges::TRAILING);
        self.slide_y = towards(Edges::TOP, Edges::BOTTOM);

        self
    }

    /// Moved to the right by a share of its width: 1 is all of it, and -0.3 is a third to the left.
    pub fn slide_x(mut self, widths: impl Number) -> Self {
        self.slide_x = widths.to_f32();

        self
    }

    /// Moved down by a share of its height.
    pub fn slide_y(mut self, heights: impl Number) -> Self {
        self.slide_y = heights.to_f32();

        self
    }

    /// What it is scaled and turned around: its center where nothing is said.
    pub fn anchor(mut self, anchor: impl Into<Alignment>) -> Self {
        let anchor = anchor.into();

        self.anchor_x = match anchor.horizontal {
            HorizontalAlignment::Leading => 0.0,
            HorizontalAlignment::Center => 0.5,
            HorizontalAlignment::Trailing => 1.0,
        };
        self.anchor_y = match anchor.vertical {
            VerticalAlignment::Top => 0.0,
            VerticalAlignment::Center => 0.5,
            VerticalAlignment::Bottom
            | VerticalAlignment::FirstTextBaseline
            | VerticalAlignment::LastTextBaseline => 1.0,
        };

        self
    }

    /// In front of the views beside it above 0, and behind them below, for as long as it is on its way.
    pub fn z_index(mut self, z_index: impl Number) -> Self {
        self.z_index = z_index.to_f32();

        self
    }
}

impl Pose {
    fn merged(a: Pose, b: Pose) -> Pose {
        let b_anchored = b.anchor_x != 0.5 || b.anchor_y != 0.5;
        let anchor = if b_anchored { b } else { a };

        Pose {
            opacity: a.opacity * b.opacity,
            scale_x: a.scale_x * b.scale_x,
            scale_y: a.scale_y * b.scale_y,
            rotation: a.rotation + b.rotation,
            blur: a.blur + b.blur,
            brightness: a.brightness + b.brightness,
            x: a.x + b.x,
            y: a.y + b.y,
            slide_x: a.slide_x + b.slide_x,
            slide_y: a.slide_y + b.slide_y,
            anchor_x: anchor.anchor_x,
            anchor_y: anchor.anchor_y,
            z_index: a.z_index + b.z_index,
        }
    }

    fn negated_motion(self) -> Pose {
        Pose {
            rotation: -self.rotation,
            x: -self.x,
            y: -self.y,
            slide_x: -self.slide_x,
            slide_y: -self.slide_y,
            ..self
        }
    }

    fn has_motion(&self) -> bool {
        let in_place = Pose::default();

        (self.scale_x - 1.0).abs() > f32::EPSILON
            || (self.scale_y - 1.0).abs() > f32::EPSILON
            || (self.rotation, self.x, self.y, self.slide_x, self.slide_y)
                != (
                    in_place.rotation,
                    in_place.x,
                    in_place.y,
                    in_place.slide_x,
                    in_place.slide_y,
                )
    }

    /// Between this one and the view in place, of which it has gone `progress`. The way may go past its end.
    fn toward_place(&self, progress: f32) -> Pose {
        let in_place = Pose::default();
        let at = |away: f32, there: f32| away + (there - away) * progress;

        Pose {
            opacity: at(self.opacity, in_place.opacity),
            scale_x: at(self.scale_x, in_place.scale_x),
            scale_y: at(self.scale_y, in_place.scale_y),
            rotation: at(self.rotation, in_place.rotation),
            blur: at(self.blur, in_place.blur).max(0.0),
            brightness: at(self.brightness, in_place.brightness),
            x: at(self.x, in_place.x),
            y: at(self.y, in_place.y),
            slide_x: at(self.slide_x, in_place.slide_x),
            slide_y: at(self.slide_y, in_place.slide_y),
            ..*self
        }
    }
}

/// The look of a view as it appears and as it disappears.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Transition {
    insertion: Pose,
    removal: Pose,
}

impl Transition {
    /// The view comes from the look that `away` gives it, and goes back to that:
    ///
    /// ```
    /// # use elg_animation::Transition;
    /// let turned = Transition::new(|away| away.opacity(0).rotation(-8).blur(6));
    /// ```
    ///
    /// For another look on the way out, put two of them together with [`asymmetric`](Self::asymmetric).
    pub fn new(away: impl FnOnce(Pose) -> Pose) -> Self {
        let away = away(Pose::default());

        Self {
            insertion: away,
            removal: away,
        }
    }

    /// No change: the view appears and disappears in place.
    pub fn identity() -> Self {
        Self::default()
    }

    /// Fades in and out.
    pub fn opacity() -> Self {
        Self::new(|away| away.opacity(0))
    }

    /// Grows from and shrinks to `from` times its size, around `anchor`.
    pub fn scale(from: f32, anchor: Alignment) -> Self {
        Self::new(|away| away.scale(from).anchor(anchor))
    }

    /// Moves in from and out to a fixed offset, in points.
    pub fn offset(x: f32, y: f32) -> Self {
        Self::new(|away| away.x(x).y(y))
    }

    /// Slides in from and out to the given edges. Opposite edges cancel.
    pub fn slide_to(edges: Edges) -> Self {
        Self::new(|away| away.slide_to(edges))
    }

    /// Slides in from the leading edge and out through the trailing one.
    pub fn slide() -> Self {
        Self::asymmetric(
            Self::slide_to(Edges::LEADING),
            Self::slide_to(Edges::TRAILING),
        )
    }

    /// Slides in from the trailing edge over the view that goes, which moves a little the other way and dims: how one
    /// page follows another. [`reversed`](Self::reversed) is the way back. Give it to both views.
    ///
    /// The pages of a router's `Slot` slide across all that is free around it, and go back by themselves.
    pub fn page_slide() -> Self {
        Self::asymmetric(
            Self::new(|away| away.slide_x(1).z_index(1)),
            Self::new(|away| {
                away.slide_x(-BELOW_A_PAGE_SHIFT)
                    .brightness(-BELOW_A_PAGE_DIM)
            }),
        )
    }

    /// Uses the insertion of `insertion` and the removal of `removal`.
    pub fn asymmetric(insertion: Transition, removal: Transition) -> Self {
        Self {
            insertion: insertion.insertion,
            removal: removal.removal,
        }
    }

    /// Whether a view disappears in place with it, so that there is nothing to see of it going. One that has a `z_index`
    /// to go with is there until the others have come, as under one that slides over it.
    pub fn removes_in_place(&self) -> bool {
        self.removal == Pose::default()
    }

    /// Applies both transitions at once: opacities and scales multiply, and the rest adds.
    pub fn combined(self, other: Transition) -> Self {
        Self {
            insertion: Pose::merged(self.insertion, other.insertion),
            removal: Pose::merged(self.removal, other.removal),
        }
    }

    /// Returns the reverse-direction counterpart of this transition (for example, when navigating
    /// back): asymmetric transitions swap insertion and removal, while symmetric spatial
    /// transitions negate their offset, edge directions and turn.
    pub fn reversed(&self) -> Self {
        if self.insertion != self.removal {
            Self {
                insertion: self.removal,
                removal: self.insertion,
            }
        } else {
            let flipped = self.insertion.negated_motion();

            Self {
                insertion: flipped,
                removal: flipped,
            }
        }
    }

    /// Returns a reduced-motion equivalent of this transition: spatial motion (scaling, turning, offsets,
    /// or edge slides) falls back to a subtle opacity cross-fade, while [`Transition::identity`]
    /// and transitions without motion stay unchanged.
    pub fn reduced(&self) -> Self {
        let adapt = |pose: Pose| {
            if pose.has_motion() {
                Pose::default().opacity(0)
            } else {
                pose
            }
        };

        Self {
            insertion: adapt(self.insertion),
            removal: adapt(self.removal),
        }
    }

    /// The look at `progress`, 0 being fully transitioned and 1 fully in place, for a view of
    /// `size` that is being removed or inserted. Its offset is all in points.
    pub fn pose(&self, progress: f32, removal: bool, size: Size) -> Pose {
        let away = if removal {
            self.removal
        } else {
            self.insertion
        };
        let pose = away.toward_place(progress);

        Pose {
            x: pose.x + pose.slide_x * size.width,
            y: pose.y + pose.slide_y * size.height,
            slide_x: 0.0,
            slide_y: 0.0,
            ..pose
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size::new(100.0, 40.0);

    #[test]
    fn the_identity_transition_stays_in_place() {
        for progress in [0.0, 0.5, 1.0] {
            let pose = Transition::identity().pose(progress, false, SIZE);
            assert_eq!(
                (pose.opacity, pose.scale_x, pose.x, pose.y),
                (1.0, 1.0, 0.0, 0.0)
            );
        }
    }

    #[test]
    fn a_view_goes_in_place_where_the_removal_changes_nothing() {
        let (none, fade) = (Transition::identity(), Transition::opacity());

        assert!(none.removes_in_place());
        assert!(Transition::asymmetric(fade, none).removes_in_place());
        assert!(!Transition::asymmetric(none, fade).removes_in_place());
    }

    #[test]
    fn opacity_and_scale_run_from_their_start_to_in_place() {
        let fade = Transition::opacity();
        assert_eq!(fade.pose(0.0, false, SIZE).opacity, 0.0);
        assert_eq!(fade.pose(1.0, false, SIZE).opacity, 1.0);
        let scale = Transition::scale(0.0, Alignment::TOP_LEADING);
        let pose = scale.pose(0.5, true, SIZE);
        assert_eq!(
            (pose.scale_x, pose.scale_y, pose.anchor_x, pose.anchor_y),
            (0.5, 0.5, 0.0, 0.0)
        );
    }

    #[test]
    fn slides_move_by_whole_view_sizes_and_opposite_edges_cancel() {
        let pose = Transition::slide().pose(0.0, false, SIZE);
        assert_eq!((pose.x, pose.y), (-100.0, 0.0));
        let pose = Transition::slide().pose(0.0, true, SIZE);
        assert_eq!(pose.x, 100.0);
        assert_eq!(
            Transition::slide_to(Edges::HORIZONTAL)
                .pose(0.0, false, SIZE)
                .x,
            0.0
        );
        assert_eq!(
            Transition::slide_to(Edges::BOTTOM).pose(0.5, false, SIZE).y,
            20.0
        );
    }

    #[test]
    fn combining_multiplies_opacity_and_adds_offsets() {
        let both = Transition::opacity()
            .combined(Transition::offset(10.0, 4.0))
            .combined(Transition::opacity());
        let pose = both.pose(0.0, false, SIZE);
        assert_eq!((pose.opacity, pose.x, pose.y), (0.0, 10.0, 4.0));
        let anchored =
            Transition::scale(0.5, Alignment::BOTTOM_TRAILING).combined(Transition::opacity());
        assert_eq!(anchored.pose(0.0, false, SIZE).anchor_x, 1.0);
    }

    #[test]
    fn reduced_transition_replaces_spatial_motion_with_opacity_and_keeps_identity() {
        assert_eq!(Transition::identity().reduced(), Transition::identity());
        assert_eq!(Transition::opacity().reduced(), Transition::opacity());
        assert_eq!(Transition::slide().reduced(), Transition::opacity());
        assert_eq!(
            Transition::scale(0.5, Alignment::CENTER).reduced(),
            Transition::opacity()
        );
        assert_eq!(
            Transition::offset(20.0, 0.0).reduced(),
            Transition::opacity()
        );
    }

    #[test]
    fn reversed_transition_flips_asymmetric_and_symmetric_directional_motion() {
        // Asymmetric slide swaps insertion and removal edges.
        let back_slide = Transition::slide().reversed();
        assert_eq!(back_slide.pose(0.0, false, SIZE).x, 100.0);
        assert_eq!(back_slide.pose(0.0, true, SIZE).x, -100.0);

        // Symmetric directional slide and offset negate their direction.
        let back_edge = Transition::slide_to(Edges::TRAILING).reversed();
        assert_eq!(back_edge.pose(0.0, false, SIZE).x, -100.0);
        assert_eq!(back_edge.pose(0.0, true, SIZE).x, -100.0);

        let back_offset = Transition::offset(24.0, -12.0).reversed();
        let pose = back_offset.pose(0.0, false, SIZE);
        assert_eq!((pose.x, pose.y), (-24.0, 12.0));

        // Non-directional transitions remain unchanged.
        assert_eq!(Transition::opacity().reversed(), Transition::opacity());
        assert_eq!(Transition::identity().reversed(), Transition::identity());
    }

    #[test]
    fn a_transition_of_ones_own_goes_from_its_look_to_the_one_in_place() {
        let own = Transition::new(|away| {
            away.opacity(0)
                .scale_x(0.5)
                .rotation(-90)
                .blur(8)
                .brightness(-0.2)
                .slide_y(0.5)
                .y(10)
                .z_index(2)
        });
        let half = own.pose(0.5, true, SIZE);

        assert_eq!((half.opacity, half.scale_x, half.scale_y), (0.5, 0.75, 1.0));
        assert_eq!(
            (half.rotation, half.blur, half.brightness),
            (-45.0, 4.0, -0.1)
        );
        // Half of the 10 points, and half of the half of its height.
        assert_eq!((half.x, half.y), (0.0, 15.0));
        assert_eq!(half.z_index, 2.0, "it is in front all of the way");
        assert_eq!(own.pose(1.2, false, SIZE).blur, 0.0);

        assert_eq!(own.reversed().pose(0.0, false, SIZE).rotation, 90.0);
        assert_eq!(own.reduced(), Transition::opacity());
        assert_eq!(
            Transition::new(|away| away.rotation(20)).reduced(),
            Transition::opacity()
        );
    }

    #[test]
    fn a_view_that_goes_with_a_place_in_the_order_alone_does_not_go_at_once() {
        assert!(!Transition::new(|away| away.z_index(-1)).removes_in_place());
    }

    #[test]
    fn a_page_slides_over_the_other_and_back_from_over_it() {
        let (there, back) = (
            Transition::page_slide(),
            Transition::page_slide().reversed(),
        );

        for (over, below) in [
            (there.pose(0.0, false, SIZE), there.pose(0.0, true, SIZE)),
            (back.pose(0.0, true, SIZE), back.pose(0.0, false, SIZE)),
        ] {
            assert_eq!((over.x, below.x.round()), (100.0, -30.0));
            assert!(over.z_index > below.z_index);
            assert!(below.brightness < 0.0);
        }
    }
}
