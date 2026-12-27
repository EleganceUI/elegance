//! Optional offscreen pixel rendering when a GPU adapter is available.
//!
//! Nothing in this module runs unless a test explicitly creates a [`GpuContext`] or calls
//! [`render_scene`] / [`TestWindow::render_pixels`](crate::TestWindow::render_pixels).

use elg_core::Error;
use elg_render::display::Scene;
use elg_render::gpu::{GpuContext, GpuOptions, Renderer, Target};
use elg_ui::Fonts;

/// An RGBA8 pixel buffer read back from an offscreen render target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Pixels {
    /// Creates a pixel buffer from raw row-major RGBA8 bytes.
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;

        if data.len() != expected {
            return None;
        }

        Some(Self {
            width,
            height,
            data,
        })
    }

    /// Image width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Image height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Raw row-major RGBA8 bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// The `[r, g, b, a]` value at `(x, y)`, or `None` if out of bounds.
    pub fn at(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }

        let offset = (y as usize * self.width as usize + x as usize) * 4;

        Some([
            self.data[offset],
            self.data[offset + 1],
            self.data[offset + 2],
            self.data[offset + 3],
        ])
    }
}

/// Creates a headless GPU context using `options`.
pub fn gpu_context(options: GpuOptions) -> Result<GpuContext, Error> {
    GpuContext::new(options)
}

/// Returns whether a GPU adapter is available under `GpuOptions::from_env()`.
///
/// When `ELG_GPU_REQUIRED` is set in the environment and no adapter exists, this panics so CI does
/// not silently skip GPU tests.
pub fn have_gpu() -> bool {
    match GpuContext::new(GpuOptions::from_env()) {
        Ok(_) => true,
        Err(error) => {
            assert!(
                std::env::var("ELG_GPU_REQUIRED").is_err(),
                "no adapter, and ELG_GPU_REQUIRED is set: {error}"
            );
            eprintln!("skipping: {error}");

            false
        }
    }
}

/// Renders `scene` into an offscreen target on `context` and reads back its RGBA8 pixels.
///
/// The target size is `scene.size * scene.scale`, clamped to at least 1 by 1 pixel. Returns an
/// error if the renderer encounters unsupported commands or reports GPU device errors.
pub fn render_scene(
    context: &GpuContext,
    scene: &Scene,
    fonts: Option<&Fonts>,
) -> Result<Pixels, Error> {
    let scale = if scene.scale.is_finite() && scene.scale > 0.0 {
        scene.scale
    } else {
        1.0
    };
    let width = ((scene.size.width * scale).round() as i64).max(1) as u32;
    let height = ((scene.size.height * scale).round() as i64).max(1) as u32;
    let target = Target::offscreen(context, width, height);
    let mut renderer = Renderer::new();

    if let Some(fonts) = fonts {
        renderer.set_fonts(fonts.library().clone());
    }

    let report = renderer.render(context, scene, &target);

    if report.unsupported > 0 {
        return Err(Error::platform(format!(
            "renderer reported {} unsupported command(s)",
            report.unsupported
        )));
    }

    let data = target.read_pixels(context);

    if let Some(first) = context.errors().first() {
        return Err(Error::platform(format!("GPU device error: {first:?}")));
    }

    Pixels::new(width, height, data)
        .ok_or_else(|| Error::platform("offscreen readback size did not match target dimensions"))
}
