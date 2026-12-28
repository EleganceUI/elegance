//! The modifiers that give a view room and a size.

use crate::environment::environment_ext::environment_value;
use crate::environment::system::{LayoutDirectionKey, SafeAreaInsetsKey};
use crate::events::callback;
use crate::ext::ModifierFn;
use crate::layout::geometry::{
    CoordinateSpace, CoordinateSpaceNode, DerivedGeometryObserved, GeometryProxy,
    RectGeometryObserved,
};
use crate::layout::modifiers::{
    AspectRatioOptions, ContainerRelativeFrameOptions, ContainerRelativeFramed, FixedSizeModifier,
    FlexibleFrameOptions, FlexibleFramed, FrameOptions, Framed, LayoutAxes, Padded, PaddingOptions,
    RelativeFrameOptions, RelativeFramed, SizedFrame, layout_modified, sized_by_ratio,
};
use crate::layout::size_observer::Observed;
use crate::{ContentMode, IntoProp, Number, Prop, View};
use elg_geometry::{Alignment, EdgeInsets, Edges, PixelSize, Rect, Size};
use std::borrow::Cow;
use std::rc::Rc;

/// Padding, frames and ratios, and what tells the size and the place that a view was given.
#[crate::modifier_family(add_layout)]
pub trait LayoutExt<Out = Self>: Sized {
    /// Takes one modifier: the only method that an implementation by hand has. The others are made of it.
    fn add_layout(self, modifier: impl ModifierFn) -> Out;

    // Padding, frames and ratios.

    /// Space of `length` on every side.
    fn padding(self, length: impl IntoProp<f32>) -> Out {
        self.padding_edges(Edges::ALL, length)
    }

    /// Space of `length` on the given edges.
    fn padding_edges(self, edges: impl Into<Edges>, length: impl IntoProp<f32>) -> Out {
        let edges = edges.into();

        let length = length.into_prop();

        let insets = move |length: f32| {
            let on = |edge: Edges| if edges.contains(edge) { length } else { 0.0 };

            EdgeInsets {
                top: on(Edges::TOP),
                leading: on(Edges::LEADING),
                bottom: on(Edges::BOTTOM),
                trailing: on(Edges::TRAILING),
            }
        };

        let insets = match length.static_value() {
            Some(length) => Prop::Value(insets(*length)),
            None => Prop::from_environment(move |environment| insets(length.get(environment))),
        };

        self.padding_insets(insets)
    }

    /// Space on the sides that `options` sets.
    fn padding_with(self, options: impl FnOnce(PaddingOptions) -> PaddingOptions) -> Out {
        self.padding_insets(options(PaddingOptions::default()).insets)
    }

    /// Space of the given size on each edge.
    fn padding_insets(self, insets: impl IntoProp<EdgeInsets>) -> Out {
        let insets = insets.into_prop();

        self.add_layout(move |content| View::new(Padded { content, insets }))
    }

    /// Adds padding matching the window's [`SafeAreaInsetsKey`] on `edges` and consumes those
    /// safe-area edges for descendants so nested safe-area padding does not double-pad.
    fn safe_area_padding(self, edges: impl Into<Edges>) -> Out {
        let edges = edges.into();
        let insets = Prop::from_environment(move |environment| {
            let safe = environment.get::<SafeAreaInsetsKey>();
            let direction = environment.get::<LayoutDirectionKey>();

            safe.masked(edges, direction).to_edge_insets(direction)
        });

        self.add_layout(move |content| content.ignores_safe_area(edges).padding_insets(insets))
    }

    /// Zeroes out `edges` from [`SafeAreaInsetsKey`] for this view and its descendants so content
    /// can extend into those safe-area regions.
    fn ignores_safe_area(self, edges: impl Into<Edges>) -> Out {
        let edges = edges.into();

        self.add_layout(environment_value::<SafeAreaInsetsKey>(
            Prop::from_environment(move |environment| {
                let safe = environment.get::<SafeAreaInsetsKey>();
                let direction = environment.get::<LayoutDirectionKey>();

                safe.ignoring(edges, direction)
            }),
        ))
    }

    /// A frame of fixed (or reactive) dimensions, with the content aligned in it.
    fn frame(self, width: impl IntoProp<f32>, height: impl IntoProp<f32>) -> Out {
        self.frame_with(|options| options.width(width).height(height))
    }

    /// A frame of one fixed size that follows state, like [`frame`](Self::frame) but laid out
    /// again whenever the size changes: a panel or a window that is resized by dragging. The content
    /// is offered that size and sits in the frame at `alignment`. A size that is not finite or is
    /// negative is taken as 0.
    fn frame_size(self, size: impl IntoProp<Size>, alignment: impl Into<Alignment>) -> Out {
        let size = size.into_prop();
        let alignment = alignment.into();

        self.add_layout(move |content| {
            View::new(SizedFrame {
                content,
                size,
                alignment,
            })
        })
    }

    /// A frame with `options`.
    fn frame_with(self, options: impl FnOnce(FrameOptions) -> FrameOptions) -> Out {
        let options = options(FrameOptions::default());

        if options.is_flexible() {
            return self.frame_flexible(options.flexible());
        }

        self.add_layout(move |content| {
            View::new(Framed {
                content,
                width: options.width,
                height: options.height,
                alignment: options.alignment,
            })
        })
    }

