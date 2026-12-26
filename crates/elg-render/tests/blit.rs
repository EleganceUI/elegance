//! Copying an image into a target that keeps its channels in another order, as a window's surface
//! often does.

mod common;

use common::*;
use elg_geometry::{CornerRadii, Rect};
use elg_paint::Color;
use elg_render::gpu::{Blit, Renderer, SharedBlit, TARGET_FORMAT, Target};

/// An image of the size of `like`, in `format`, as the target of a blit.
fn target_in(
    context: &elg_render::gpu::GpuContext,
    like: &Target,
    format: wgpu::TextureFormat,
) -> Target {
    target_sized(context, (like.width, like.height), format)
}

/// An image of `size`, in `format`, as the target of a blit.
fn target_sized(
    context: &elg_render::gpu::GpuContext,
    size: (u32, u32),
    format: wgpu::TextureFormat,
) -> Target {
    let texture = context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("blit target"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

    Target {
        texture,
        view,
        width: size.0,
        height: size.1,
    }
}

fn picture(context: &elg_render::gpu::GpuContext) -> Target {
    // Colours that tell the channels apart, and a soft edge.
    let scene = scene(
        20,
        12,
        Color::new(0.1, 0.4, 0.9, 1.0),
        vec![rect(
            Rect::new(3.5, 2.5, 9.0, 6.0),
            CornerRadii::all(3.0),
            Color::new(0.9, 0.2, 0.1, 1.0),
        )],
    );
    let target = Target::offscreen(context, 20, 12);

    Renderer::new().render(context, &scene, &target);

    target
}

#[test]
fn an_image_copied_into_a_target_of_its_own_format_is_the_same_image() {
    let Some(context) = context() else { return };
    let image = picture(&context);
    let copy = target_in(&context, &image, TARGET_FORMAT);

    Blit::default().draw(
        &context,
        &image.view,
        &copy.view,
        TARGET_FORMAT,
        (image.width, image.height),
        [0.0; 4],
    );

    assert_eq!(copy.read_pixels(&context), image.read_pixels(&context));
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn an_image_copied_into_a_bgra_target_has_its_red_and_blue_swapped_and_nothing_else_changed() {
    let Some(context) = context() else { return };
    let image = picture(&context);
    let bgra = target_in(&context, &image, wgpu::TextureFormat::Bgra8UnormSrgb);

    Blit::default().draw(
        &context,
        &image.view,
        &bgra.view,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        (image.width, image.height),
        [0.0; 4],
    );

    let before = image.read_pixels(&context);
    let after = bgra.read_pixels(&context);

    assert_eq!(before.len(), after.len());

    for (rgba, bgra) in before.chunks(4).zip(after.chunks(4)) {
        assert_eq!(
            [rgba[2], rgba[1], rgba[0], rgba[3]],
            [bgra[0], bgra[1], bgra[2], bgra[3]]
        );
    }

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_target_that_is_not_srgb_is_drawn_into_through_an_srgb_view_with_the_same_bytes() {
    let Some(context) = context() else { return };
    let image = picture(&context);

    let texture = context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("plain bgra"),
        size: wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[wgpu::TextureFormat::Bgra8UnormSrgb],
        texture_binding_view_dimension: None,
    });

    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(wgpu::TextureFormat::Bgra8UnormSrgb),
        ..Default::default()
    });

    Blit::default().draw(
        &context,
        &image.view,
        &view,
        wgpu::TextureFormat::Bgra8UnormSrgb,
        (image.width, image.height),
        [0.0; 4],
    );

    let plain = Target {
        texture,
        view,
        width: image.width,
        height: image.height,
    };
    let before = image.read_pixels(&context);
    let after = plain.read_pixels(&context);

    for (rgba, bgra) in before.chunks(4).zip(after.chunks(4)) {
        assert_eq!(
            [rgba[2], rgba[1], rgba[0], rgba[3]],
            [bgra[0], bgra[1], bgra[2], bgra[3]]
        );
    }

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_blit_goes_on_working_after_the_device_is_replaced() {
    let Some(mut context) = context() else { return };
    let mut blit = Blit::default();

    let image = picture(&context);
    let copy = target_in(&context, &image, TARGET_FORMAT);

    blit.draw(
        &context,
        &image.view,
        &copy.view,
        TARGET_FORMAT,
        (image.width, image.height),
        [0.0; 4],
    );

    context.lose_device();
    assert!(context.recover().unwrap());

    // Everything made before is gone with the device; make the image again on the new one.
    let image = picture(&context);
    let copy = target_in(&context, &image, TARGET_FORMAT);

    blit.draw(
        &context,
        &image.view,
        &copy.view,
        TARGET_FORMAT,
        (image.width, image.height),
        [0.0; 4],
    );

    assert_eq!(copy.read_pixels(&context), image.read_pixels(&context));
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn an_image_copied_into_a_larger_target_is_in_its_top_left_corner_unscaled_with_the_margin_around_it()
 {
    let Some(context) = context() else { return };
    let image = picture(&context);
    let size = (image.width + 7, image.height + 5);
    let larger = target_sized(&context, size, TARGET_FORMAT);
    // Opaque green, linear and premultiplied: its bytes in an sRGB image are 0, 255, 0, 255.
    let margin = [0.0, 1.0, 0.0, 1.0];

    Blit::default().draw(
        &context,
        &image.view,
        &larger.view,
        TARGET_FORMAT,
        (image.width, image.height),
        margin,
    );

    let before = image.read_pixels(&context);
    let after = larger.read_pixels(&context);
    let pixel = |bytes: &[u8], width: u32, x: u32, y: u32| {
        let at = ((y * width + x) * 4) as usize;

        [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]
    };

    for y in 0..size.1 {
        for x in 0..size.0 {
            let inside = x < image.width && y < image.height;
            let expected = if inside {
                pixel(&before, image.width, x, y)
            } else {
                [0, 255, 0, 255]
            };

            assert_eq!(pixel(&after, size.0, x, y), expected, "at {x}, {y}");
        }
    }

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn two_blits_sharing_a_pool_draw_identically_and_recover_after_device_loss() {
    let Some(mut context) = context() else { return };
    let shared = SharedBlit::default();
    let mut first = Blit::with_shared(shared.clone());
    let mut second = Blit::default();

    second.share_pipelines(&shared);

    let image = picture(&context);
    let copy_a = target_in(&context, &image, TARGET_FORMAT);
    let copy_b = target_in(&context, &image, TARGET_FORMAT);

    first.draw(
        &context,
        &image.view,
        &copy_a.view,
        TARGET_FORMAT,
        (image.width, image.height),
        [0.0; 4],
    );
    second.draw(
        &context,
        &image.view,
        &copy_b.view,
        TARGET_FORMAT,
        (image.width, image.height),
        [0.0; 4],
    );

    let expected = image.read_pixels(&context);

    assert_eq!(copy_a.read_pixels(&context), expected);
    assert_eq!(copy_b.read_pixels(&context), expected);

    context.lose_device();
    assert!(context.recover().unwrap());
    shared.clear();

    let image = picture(&context);
    let copy_c = target_in(&context, &image, TARGET_FORMAT);

    second.draw(
        &context,
        &image.view,
        &copy_c.view,
        TARGET_FORMAT,
        (image.width, image.height),
        [0.0; 4],
    );

    assert_eq!(copy_c.read_pixels(&context), image.read_pixels(&context));
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}
