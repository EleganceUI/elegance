//! What the tests of the bridge share: a renderer context with the importer of the platform, frames
//! drawn into the bridge, and the pixels that the renderer draws of them.

// Each test file of the crate uses some of these.
#![allow(dead_code)]

use eleganceui_wgpu::{Bridge, Config, GpuImage, GpuImageOrigin, wgpu};
use elg_geometry::{Rect, Size};
use elg_paint::Color;
use elg_platform::gpu_image::backend;
use elg_render::display::{Command, ContentMode, Scene, VideoCommand, set_importer};
use elg_render::gpu::{
    GpuContext, GpuOptions, Renderer, Target, announce_importer, set_external_backend,
};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The importer of the process and its backend are shared by the tests of a file.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Puts the process back as it was when the test ends, even when it fails.
pub struct Reset(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Drop for Reset {
    fn drop(&mut self) {
        set_importer(None);
        set_external_backend(None);
    }
}

/// How the renderer is made: with the importer of the platform announced for it or not, and
/// whether the platform opened its device (which is what lets it import semaphores).
#[derive(Clone, Copy)]
pub struct Setup {
    pub announce: bool,
    pub platform_opens_device: bool,
}

pub const NORMAL: Setup = Setup {
    announce: true,
    platform_opens_device: true,
};

/// A context on a Vulkan adapter. None when the machine has none, unless the test is required to run.
pub fn start(how: Setup) -> Option<(GpuContext, Reset)> {
    let lock = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let required = std::env::var("ELG_GPU_REQUIRED").is_ok();
    let reset = Reset(lock);

    if how.platform_opens_device {
        set_external_backend(backend());
    }

    let context = match GpuContext::new(GpuOptions::from_env()) {
        Ok(context) => context,
        Err(error) => {
            assert!(
                !required,
                "no adapter, and ELG_GPU_REQUIRED is set: {error}"
            );
            eprintln!("skipping: {error}");

            return None;
        }
    };

    let info = context.info();

    eprintln!("adapter: {} ({:?})", info.name, info.backend);

    let supported = matches!(
        info.backend,
        wgpu::Backend::Vulkan | wgpu::Backend::Dx12 | wgpu::Backend::Metal
    );
    if !supported {
        assert!(
            !required,
            "the adapter ({:?}) has no GPU image backend",
            info.backend
        );
        eprintln!(
            "skipping: the adapter ({:?}) has no GPU image backend",
            info.backend
        );

        return None;
    }

    if !how.platform_opens_device {
        set_external_backend(backend());
    }

    if how.announce && announce_importer(&context).is_none() {
        assert!(!required, "no importer for {:?}", info.backend);
        eprintln!("skipping: no importer for {:?}", info.backend);

        return None;
    }

    Some((context, reset))
}

pub fn config(width: u32, height: u32, format: wgpu::TextureFormat, max_frames: usize) -> Config {
    Config {
        width,
        height,
        origin: GpuImageOrigin::TopLeft,
        format,
        max_frames,
    }
}

/// A bridge on the adapter of the renderer: the same physical GPU, as sharing needs.
pub fn bridge(context: &GpuContext, config: Config) -> (Bridge, GpuImage) {
    pollster::block_on(Bridge::new(&context.adapter, config)).expect("a bridge")
}

/// The image drawn the way a view draws it into a target of `width` by `height`, and read back as
/// RGBA.
pub fn drawn(context: &GpuContext, image: &GpuImage, width: u32, height: u32) -> Vec<u8> {
    let source = image.source();
    let video = VideoCommand {
        rect: Rect::new(0.0, 0.0, width as f32, height as f32),
        uv: Rect::new(0.0, 0.0, 1.0, 1.0),
        frame_version: source.version(),
        source,
        opacity: 1.0,
        content_mode: Some(ContentMode::Fill),
    };
    let scene = Scene {
        size: Size::new(width as f32, height as f32),
        scale: 1.0,
        background: Color::BLACK,
        commands: vec![Command::Video(video)],
    };
    let target = Target::offscreen(context, width, height);
    let report = Renderer::new().render(context, &scene, &target);

    assert_eq!(report.unsupported, 0);

    target.read_pixels(context)
}

/// A pixel of the picture: every one has colours of its own, so that a flip or a swap is seen.
pub fn pixel(x: u32, y: u32) -> [u8; 4] {
    [
        (30 + 9 * x) as u8,
        (40 + 17 * y) as u8,
        (200 - 3 * (x + y)) as u8,
        255,
    ]
}

pub fn assert_pixels(pixels: &[u8], width: u32, height: u32, want: impl Fn(u32, u32) -> [u8; 4]) {
    for y in 0..height {
        for x in 0..width {
            let at = ((y * width + x) * 4) as usize;
            let want = want(x, y);
            let got = &pixels[at..at + 4];

            assert!(
                got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2),
                "pixel ({x}, {y}) is {got:?}, and should be {want:?}"
            );
        }
    }
}

pub fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);

    while !done() {
        assert!(Instant::now() < limit, "timed out waiting for {what}");

        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The pipeline that draws `pixel(x, y)` into a texture of `format`.
pub fn gradient(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("gradient"),
        source: wgpu::ShaderSource::Wgsl(
            "
            @vertex
            fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
                var corners = array<vec2<f32>, 3>(
                    vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
                return vec4<f32>(corners[i], 0.0, 1.0);
            }

            @fragment
            fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
                let x = floor(p.x);
                let y = floor(p.y);
                return vec4<f32>(
                    (30.0 + 9.0 * x) / 255.0,
                    (40.0 + 17.0 * y) / 255.0,
                    (200.0 - 3.0 * (x + y)) / 255.0,
                    1.0);
            }
            "
            .into(),
        ),
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("gradient"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// How many descriptors this process holds.
pub fn open_fds() -> usize {
    std::fs::read_dir("/proc/self/fd").map_or(0, |fds| fds.count())
}
