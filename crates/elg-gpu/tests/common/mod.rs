//! Helpers shared by the GPU tests: a context that follows `ELG_GPU_SOFTWARE`, scenes, and pixels.
#![allow(dead_code)]

use elg_display::{Command, PathCommand, RectCommand, Scene};
use elg_geometry::{CornerRadii, FillRule, Point, Polyline, Rect, Size};
use elg_gpu::{EffectsSetting, GpuContext, GpuOptions, Renderer, Target};
use elg_paint::{Color, ShapeStyle};
use std::sync::Arc;

/// A context for full effects, on the CPU adapter when `ELG_GPU_SOFTWARE=1`. `None` when the
/// machine has no adapter, so the test skips.
pub fn context() -> Option<GpuContext> {
    context_with(EffectsSetting::Full)
}

pub fn context_with(effects: EffectsSetting) -> Option<GpuContext> {
    match GpuContext::new(GpuOptions {
        effects,
        ..GpuOptions::from_env()
    }) {
        Ok(context) => {
            eprintln!("adapter: {} ({:?})", context.info().name, context.kind());
            Some(context)
        }
        Err(error) => {
            assert!(
                std::env::var("ELG_GPU_REQUIRED").is_err(),
                "no adapter, and ELG_GPU_REQUIRED is set: {error}"
            );
            eprintln!("skipping: {error}");
            None
        }
    }
}

pub fn rect(rect: Rect, radii: CornerRadii, fill: impl Into<ShapeStyle>) -> Command {
    Command::Rect(RectCommand {
        rect,
        radii,
        fill: fill.into(),
        border: Color::CLEAR,
        border_width: 0.0,
    })
}

pub fn path(
    polygons: &[&[(f32, f32)]],
    bounds: Rect,
    offset: Point,
    fill: impl Into<ShapeStyle>,
    rule: FillRule,
) -> Command {
    let polygons = polygons
        .iter()
        .map(|points| Polyline {
            points: points.iter().map(|&(x, y)| Point::new(x, y)).collect(),
            closed: true,
        })
        .collect();
    Command::Path(PathCommand {
        polygons: Arc::new(polygons),
        bounds,
        scale: 1.0,
        offset,
        fill: fill.into(),
        rule,
    })
}

pub fn scene(width: u32, height: u32, background: Color, commands: Vec<Command>) -> Scene {
    Scene {
        size: Size::new(width as f32, height as f32),
        scale: 1.0,
        background,
        commands,
    }
}

pub struct Frame {
    pub pixels: Vec<u8>,
    pub width: usize,
}

impl Frame {
    pub fn at(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.width + x) * 4;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }
}

pub fn draw(context: &GpuContext, scene: &Scene) -> Frame {
    let (w, h) = (scene.size.width as u32, scene.size.height as u32);
    let target = Target::offscreen(context, w, h);
    let report = Renderer::new().render(context, scene, &target);
    assert_eq!(report.unsupported, 0);
    let frame = Frame {
        pixels: target.read_pixels(context),
        width: w as usize,
    };
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
    frame
}

pub fn near(actual: u8, expected: u8, tolerance: u8) -> bool {
    actual.abs_diff(expected) <= tolerance
}

/// A layer with only opacity: no effects.
pub fn layer(bounds: Rect, opacity: f32, children: Vec<Command>) -> Command {
    Command::Layer(Box::new(elg_display::Layer {
        bounds,
        opacity,
        shadow: None,
        inner_shadow: None,
        blur: 0.0,
        blur_opaque: false,
        color_matrix: None,
        blend: elg_paint::BlendMode::Normal,
        transform: None,
        mask: None,
        children,
    }))
}

pub const REGULAR: &[u8] =
    include_bytes!("../../../elg-text/tests/data/NotoSans-Regular-golden.ttf");

/// A font library holding the Noto Sans subset `copies` times, so each copy has its own glyphs on
/// the atlas page. Returns the library and the ids.
pub fn fonts(copies: usize) -> (Arc<elg_text::FontLibrary>, Vec<elg_text::FontId>) {
    let mut library = elg_text::FontLibrary::new();
    let mut ids = Vec::new();

    for index in 0..copies {
        let description = elg_text::FontDescription {
            family: format!("Noto Sans {index}"),
            weight: elg_text::Weight::REGULAR,
            italic: false,
        };

        ids.push(
            library
                .register(REGULAR, 0, description)
                .expect("the test font loads"),
        );
    }

    (Arc::new(library), ids)
}

/// A run of `text` in `font` at `size` points, its first baseline at `(x, y)`, in `color`.
pub fn text(
    library: &elg_text::FontLibrary,
    font: elg_text::FontId,
    text: &str,
    size: f32,
    (x, y): (f32, f32),
    color: Color,
) -> Command {
    let layout = library
        .layout(text, &elg_text::LayoutOptions::new(font, size))
        .expect("the font is registered");

    let mut glyphs = Vec::new();

    for line in layout.lines() {
        for glyph in &line.glyphs {
            glyphs.push(elg_display::PlacedGlyph {
                glyph: glyph.glyph,
                x: x + glyph.x + glyph.x_offset,
                y: y - glyph.y_offset,
            });
        }
    }

    let bounds = Rect::new(x, y - layout.ascent(), layout.width(), layout.height());

    Command::Glyphs(elg_display::GlyphRun {
        font,
        kind: elg_text::FieldKind::Multi,
        size,
        color,
        glyphs,
        bounds,
    })
}

/// Draws `commands` with the fonts into a window of `width` by `height` at scale 1, over black.
pub fn draw_text(
    context: &elg_gpu::GpuContext,
    fonts: &Arc<elg_text::FontLibrary>,
    width: u32,
    height: u32,
    commands: Vec<Command>,
) -> Frame {
    let scene = scene(width, height, Color::BLACK, commands);
    let target = Target::offscreen(context, width, height);

    let mut renderer = Renderer::new();
    renderer.set_fonts(fonts.clone());
    renderer.render(context, &scene, &target);

    let frame = Frame {
        pixels: target.read_pixels(context),
        width: width as usize,
    };

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );

    frame
}
