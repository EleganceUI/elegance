//! Effects: how a view's content is hit, clipped and moved, without changing its layout.

use crate::layout::Layout;
use crate::paint::{DisplayList, draw_bounds, faded, is_clear, translate, with_opacity};
use crate::prop::{IntoProp, Prop};
use crate::shapes::{AreaCache, IntoShape, Shape, ShapeKind, shape_outline};
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_display::{BoxShadowCommand, Clip, Command, InnerShadowCommand, Layer};
use elg_geometry::{CornerRadii, Point, ProposedSize, Rect, Size};
use elg_paint::{BlendMode, Shadow};

/// What one effect modifier asks for. Each modifier is an element of its own, so chained ones
/// apply one after the other.
#[derive(Default)]
struct Effects {
    clip_shape: Option<Shape>,
    content_shape: Option<Shape>,
    /// False: the view and everything in it ignore the pointer.
    ignores_hits: bool,
    offset: Option<(Prop<f32>, Prop<f32>)>,
    z_index: Option<Prop<f32>>,
    opacity: Option<Prop<f32>>,
    shadow: Option<Shadow>,
    inner_shadow: Option<Shadow>,
}

struct EffectElement {
    clip_shape: Option<ShapeKind>,
    content_shape: Option<ShapeKind>,
    allows_hit_testing: bool,
    offset: Point,
    z_index: Option<f32>,
    opacity: f32,
    shadow: Option<Shadow>,
    inner_shadow: Option<Shadow>,
    clip_area: AreaCache,
    content_area: AreaCache,
}

impl EffectElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }

    /// Adds what the content drew, with the opacity and the shadows.
    fn add_faded(&self, mut commands: Vec<Command>, list: &mut DisplayList) {
        let opacity = if self.opacity.is_nan() {
            1.0
        } else {
            self.opacity.clamp(0.0, 1.0)
        };

        if opacity >= 1.0 && self.shadow.is_none() && self.inner_shadow.is_none() {
            list.commands.extend(commands);

            return;
        }

        if opacity <= 0.0 || commands.is_empty() {
            return;
        }

        // A single filled shape, perhaps with shadows already, fades by changing its colours and
        // gets its shadows analytically: no layer.
        if let Some(at) = single_shape(&commands) {
            for command in &mut commands {
                match command {
                    Command::BoxShadow(c) => c.color = faded(c.color, opacity),
                    Command::InnerShadow(c) => c.color = faded(c.color, opacity),
                    Command::Rect(c) => {
                        c.fill = with_opacity(&c.fill, opacity);
                        c.border = faded(c.border, opacity);
                    }
                    _ => {}
                }
            }

            let Command::Rect(shape) = commands[at].clone() else {
                return;
            };

            if let Some(inner) = &self.inner_shadow {
                commands.push(Command::InnerShadow(InnerShadowCommand {
                    rect: shape.rect,
                    radii: shape.radii,
                    color: faded(inner.color, opacity),
                    radius: inner.radius,
                    offset: Point::new(inner.x, inner.y),
                    spread: inner.spread,
                }));
            }

            if let Some(shadow) = &self.shadow {
                // Beneath the shape and any shadows it has already.
                // A sharp corner stays sharp, as the line of a shape does.
                let grow = |r: f32| {
                    if r > 0.0 {
                        (r + shadow.spread).max(0.0)
                    } else {
                        0.0
                    }
                };

                commands.insert(
                    0,
                    Command::BoxShadow(BoxShadowCommand {
                        rect: shape
                            .rect
                            .translated(shadow.x, shadow.y)
                            .inset(-shadow.spread),
                        radii: CornerRadii {
                            top_left: grow(shape.radii.top_left),
                            top_right: grow(shape.radii.top_right),
                            bottom_right: grow(shape.radii.bottom_right),
                            bottom_left: grow(shape.radii.bottom_left),
                        },
                        color: faded(shadow.color, opacity),
                        radius: shadow.radius,
                    }),
                );
            }

            list.commands.extend(commands);

            return;
        }

        // Anything else is drawn into a layer of its own, and combined.
        let Some(bounds) = draw_bounds(&commands) else {
            return;
        };

        list.commands.push(Command::Layer(Box::new(Layer {
            bounds,
            opacity,
            shadow: self.shadow,
            inner_shadow: self.inner_shadow,
            blur: 0.0,
            blur_opaque: false,
            color_matrix: None,
            blend: BlendMode::Normal,
            transform: None,
            mask: None,
            children: commands,
        })));
    }
}

