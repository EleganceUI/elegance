//! The drawn parts of a scene, flattened, with where each one lands in the window.

use crate::display::{Clip, Command, Layer, Scene, Scroll};
use elg_geometry::{Point, Rect};
use elg_paint::{BlendMode, LayerTransform, ShapeStyle};

/// The settings of a container that a leaf is drawn inside. Two leaves with equal contexts are
/// drawn under the same clips, scroll offsets and layer effects.
#[derive(Debug, Clone, Copy)]
pub enum Header<'a> {
    Clip(&'a Clip),
    Scroll(&'a Scroll),
    Layer(&'a Layer),
}

impl PartialEq for Header<'_> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Header::Clip(a), Header::Clip(b)) => a.rect == b.rect && a.radii == b.radii,
            (Header::Scroll(a), Header::Scroll(b)) => {
                a.id == b.id && a.viewport == b.viewport && a.offset == b.offset
            }
            (Header::Layer(a), Header::Layer(b)) => {
                a.bounds == b.bounds
                    && a.opacity == b.opacity
                    && a.shadow == b.shadow
                    && a.inner_shadow == b.inner_shadow
                    && a.blur == b.blur
                    && a.blur_opaque == b.blur_opaque
                    && a.color_matrix == b.color_matrix
                    && a.blend == b.blend
                    && a.transform == b.transform
                    && a.mask == b.mask
            }
            _ => false,
        }
    }
}

/// An effect that reads pixels other than its own: a backdrop blur or a blend mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reader {
    /// The window area it reads, in points.
    pub reads: Rect,
    /// The window area it draws, in points.
    pub draws: Rect,
}

/// One leaf command with its place in the window.
#[derive(Debug, Clone)]
pub struct Item<'a> {
    pub leaf: &'a Command,
    /// The containers around it, outermost first.
    pub context: Vec<Header<'a>>,
    /// The window area it can change, in points: its bounds, widened by the effects around it and
    /// limited by the clips around it.
    pub drawn: Rect,
    /// Set when the item reads what is behind it.
    pub reader: Option<Reader>,
}

impl Item<'_> {
    /// Whether the two items draw the same thing in the same way.
    pub fn same_drawing(&self, other: &Item<'_>) -> bool {
        self.leaf == other.leaf && self.context == other.context && self.drawn == other.drawn
    }
}

/// The bounds of a leaf command in its own coordinates, including what its shadow reaches.
fn leaf_bounds(command: &Command) -> (Rect, Option<Reader>) {
    match command {
        Command::Rect(c) => {
            let bounds = c.rect.outset(1.0);
            match &c.fill {
                ShapeStyle::Backdrop(b) => (
                    bounds,
                    Some(Reader {
                        reads: bounds.outset(2.0 * b.blur.max(0.0) + 1.0),
                        draws: bounds,
                    }),
                ),
                _ => (bounds, None),
            }
        }
        // The run's bounds hold its glyphs; the edge ramp reaches a pixel past them.
        Command::Glyphs(c) => (c.bounds.outset(1.0), None),
        Command::BoxShadow(c) => (c.rect.outset(2.0 * c.radius.max(0.0) + 1.0), None),
        Command::InnerShadow(c) => (c.rect.outset(1.0), None),
        Command::Path(c) => {
            let b = c.bounds;
            let bounds = Rect::new(
                c.offset.x + b.x * c.scale,
                c.offset.y + b.y * c.scale,
                b.width * c.scale,
                b.height * c.scale,
            )
            .outset(1.0);
            match &c.fill {
                ShapeStyle::Backdrop(f) => (
                    bounds,
                    Some(Reader {
                        reads: bounds.outset(2.0 * f.blur.max(0.0) + 1.0),
                        draws: bounds,
                    }),
                ),
                _ => (bounds, None),
            }
        }
        Command::Image(c) => (c.rect, None),
        Command::Video(c) => (c.rect, None),
        Command::Clip(_) | Command::Scroll(_) | Command::Layer(_) => (Rect::default(), None),
    }
}

/// How far a layer's effects reach past the content they apply to.
fn widen(drawn: Rect, layer: &Layer) -> Rect {
    let mut out =
        drawn.outset(2.0 * layer.blur.max(0.0) + if layer.blur > 0.0 { 1.0 } else { 0.0 });
    if let Some(shadow) = &layer.shadow {
        let reach = shadow.spread.max(0.0) + 2.0 * shadow.radius.max(0.0) + 1.0;
        out = out.union(drawn.translated(shadow.x, shadow.y).outset(reach));
    }
    out
}

