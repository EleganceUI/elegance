//! Modifiers that take part in layout: they wrap one view and decide what it is offered, what size
//! the whole has, and where the view goes.

use crate::layout::{Layout, aligned_position};
use crate::prop::{IntoProp, Prop};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_core::{AppCode, run_app_code};
use elg_geometry::{Alignment, EdgeInsets, Edges, Point, ProposedSize, Rect, Size};
use std::rc::Rc;

/// The view a modifier wraps, as the modifier sees it.
#[derive(Debug, Clone, Copy)]
pub struct LayoutChild(ElementId);

impl LayoutChild {
    /// The size the view takes for `proposal`.
    pub fn size_that_fits(&self, layout: &mut Layout<'_>, proposal: ProposedSize) -> Size {
        layout.size_that_fits(self.0, proposal)
    }

    /// Puts the view at `position`, offered `proposal`.
    pub fn place(&self, layout: &mut Layout<'_>, position: Point, proposal: ProposedSize) {
        layout.place(self.0, position, proposal);
    }
}

/// Takes part in layout, wrapping one view (padding, frame, ...).
pub trait LayoutModifier: 'static {
    /// The size of the modified view for `proposal`, usually from measuring `content`.
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> Size;

    /// Places `content` within `bounds`, which has the size this modifier reported for `proposal`.
    fn place(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        content: LayoutChild,
    );
}

/// Hosts a modifier. A modifier that panics is reported once, and the view has no size and its
/// content is not placed until the layout of it or of something inside it is invalidated.
struct LayoutModifierElement {
    modifier: Rc<dyn LayoutModifier>,
    failed: bool,
}

impl LayoutModifierElement {
    fn content(layout: &Layout<'_>, element: ElementId) -> Option<LayoutChild> {
        layout.children(element).first().copied().map(LayoutChild)
    }
}

impl ElementKind for LayoutModifierElement {
    fn name(&self) -> &'static str {
        "LayoutModifier"
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let Some(content) = Self::content(layout, id) else {
            return Size::default();
        };

        if self.failed {
            return Size::default();
        }

        let mut size = Size::default();

        self.failed = !run_app_code(AppCode::Layout, || {
            size = self.modifier.size_that_fits(layout, proposal, content);
        });

        if self.failed { Size::default() } else { size }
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

        if self.failed {
            return;
        }

        self.failed = !run_app_code(AppCode::Layout, || {
            self.modifier.place(layout, bounds, proposal, content);
        });
    }

    fn layout_invalidated(&mut self) {
        self.failed = false;
    }
}

struct Modified {
    content: View,
    modifier: Rc<dyn LayoutModifier>,
}

impl ViewNode for Modified {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(LayoutModifierElement {
            modifier: self.modifier.clone(),
            failed: false,
        });
        let content = self.content.lower(context);

        context.tree().attach(id, content);

        id
    }
}

/// The proposal with `insets` taken off, never below 0; a side that is not proposed stays so.
fn inset(proposal: ProposedSize, insets: EdgeInsets) -> ProposedSize {
    let shrink = |length: Option<f32>, amount: f32| length.map(|length| (length - amount).max(0.0));

    ProposedSize {
        width: shrink(proposal.width, insets.leading + insets.trailing),
        height: shrink(proposal.height, insets.top + insets.bottom),
    }
}

/// Space around the content: it is offered the proposal less the insets, and the view is its size
/// plus the insets. The insets can change.
struct PaddingElement {
    insets: EdgeInsets,
}

impl ElementKind for PaddingElement {
    fn name(&self) -> &'static str {
        "Padding"
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        let Some(&content) = layout.children(id).first() else {
            return Size::new(
                self.insets.leading + self.insets.trailing,
                self.insets.top + self.insets.bottom,
            );
        };

        let size = layout.size_that_fits(content, inset(proposal, self.insets));

        Size::new(
            size.width + self.insets.leading + self.insets.trailing,
            size.height + self.insets.top + self.insets.bottom,
        )
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(&content) = layout.children(id).first() {
            let position = Point::new(bounds.x + self.insets.leading, bounds.y + self.insets.top);

            layout.place(content, position, inset(proposal, self.insets));
        }
    }
}

struct Padded {
    content: View,
    insets: Prop<EdgeInsets>,
}

impl ViewNode for Padded {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(PaddingElement {
            insets: EdgeInsets::default(),
        });

        context.bind(
            id,
            self.insets.clone(),
            |padding: &mut PaddingElement, insets| {
                if padding.insets == insets {
                    return Change::None;
                }

                padding.insets = insets;

                Change::Layout
            },
        );

        let content = self.content.lower(context);

        context.tree().attach(id, content);

        id
    }
}

/// What a frame of fixed dimensions is made of: set dimensions are the frame's and what the content
/// is offered, unset ones follow the content. The content is aligned in it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameOptions {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub alignment: Alignment,
}

struct FrameModifier {
    options: FrameOptions,
}

impl FrameModifier {
    fn content_proposal(&self, proposal: ProposedSize) -> ProposedSize {
        ProposedSize {
            width: self.options.width.or(proposal.width),
            height: self.options.height.or(proposal.height),
        }
    }
}

impl LayoutModifier for FrameModifier {
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        content: LayoutChild,
    ) -> Size {
        let size = content.size_that_fits(layout, self.content_proposal(proposal));

        Size::new(
            self.options.width.unwrap_or(size.width),
            self.options.height.unwrap_or(size.height),
        )
    }

    fn place(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        content: LayoutChild,
    ) {
        let offer = self.content_proposal(proposal);
        let size = content.size_that_fits(layout, offer);

        content.place(
            layout,
            aligned_position(bounds, size, self.options.alignment),
            offer,
        );
    }
}

/// The modifiers every view has.
pub trait ViewExt: IntoView + Sized {
    /// A modifier of your own that takes part in layout.
    fn layout_modifier(self, modifier: impl LayoutModifier) -> View {
        View::new(Modified {
            content: self.into_view(),
            modifier: Rc::new(modifier),
        })
    }

    /// Space of `length` on every side.
    fn padding(self, length: impl IntoProp<f32>) -> View {
        self.padding_edges(Edges::ALL, length)
    }

    /// Space of `length` on the given edges.
    fn padding_edges(self, edges: Edges, length: impl IntoProp<f32>) -> View {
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

    /// Space of the given size on each edge.
    fn padding_insets(self, insets: impl IntoProp<EdgeInsets>) -> View {
        View::new(Padded {
            content: self.into_view(),
            insets: insets.into_prop(),
        })
    }

    /// A frame of fixed dimensions, with the content aligned in it.
    fn frame(self, width: f32, height: f32) -> View {
        self.frame_with(FrameOptions {
            width: Some(width),
            height: Some(height),
            alignment: Alignment::CENTER,
        })
    }

    /// A frame with `options`.
    fn frame_with(self, options: FrameOptions) -> View {
        self.layout_modifier(FrameModifier { options })
    }
}

impl<V: IntoView> ViewExt for V {}