/// A single filled shape, perhaps with box shadows before it and inner shadows after: effects on
/// it can be drawn without a layer. Gives where the shape is.
fn single_shape(commands: &[Command]) -> Option<usize> {
    let at = commands
        .iter()
        .take_while(|c| matches!(c, Command::BoxShadow(_)))
        .count();

    let Some(Command::Rect(shape)) = commands.get(at) else {
        return None;
    };

    if is_clear(&shape.fill) {
        return None;
    }

    commands[at + 1..]
        .iter()
        .all(|c| matches!(c, Command::InnerShadow(_)))
        .then_some(at)
}

impl ElementKind for EffectElement {
    fn name(&self) -> &'static str {
        "Effect"
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        Self::content(layout, id).map_or(Size::default(), |content| {
            layout.size_that_fits(content, proposal)
        })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(content) = Self::content(layout, id) {
            layout.place(content, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn layout_priority(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        Self::content(layout, id).map_or(0.0, |content| layout.layout_priority(content))
    }

    fn is_spacer(&mut self, layout: &mut Layout<'_>, id: ElementId) -> bool {
        Self::content(layout, id).is_some_and(|content| layout.is_spacer(content))
    }

    fn z_index(&mut self, layout: &mut Layout<'_>, id: ElementId) -> f32 {
        match self.z_index {
            Some(z) => z,
            None => Self::content(layout, id).map_or(0.0, |content| layout.z_index(content)),
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let Some(content) = Self::content(layout, id) else {
            return;
        };

        let frame = layout.frame_of(id);
        let mut inner = list.scratch();

        // Clipped to a shape: analytically to a rounded rectangle, and through a mask for a path.
        match &self.clip_shape {
            None => layout.paint(content, &mut inner),
            Some(shape) => {
                let mut clipped = list.scratch();

                layout.paint(content, &mut clipped);

                inner.animating |= clipped.animating;

                match shape.mask(frame, list.scale) {
                    Some(mask) => {
                        let bounds = Rect::new(
                            frame.x + mask.bounds.x,
                            frame.y + mask.bounds.y,
                            mask.bounds.width,
                            mask.bounds.height,
                        );

                        inner.commands.push(Command::Layer(Box::new(Layer {
                            bounds,
                            opacity: 1.0,
                            shadow: None,
                            inner_shadow: None,
                            blur: 0.0,
                            blur_opaque: false,
                            color_matrix: None,
                            blend: BlendMode::Normal,
                            transform: None,
                            mask: Some(vec![Command::Path(mask)]),
                            children: vec![Command::Clip(Clip {
                                rect: bounds,
                                radii: CornerRadii::default(),
                                children: clipped.commands,
                            })],
                        })));
                    }
                    // A path with nothing in it clips everything away, as hit testing says.
                    None if matches!(shape, ShapeKind::Path(_)) => {}
                    None => {
                        let (rect, radii) = shape_outline(shape, frame);

                        inner.commands.push(Command::Clip(Clip {
                            rect,
                            radii,
                            children: clipped.commands,
                        }));
                    }
                }
            }
        }

        list.animating |= inner.animating;

        translate(&mut inner.commands, self.offset.x, self.offset.y);

        self.add_faded(inner.commands, list);
    }

    fn content_offset(&self) -> Point {
        self.offset
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        if !self.allows_hit_testing {
            return false;
        }

        // The content is drawn offset, so it is hit there. The shapes are tested at the frame, and
        // the point is moved instead.
        let point = Point::new(point.x - self.offset.x, point.y - self.offset.y);
        let frame = layout.frame_of(id);
        let content = Self::content(layout, id);

        if let Some(shape) = &self.content_shape {
            if !shape.contains(point, frame, &mut self.content_area) {
                return false;
            }

            // What is under the pointer is noted, if there is something; the shape takes the hit
            // either way.
            if let Some(content) = content {
                layout.hit_test(content, point, path);
            }

            return true;
        }

        if let Some(shape) = &self.clip_shape
            && !shape.contains(point, frame, &mut self.clip_area)
        {
            return false;
        }

        content.is_some_and(|content| layout.hit_test(content, point, path))
    }
}

struct Effected {
    content: View,
    effects: Effects,
}

impl ViewNode for Effected {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let effects = &self.effects;
        let id = context.tree().insert(EffectElement {
            clip_shape: effects.clip_shape.as_ref().map(|s| s.kind().clone()),
            content_shape: effects.content_shape.as_ref().map(|s| s.kind().clone()),
            allows_hit_testing: !effects.ignores_hits,
            offset: Point::default(),
            z_index: None,
            opacity: 1.0,
            shadow: effects.shadow,
            inner_shadow: effects.inner_shadow,
            clip_area: AreaCache::default(),
            content_area: AreaCache::default(),
        });

        if let Some((x, y)) = &effects.offset {
            context.bind(id, x.clone(), |effect: &mut EffectElement, x| {
                let same = effect.offset.x == x;

                effect.offset.x = x;

                if same { Change::None } else { Change::Paint }
            });
            context.bind(id, y.clone(), |effect: &mut EffectElement, y| {
                let same = effect.offset.y == y;

                effect.offset.y = y;

                if same { Change::None } else { Change::Paint }
            });
        }

        if let Some(z) = &effects.z_index {
            context.bind(id, z.clone(), |effect: &mut EffectElement, z| {
                let same = effect.z_index == Some(z);

                effect.z_index = Some(z);

                if same { Change::None } else { Change::Paint }
            });
        }

        if let Some(opacity) = &effects.opacity {
            context.bind(
                id,
                opacity.clone(),
                |effect: &mut EffectElement, opacity| {
                    let same = effect.opacity == opacity;

                    effect.opacity = opacity;

                    if same { Change::None } else { Change::Paint }
                },
            );
        }

        let content = self.content.lower(context);

        context.tree().attach(id, content);

        id
    }
}

fn effected(content: impl IntoView, effects: Effects) -> View {
    View::new(Effected {
        content: content.into_view(),
        effects,
    })
}

/// The modifiers that change how a view is hit and moved.
pub trait EffectsExt: IntoView + Sized {
    /// Draws and takes hits only inside `shape`, which fills the view's bounds.
    fn clip_shape(self, shape: impl IntoShape) -> View {
        effected(
            self,
            Effects {
                clip_shape: Some(shape.into_shape()),
                ..Effects::default()
            },
        )
    }

    /// Clips to the bounds.
    fn clipped(self) -> View {
        self.clip_shape(crate::shapes::Rectangle)
    }

    /// Clips to a rounded rectangle.
    fn corner_radius(self, radius: f32) -> View {
        self.clip_shape(Shape::rounded_rectangle(radius))
    }

    /// Takes hits where `shape`, which fills the view's bounds, is instead of where the content
    /// draws.
    fn content_shape(self, shape: impl IntoShape) -> View {
        effected(
            self,
            Effects {
                content_shape: Some(shape.into_shape()),
                ..Effects::default()
            },
        )
    }

    /// With false, the view and everything in it ignore the pointer.
    fn allows_hit_testing(self, allows: bool) -> View {
        effected(
            self,
            Effects {
                ignores_hits: !allows,
                ..Effects::default()
            },
        )
    }

    /// Moves what is drawn, and where it is hit, without moving the layout.
    fn offset(self, x: impl IntoProp<f32>, y: impl IntoProp<f32>) -> View {
        effected(
            self,
            Effects {
                offset: Some((x.into_prop(), y.into_prop())),
                ..Effects::default()
            },
        )
    }

    /// Fades the view and what it draws, 0 to 1.
    fn opacity(self, opacity: impl IntoProp<f32>) -> View {
        effected(
            self,
            Effects {
                opacity: Some(opacity.into_prop()),
                ..Effects::default()
            },
        )
    }

    /// A shadow of the shape of what the view draws.
    fn shadow(self, shadow: Shadow) -> View {
        effected(
            self,
            Effects {
                shadow: Some(shadow),
                ..Effects::default()
            },
        )
    }

    /// A shadow inside the shape of what the view draws, from its edges inward.
    fn inner_shadow(self, shadow: Shadow) -> View {
        effected(
            self,
            Effects {
                inner_shadow: Some(shadow),
                ..Effects::default()
            },
        )
    }

    /// Where the view is among its siblings: higher is in front.
    fn z_index(self, z: impl IntoProp<f32>) -> View {
        effected(
            self,
            Effects {
                z_index: Some(z.into_prop()),
                ..Effects::default()
            },
        )
    }
}

impl<V: IntoView> EffectsExt for V {}