/// The smallest rectangle holding `rect` after the layer's transform.
fn transform_rect(rect: Rect, transform: &LayerTransform) -> Rect {
    let corners = [
        Point::new(rect.min_x(), rect.min_y()),
        Point::new(rect.max_x(), rect.min_y()),
        Point::new(rect.max_x(), rect.max_y()),
        Point::new(rect.min_x(), rect.max_y()),
    ];
    let moved = corners.map(|p| transform.apply(p));
    let (mut x0, mut y0, mut x1, mut y1) = (moved[0].x, moved[0].y, moved[0].x, moved[0].y);
    for p in &moved[1..] {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

pub(crate) fn collect<'a>(
    commands: &'a [Command],
    scale: f32,
    context: &mut Vec<Header<'a>>,
    out: &mut Vec<Item<'a>>,
) {
    for command in commands {
        let start = out.len();
        match command {
            Command::Clip(clip) => {
                context.push(Header::Clip(clip));
                collect(&clip.children, scale, context, out);
                context.pop();
                for item in &mut out[start..] {
                    item.drawn = item.drawn.intersection(clip.rect);
                    if let Some(r) = &mut item.reader {
                        r.reads = r.reads.intersection(clip.rect);
                        r.draws = r.draws.intersection(clip.rect);
                    }
                }
            }
            Command::Scroll(scroll) => {
                context.push(Header::Scroll(scroll));
                collect(&scroll.children, scale, context, out);
                context.pop();
                for item in &mut out[start..] {
                    // Whole window pixels, the way the renderer draws the content.
                    let whole = |v: f32| {
                        if scale > 0.0 {
                            (v * scale).round() / scale
                        } else {
                            v
                        }
                    };
                    let (dx, dy) = (whole(scroll.offset.x), whole(scroll.offset.y));
                    let shift = |r: Rect| r.translated(-dx, -dy).intersection(scroll.viewport);
                    item.drawn = shift(item.drawn);
                    if let Some(r) = &mut item.reader {
                        r.reads = shift(r.reads);
                        r.draws = shift(r.draws);
                    }
                }
            }
            Command::Layer(layer) => {
                context.push(Header::Layer(layer));
                collect(&layer.children, scale, context, out);

                // What masks the layer can change all of the layer, and text that masks it waits for
                // its glyphs like any other.
                if let Some(mask) = &layer.mask {
                    let masking = out.len();

                    collect(mask, scale, context, out);

                    for item in &mut out[masking..] {
                        item.drawn = layer.bounds;
                        item.reader = None;
                    }
                }

                context.pop();
                for item in &mut out[start..] {
                    let place = |r: Rect| {
                        let r = widen(r, layer);
                        match &layer.transform {
                            Some(t) => transform_rect(r, t),
                            None => r,
                        }
                    };
                    item.drawn = place(item.drawn);
                    if let Some(r) = &mut item.reader {
                        r.reads = place(r.reads);
                        r.draws = place(r.draws);
                    }
                }
                if layer.blend != BlendMode::Normal {
                    let area = out[start..]
                        .iter()
                        .fold(Rect::default(), |acc, item| acc.union(item.drawn));
                    // A child that already reads behind itself keeps that: the area it reads and the
                    // one it draws both grow to take in the blend's.
                    for item in &mut out[start..] {
                        item.reader = Some(match item.reader {
                            Some(own) => Reader {
                                reads: own.reads.union(area),
                                draws: own.draws.union(area),
                            },
                            None => Reader {
                                reads: area,
                                draws: area,
                            },
                        });
                    }
                }
            }
            leaf => {
                let (drawn, reader) = leaf_bounds(leaf);
                out.push(Item {
                    leaf,
                    context: context.clone(),
                    drawn,
                    reader,
                });
            }
        }
    }
}

/// The leaf commands of `scene` in painter's order, each with the window area it can change.
pub fn items(scene: &Scene) -> Vec<Item<'_>> {
    let mut out = Vec::new();
    collect(&scene.commands, scene.scale, &mut Vec::new(), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::{BoxShadowCommand, RectCommand};
    use elg_geometry::{CornerRadii, Size};
    use elg_paint::{BackdropFill, Color, Shadow};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Command {
        Command::Rect(RectCommand {
            rect: Rect::new(x, y, w, h),
            radii: CornerRadii::default(),
            fill: ShapeStyle::Color(Color::WHITE),
            border: Color::CLEAR,
            border_width: 0.0,
        })
    }

    fn scene(commands: Vec<Command>) -> Scene {
        Scene {
            size: Size::new(200.0, 200.0),
            scale: 1.0,
            background: Color::BLACK,
            commands,
        }
    }

    fn layer(children: Vec<Command>) -> Layer {
        Layer {
            bounds: Rect::new(0.0, 0.0, 100.0, 100.0),
            opacity: 1.0,
            shadow: None,
            inner_shadow: None,
            blur: 0.0,
            blur_opaque: false,
            color_matrix: None,
            blend: BlendMode::Normal,
            transform: None,
            mask: None,
            children,
        }
    }

    #[test]
    fn a_rect_is_drawn_one_point_past_its_edge_for_anti_aliasing() {
        let s = scene(vec![rect(10.0, 10.0, 20.0, 20.0)]);
        assert_eq!(items(&s)[0].drawn, Rect::new(9.0, 9.0, 22.0, 22.0));
    }

    #[test]
    fn clips_limit_what_is_drawn() {
        let s = scene(vec![Command::Clip(Clip {
            rect: Rect::new(0.0, 0.0, 15.0, 15.0),
            radii: CornerRadii::default(),
            children: vec![rect(10.0, 10.0, 20.0, 20.0)],
        })]);
        assert_eq!(items(&s)[0].drawn, Rect::new(9.0, 9.0, 6.0, 6.0));
    }

    #[test]
    fn scrolling_content_moves_by_the_offset_and_stays_in_the_viewport() {
        let s = scene(vec![Command::Scroll(Scroll {
            id: 1,
            viewport: Rect::new(0.0, 0.0, 50.0, 50.0),
            offset: Point::new(0.0, 30.0),
            children: vec![rect(0.0, 40.0, 20.0, 100.0)],
        })]);
        assert_eq!(items(&s)[0].drawn, Rect::new(0.0, 9.0, 21.0, 41.0));
    }

    #[test]
    fn layer_effects_widen_what_their_content_can_change() {
        let mut l = layer(vec![rect(40.0, 40.0, 10.0, 10.0)]);
        l.blur = 5.0;
        l.shadow = Some(Shadow {
            radius: 4.0,
            x: 20.0,
            ..Shadow::default()
        });
        let s = scene(vec![Command::Layer(Box::new(l))]);
        let drawn = items(&s)[0].drawn;
        let content = Rect::new(39.0, 39.0, 12.0, 12.0);
        assert!(drawn.intersection(content) == content, "keeps the content");
        assert!(
            drawn.max_x() >= 51.0 + 20.0 + 8.0,
            "the shadow reaches 20 points right plus its blur: {drawn:?}"
        );
        assert!(
            drawn.min_x() <= 39.0 - 10.0,
            "the blur reaches past the left edge: {drawn:?}"
        );
    }

    #[test]
    fn a_layer_transform_moves_the_bounds_with_it() {
        let mut l = layer(vec![rect(10.0, 10.0, 10.0, 10.0)]);
        l.transform = Some(LayerTransform::rotate_scale(
            0.0,
            2.0,
            2.0,
            Point::new(0.0, 0.0),
        ));
        let s = scene(vec![Command::Layer(Box::new(l))]);
        assert_eq!(items(&s)[0].drawn, Rect::new(18.0, 18.0, 24.0, 24.0));
    }

    #[test]
    fn backdrop_fills_and_blend_layers_are_readers() {
        let backdrop = Command::Rect(RectCommand {
            fill: ShapeStyle::Backdrop(BackdropFill {
                blur: 10.0,
                ..BackdropFill::default()
            }),
            ..match rect(50.0, 50.0, 20.0, 20.0) {
                Command::Rect(r) => r,
                _ => unreachable!(),
            }
        });
        let s = scene(vec![rect(0.0, 0.0, 5.0, 5.0), backdrop]);
        let found = items(&s);
        assert!(found[0].reader.is_none());
        let reader = found[1].reader.unwrap();
        assert!(
            reader
                .reads
                .outset(-1.0)
                .intersection(reader.draws.outset(-1.0))
                == reader.draws.outset(-1.0)
        );
        assert!(reader.reads.width > reader.draws.width + 30.0);

        let mut l = layer(vec![
            rect(10.0, 10.0, 10.0, 10.0),
            rect(60.0, 60.0, 10.0, 10.0),
        ]);
        l.blend = BlendMode::Multiply;
        let blended = scene(vec![Command::Layer(Box::new(l))]);
        let items = items(&blended);
        assert_eq!(items[0].reader, items[1].reader);
        assert_eq!(
            items[0].reader.unwrap().draws,
            Rect::new(9.0, 9.0, 62.0, 62.0)
        );
    }

    #[test]
    fn same_drawing_compares_the_leaf_and_the_containers_around_it() {
        let inside = |clip: f32| {
            scene(vec![Command::Clip(Clip {
                rect: Rect::new(0.0, 0.0, clip, 100.0),
                radii: CornerRadii::default(),
                children: vec![rect(1.0, 1.0, 5.0, 5.0)],
            })])
        };
        let (a, b, c) = (inside(50.0), inside(50.0), inside(60.0));
        assert!(items(&a)[0].same_drawing(&items(&b)[0]));
        assert!(!items(&a)[0].same_drawing(&items(&c)[0]));
        let shadow = Command::BoxShadow(BoxShadowCommand {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            radii: CornerRadii::default(),
            color: Color::BLACK,
            radius: 6.0,
        });
        assert_eq!(
            items(&scene(vec![shadow]))[0].drawn,
            Rect::new(-13.0, -13.0, 36.0, 36.0)
        );
    }
}
