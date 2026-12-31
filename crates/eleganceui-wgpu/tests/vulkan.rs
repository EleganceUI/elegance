//! Frames drawn into the bridge on Vulkan, DX12, or Metal are published to the renderer of
//! Elegance, imported into its device, drawn with their own pixels, and freed once the renderer
//! gives them back. These need a supported GPU adapter, and skip without one (`ELG_GPU_REQUIRED=1`
//! makes that a failure).

mod common;

use common::{
    NORMAL, Setup, assert_pixels, bridge, config, drawn, gradient, open_fds, pixel, start, wait_for,
};
use eleganceui_wgpu::{Error, GpuImageError, wgpu};
use elg_core::ui_tasks::run_ui_tasks;

const WIDTH: u32 = 8;
const HEIGHT: u32 = 4;

#[test]
fn a_frame_drawn_into_the_bridge_is_shown_with_its_pixels_in_either_channel_order() {
    let Some((context, _reset)) = start(NORMAL) else {
        return;
    };

    for format in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Bgra8Unorm,
    ] {
        let (mut bridge, image) = bridge(&context, config(WIDTH, HEIGHT, format, 2));
        let pipeline = gradient(bridge.device(), format);

        bridge
            .render(|frame| {
                frame.render_pass(Default::default(), |pass| {
                    pass.set_pipeline(&pipeline);
                    pass.draw(0..3, 0..1);
                });
            })
            .expect("a frame");

        let pixels = drawn(&context, &image, WIDTH, HEIGHT);

        assert_pixels(&pixels, WIDTH, HEIGHT, pixel);

        bridge.clear();
        wait_for("the frame to be given back", || bridge.in_flight() == 0);
    }

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_frame_is_given_back_once_another_replaces_it_and_when_the_image_is_cleared() {
    let Some((context, _reset)) = start(NORMAL) else {
        return;
    };
    let (mut bridge, image) = bridge(
        &context,
        config(WIDTH, HEIGHT, wgpu::TextureFormat::Rgba8Unorm, 4),
    );
    let red = wgpu::Color {
        r: 1.0,
        g: 0.2,
        b: 0.0,
        a: 1.0,
    };
    let blue = wgpu::Color {
        r: 0.0,
        g: 0.3,
        b: 1.0,
        a: 1.0,
    };

    bridge.clear_color(red).expect("a red frame");

    assert_eq!(bridge.in_flight(), 1);
    assert_pixels(
        &drawn(&context, &image, WIDTH, HEIGHT),
        WIDTH,
        HEIGHT,
        |_, _| [255, 51, 0, 255],
    );

    bridge.clear_color(blue).expect("a blue frame");

    // The red one is let go of, and nothing but it: the blue one is shown.
    wait_for("the red frame to be given back", || bridge.in_flight() == 1);
    assert_pixels(
        &drawn(&context, &image, WIDTH, HEIGHT),
        WIDTH,
        HEIGHT,
        |_, _| [0, 77, 255, 255],
    );

    bridge.clear();
    wait_for("the blue frame to be given back", || {
        bridge.in_flight() == 0
    });

    // Nothing is given back twice: the count does not go below none, and nothing is quarantined.
    std::thread::sleep(std::time::Duration::from_millis(100));

    assert_eq!(bridge.in_flight(), 0);
    assert_eq!(bridge.quarantined(), 0);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn the_frames_that_exist_are_bounded_by_the_budget() {
    let Some((context, _reset)) = start(NORMAL) else {
        return;
    };
    let (mut bridge, image) = bridge(
        &context,
        config(WIDTH, HEIGHT, wgpu::TextureFormat::Rgba8Unorm, 1),
    );

    bridge.clear_color(wgpu::Color::GREEN).expect("a frame");

    // The frame that is shown holds the only place.
    assert!(matches!(
        bridge.clear_color(wgpu::Color::RED),
        Err(Error::Busy)
    ));
    assert_eq!(bridge.in_flight(), 1);

    image.sender().clear();
    wait_for("the frame to be given back", || bridge.in_flight() == 0);

    assert!(bridge.clear_color(wgpu::Color::BLUE).is_ok());
    assert_eq!(bridge.in_flight(), 1);
}

#[test]
fn many_frames_never_exceed_the_budget_and_leave_nothing_behind() {
    let Some((context, _reset)) = start(NORMAL) else {
        return;
    };
    let (mut bridge, image) = bridge(
        &context,
        config(WIDTH, HEIGHT, wgpu::TextureFormat::Bgra8Unorm, 3),
    );

    // One frame and its end first, for what the device keeps open for itself.
    bridge.clear_color(wgpu::Color::RED).expect("a frame");
    bridge.clear();
    wait_for("the first frame to be given back", || {
        bridge.in_flight() == 0
    });

    let before = open_fds();
    let mut run = |frames: usize| {
        let mut made = 0;

        while made < frames {
            match bridge.clear_color(wgpu::Color::GREEN) {
                Ok(()) => made += 1,
                Err(Error::Busy) => std::thread::sleep(std::time::Duration::from_millis(2)),
                Err(error) => panic!("{error}"),
            }

            assert!(bridge.in_flight() <= 3);
        }

        bridge.clear();
        wait_for("every frame to be given back", || bridge.in_flight() == 0);
    };

    run(30);

    // The images wait to be drawn into again, each with a descriptor of its memory and one of its
    // semaphore (at most the three of the budget, of which one was there before)...
    let kept = open_fds();

    assert!(
        kept <= before + 2 * 2,
        "{before} descriptors before, {kept} after"
    );

    // ...and more frames use them again, and open no more.
    run(30);

    assert_eq!(
        open_fds(),
        kept,
        "descriptors of frames are closed or kept for the next"
    );
    // An image that was used before shows the colour that is drawn into it now.
    bridge.clear_color(wgpu::Color::BLUE).expect("a frame");

    assert_eq!(bridge.quarantined(), 0);
    assert_pixels(
        &drawn(&context, &image, WIDTH, HEIGHT),
        WIDTH,
        HEIGHT,
        |_, _| [0, 0, 255, 255],
    );
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_new_size_makes_the_next_frames_that_size_and_a_wrong_one_changes_nothing() {
    let Some((context, _reset)) = start(NORMAL) else {
        return;
    };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let (mut bridge, image) = bridge(&context, config(WIDTH, HEIGHT, format, 3));
    let pipeline = gradient(bridge.device(), format);
    let draw = |bridge: &mut eleganceui_wgpu::Bridge| {
        bridge
            .render(|frame| {
                frame.render_pass(Default::default(), |pass| {
                    pass.set_pipeline(&pipeline);
                    pass.draw(0..3, 0..1);
                });
            })
            .expect("a frame")
    };

    draw(&mut bridge);
    run_ui_tasks();

    assert_eq!(image.natural_size().width, WIDTH as f32);

    bridge.resize(16, 6).expect("a new size");

    let limit = bridge.device().limits().max_texture_dimension_2d;

    for (width, height) in [(0, 6), (16, 0), (limit + 1, 6), (16, limit + 1)] {
        assert!(matches!(
            bridge.resize(width, height),
            Err(Error::InvalidConfig)
        ));
    }

    draw(&mut bridge);
    run_ui_tasks();

    assert_eq!(
        (image.natural_size().width, image.natural_size().height),
        (16.0, 6.0)
    );
    assert_pixels(&drawn(&context, &image, 16, 6), 16, 6, pixel);

    bridge.clear();
    wait_for("the frames to be given back", || bridge.in_flight() == 0);
}

#[test]
fn a_frame_that_is_freed_before_the_renderer_submits_does_not_stop_the_next_ones() {
    let Some((context, _reset)) = start(NORMAL) else {
        return;
    };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let (mut bridge, image) = bridge(&context, config(WIDTH, HEIGHT, format, 3));

    for round in 0..3 {
        let (width, height) = (WIDTH + round, HEIGHT + round);

        // The first frame is replaced before anything of the renderer is submitted, so its queue
        // has yet to wait for the producer of it...
        bridge.clear_color(wgpu::Color::RED).expect("a red frame");
        bridge.clear_color(wgpu::Color::GREEN).expect("a frame");
        wait_for("the red frame to be given back", || bridge.in_flight() == 1);

        // ...and a new size frees it, with what its producer signals.
        bridge
            .resize(width + 1, height + 1)
            .expect("a size of its own");

        assert_pixels(
            &drawn(&context, &image, width, height),
            width,
            height,
            |_, _| [0, 255, 0, 255],
        );

        bridge.clear();
        wait_for("the green frame to be given back", || {
            bridge.in_flight() == 0
        });
    }

    assert_eq!(bridge.quarantined(), 0);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_frame_the_renderer_does_not_accept_is_freed_and_its_place_is_free_again() {
    let how = Setup {
        announce: false,
        ..NORMAL
    };
    let Some((context, _reset)) = start(how) else {
        return;
    };
    let (mut bridge, _image) = bridge(
        &context,
        config(WIDTH, HEIGHT, wgpu::TextureFormat::Rgba8Unorm, 1),
    );

    for _ in 0..3 {
        // No importer is announced: there is no renderer to show frames yet.
        assert!(matches!(
            bridge.clear_color(wgpu::Color::RED),
            Err(Error::Publish(GpuImageError::DeviceUnavailable))
        ));
        assert_eq!(bridge.in_flight(), 0);
    }

    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_renderer_that_cannot_wait_on_the_gpu_is_given_a_finished_frame() {
    // The device of the renderer is opened as wgpu opens it, without the extension that imports the
    // semaphores of a producer: where the producer has them, its frame is refused as it is and made
    // again after the CPU has waited. Where it has none the frame was finished at first.
    let how = Setup {
        platform_opens_device: false,
        ..NORMAL
    };
    let Some((context, _reset)) = start(how) else {
        return;
    };
    let (mut bridge, image) = bridge(
        &context,
        config(WIDTH, HEIGHT, wgpu::TextureFormat::Rgba8Unorm, 2),
    );

    bridge.clear_color(wgpu::Color::GREEN).expect("a frame");

    assert_pixels(
        &drawn(&context, &image, WIDTH, HEIGHT),
        WIDTH,
        HEIGHT,
        |_, _| [0, 255, 0, 255],
    );

    bridge.clear();
    wait_for("the frame to be given back", || bridge.in_flight() == 0);

    assert_eq!(bridge.quarantined(), 0);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}

#[test]
fn a_recycled_image_shows_what_is_drawn_into_it_now_and_not_what_it_had() {
    let Some((context, _reset)) = start(NORMAL) else {
        return;
    };
    let (mut bridge, image) = bridge(
        &context,
        config(WIDTH, HEIGHT, wgpu::TextureFormat::Rgba8Unorm, 2),
    );
    let colours = [
        (wgpu::Color::RED, [255, 0, 0, 255]),
        (wgpu::Color::GREEN, [0, 255, 0, 255]),
        (wgpu::Color::BLUE, [0, 0, 255, 255]),
        (wgpu::Color::WHITE, [255, 255, 255, 255]),
    ];

    // Two images and twelve frames: all but the first two are an image that was given back and
    // that had another colour.
    for round in 0..12 {
        let (colour, bytes) = colours[round % colours.len()];

        loop {
            match bridge.clear_color(colour) {
                Ok(()) => break,
                Err(Error::Busy) => std::thread::sleep(std::time::Duration::from_millis(2)),
                Err(error) => panic!("{error}"),
            }
        }

        assert_pixels(
            &drawn(&context, &image, WIDTH, HEIGHT),
            WIDTH,
            HEIGHT,
            |_, _| bytes,
        );
    }

    assert_eq!(bridge.quarantined(), 0);
    assert_eq!(
        context.errors().count(),
        0,
        "{:?}",
        context.errors().first()
    );
}
