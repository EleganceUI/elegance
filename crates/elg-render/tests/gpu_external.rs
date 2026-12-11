//! Frames in GPU memory that a platform imported: they are drawn without a copy through the CPU,
//! and are given back when nothing shows them any more.

mod common;

use common::*;
use elg_geometry::Rect;
use elg_paint::Color;
use elg_render::display::{
    ArmedFrame, Command, ContentMode, ExternalFrame, FrameSlot, FrameSource, ReleaseDelivery,
    ReleaseStatus, VideoCommand,
};
use elg_render::gpu::{GpuContext, ImportedTexture};
use std::any::Any;
use std::sync::{Arc, Mutex};

/// A square of 4 by 4 pixels in one colour, with a view that reads its colour as sRGB, as a frame
/// that a producer made is.
fn texture(context: &GpuContext, rgba: [u8; 4]) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("a frame of a producer"),
        size: wgpu::Extent3d {
            width: 4,
            height: 4,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        texture_binding_view_dimension: None,
    });
    let pixels: Vec<u8> = (0..16).flat_map(|_| rgba).collect();

    context.queue.write_texture(
        texture.as_image_copy(),
        &pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(16),
            rows_per_image: Some(4),
        },
        wgpu::Extent3d {
            width: 4,
            height: 4,
            depth_or_array_layers: 1,
        },
    );

    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
        ..Default::default()
    });

    (texture, view)
}

type Released = Arc<Mutex<Vec<(ReleaseStatus, u64)>>>;

/// A frame of one colour, whose release is noted in `released`.
fn frame(context: &GpuContext, rgba: [u8; 4], token: u64, released: &Released) -> Arc<ArmedFrame> {
    let (texture, view) = texture(context, rgba);
    let told = released.clone();
    let delivery = ReleaseDelivery::new(
        token,
        Box::new(move |release| {
            told.lock().unwrap().push((release.status, release.token));
        }),
    );
    let imported = ImportedTexture::new(
        context.generation(),
        texture,
        view,
        Box::new(|release| release.deliver(ReleaseStatus::Ok, None)),
    );

    ArmedFrame::new(Box::new(imported), delivery)
}

fn video(slot: &Arc<FrameSlot>) -> Command {
    Command::Video(VideoCommand {
        rect: Rect::new(0.0, 0.0, 4.0, 4.0),
        uv: Rect::new(0.0, 0.0, 1.0, 1.0),
        source: slot.clone(),
        frame_version: slot.version(),
        opacity: 1.0,
        content_mode: Some(ContentMode::Fill),
    })
}

#[test]
fn a_frame_in_gpu_memory_is_drawn_with_its_own_colours_and_no_pixels_of_its_own() {
    let Some(context) = context() else { return };
    let released = Released::default();
    let slot = FrameSlot::new();

    // The bytes are sRGB-encoded colour, with straight alpha.
    let armed = frame(&context, [200, 100, 50, 255], 1, &released);

    assert!(slot.push_external(armed, 4, 4).is_none());

    let shown = draw(&context, &scene(4, 4, Color::BLACK, vec![video(&slot)]));

    for (x, y) in [(0, 0), (3, 0), (1, 2), (3, 3)] {
        let pixel = shown.at(x, y);

        assert!(near(pixel[0], 200, 2), "{pixel:?}");
        assert!(near(pixel[1], 100, 2), "{pixel:?}");
        assert!(near(pixel[2], 50, 2), "{pixel:?}");
        assert_eq!(pixel[3], 255);
    }
}

#[test]
fn a_frame_is_given_back_once_when_it_is_replaced_or_cleared_and_not_while_it_is_shown() {
    let Some(context) = context() else { return };
    let released = Released::default();
    let slot = FrameSlot::new();

    assert!(
        slot.push_external(frame(&context, [10, 10, 10, 255], 1, &released), 4, 4)
            .is_none()
    );

    let shown = scene(4, 4, Color::BLACK, vec![video(&slot)]);

    draw(&context, &shown);

    // Drawn, and still shown: not given back.
    assert!(released.lock().unwrap().is_empty());

    // The slot gives the frame it replaced back to the caller, which lets it go.
    let before = slot.push_external(frame(&context, [20, 20, 20, 255], 2, &released), 4, 4);

    assert!(released.lock().unwrap().is_empty());

    drop(before);

    assert_eq!(*released.lock().unwrap(), [(ReleaseStatus::Ok, 1)]);

    slot.clear();

    assert_eq!(
        *released.lock().unwrap(),
        [(ReleaseStatus::Ok, 1), (ReleaseStatus::Ok, 2)]
    );
}

/// A frame that is not of this renderer's kind.
#[derive(Debug)]
struct Strange;

impl ExternalFrame for Strange {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn retire(self: Box<Self>, release: ReleaseDelivery) {
        release.deliver(ReleaseStatus::Ok, None);
    }
}

#[test]
fn a_frame_the_renderer_cannot_read_draws_nothing_and_does_no_harm() {
    let Some(context) = context() else { return };
    let released = Released::default();
    let slot = FrameSlot::new();
    let told = released.clone();
    let delivery = ReleaseDelivery::new(
        9,
        Box::new(move |release| told.lock().unwrap().push((release.status, release.token))),
    );

    slot.push_external(ArmedFrame::new(Box::new(Strange), delivery), 4, 4);

    let shown = draw(
        &context,
        &scene(4, 4, Color::new(0.0, 0.0, 1.0, 1.0), vec![video(&slot)]),
    );

    // The background, whatever the frame says.
    assert_eq!(shown.at(1, 1), [0, 0, 255, 255]);

    slot.clear();

    assert_eq!(*released.lock().unwrap(), [(ReleaseStatus::Ok, 9)]);
}

#[test]
fn a_texture_that_is_not_the_size_of_its_frame_draws_nothing() {
    let Some(context) = context() else { return };
    let released = Released::default();
    let slot = FrameSlot::new();

    // The texture is 4 by 4, and the frame says 8 by 8.
    slot.push_external(frame(&context, [200, 100, 50, 255], 1, &released), 8, 8);

    let shown = draw(
        &context,
        &scene(4, 4, Color::new(0.0, 0.0, 1.0, 1.0), vec![video(&slot)]),
    );

    assert_eq!(shown.at(1, 1), [0, 0, 255, 255]);
}

#[test]
fn a_source_that_had_frames_in_gpu_memory_draws_frames_of_pixels_after_them() {
    use elg_render::display::{FrameData, PixelFormat};
    use elg_render::gpu::{Renderer, Target};

    let Some(context) = context() else { return };
    let released = Released::default();
    let slot = FrameSlot::new();
    let scene = scene(4, 4, Color::BLACK, vec![video(&slot)]);

    // One renderer for both, which keeps what it made for the source between them.
    let mut renderer = Renderer::new();
    let target = Target::offscreen(&context, 4, 4);

    slot.push_external(frame(&context, [200, 100, 50, 255], 1, &released), 4, 4);
    renderer.render(&context, &scene, &target);

    // The next frame is bytes of the same size, in the same slot.
    slot.push(FrameData {
        format: PixelFormat::Bgra,
        width: 4,
        height: 4,
        pixels: vec![255; 4 * 4 * 4].into(),
        matrix: None,
        full_range: true,
    });
    renderer.render(&context, &scene, &target);

    let pixels = target.read_pixels(&context);

    assert_eq!(&pixels[(4 + 1) * 4..(4 + 1) * 4 + 4], [255, 255, 255, 255]);
}