    /// A frame whose size is a range.
    fn frame_flexible(self, options: FlexibleFrameOptions) -> Out {
        self.add_layout(move |content| View::new(FlexibleFramed { content, options }))
    }

    /// Sizes the view as fractions of its container's offered width and height, aligned at centre.
    fn relative_frame(self, width: impl IntoProp<f32>, height: impl IntoProp<f32>) -> Out {
        self.relative_frame_with(|options| options.width(width).height(height))
    }

    /// Sizes the view relative to its container as `options` say:
    /// `.relative_frame(width: 0.5, alignment: .leading)`.
    fn relative_frame_with(
        self,
        options: impl FnOnce(RelativeFrameOptions) -> RelativeFrameOptions,
    ) -> Out {
        let options = options(RelativeFrameOptions::default());

        self.add_layout(move |content| View::new(RelativeFramed { content, options }))
    }

    /// Sizes the view along `axes` to match its enclosing container (or scroll viewport).
    fn container_relative_frame(self, axes: impl Into<LayoutAxes>) -> Out {
        self.container_relative_frame_with(axes, |options| options)
    }

    /// Sizes the view along `axes` relative to its container (or scroll viewport), divided into
    /// columns or rows by `options`:
    /// `.container_relative_frame(.horizontal, count: 3, spacing: 12)`.
    fn container_relative_frame_with(
        self,
        axes: impl Into<LayoutAxes>,
        options: impl FnOnce(ContainerRelativeFrameOptions) -> ContainerRelativeFrameOptions,
    ) -> Out {
        let axes = axes.into();
        let options = options(ContainerRelativeFrameOptions::default());

        self.add_layout(move |content| {
            View::new(ContainerRelativeFramed {
                content,
                axes,
                options,
            })
        })
    }

    /// Proposes nothing on either axis, so the view takes its ideal size.
    fn fixed_size(self) -> Out {
        self.fixed_size_axes(true, true)
    }

    /// Offers nothing on the chosen axes, so the view takes its ideal size there.
    fn fixed_size_axes(self, horizontal: bool, vertical: bool) -> Out {
        self.add_layout(layout_modified(FixedSizeModifier {
            horizontal,
            vertical,
        }))
    }

    /// Sizes the view at an aspect ratio: width divided by height, or with `None` that of the
    /// view's ideal size.
    ///
    /// Panics with a usage error when the ratio is not positive and finite.
    fn aspect_ratio(self, ratio: impl Number, mode: impl Into<ContentMode>) -> Out {
        self.add_layout(sized_by_ratio(Some(ratio.to_f32()), mode.into()))
    }

    /// An aspect ratio as `options` say, where the ratio is the view's own (an image's) unless it is
    /// given: `.aspect_ratio(mode: .fill)` or `.aspect_ratio(ratio: 1.5, mode: .fill)`.
    fn aspect_ratio_with(
        self,
        options: impl FnOnce(AspectRatioOptions) -> AspectRatioOptions,
    ) -> Out {
        let options = options(AspectRatioOptions::default());

        self.add_layout(sized_by_ratio(options.ratio, options.mode))
    }

    // The size and the place it was given.

    /// Calls `action` with the size of the view in device pixels once it is laid out, and again when
    /// that size changes, as the view is resized or moved to a display of another scale. It is not
    /// called for what is measured on the way to a layout, nor for a change of place alone, and it
    /// asks for no frame of its own.
    fn on_size_change(self, action: impl FnMut(PixelSize) + 'static) -> Out {
        let action = callback::action_of(action);

        self.add_layout(move |content| View::new(Observed { content, action }))
    }

    /// Names the coordinate space of this view so descendants can query or observe frames relative
    /// to its top-left corner via [`CoordinateSpace::named`] or `.on_geometry_change("name", ...)`.
    fn coordinate_space(self, name: impl Into<Cow<'static, str>>) -> Out {
        let name = name.into();

        self.add_layout(move |content| View::new(CoordinateSpaceNode { content, name }))
    }

    /// Calls `action` with the logical [`Rect`] of this view in `space` (in points) once placed,
    /// and again whenever its logical size or position in `space` changes across resizes, layout
    /// moves, or scroll offsets.
    fn on_geometry_change(
        self,
        space: impl Into<CoordinateSpace>,
        action: impl FnMut(Rect) + 'static,
    ) -> Out {
        let space = space.into();
        let action = callback::action_of(action);

        self.add_layout(move |content| {
            View::new(RectGeometryObserved {
                content,
                space,
                action,
            })
        })
    }

    /// Evaluates `select` against this view's logical [`GeometryProxy`] after layout and paint,
    /// calling `action` only when the returned value changes.
    fn on_geometry_change_of<T: Clone + PartialEq + 'static>(
        self,
        select: impl Fn(GeometryProxy) -> T + 'static,
        action: impl FnMut(T) + 'static,
    ) -> Out {
        let select: Rc<dyn Fn(GeometryProxy) -> T> = Rc::new(select);
        let action = callback::action_of(action);

        self.add_layout(move |content| {
            View::new(DerivedGeometryObserved {
                content,
                select,
                action,
            })
        })
    }
}
