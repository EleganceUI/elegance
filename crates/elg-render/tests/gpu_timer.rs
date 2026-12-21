//! The GPU time of the drawing of a frame, where the device has timestamps: it comes back, a frame or two after the
//! frame, without anything waiting for the GPU, and it is a time a frame can take.

use elg_geometry::{CornerRadii, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Command, RectCommand, Scene};
use elg_render::gpu::{FrameRenderer, GpuContext, GpuOptions, GpuTimer};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A window of rectangles, moved by `step` so that each frame draws something.
fn scene(step: u32) -> Scene {
    let commands = (0..200)
        .map(|index| {
            Command::Rect(RectCommand {
                rect: Rect::new(
                    ((index * 7 + step) % 380) as f32,
                    (index % 30) as f32 * 9.0,
                    20.0,
                    8.0,
                ),
                radii: CornerRadii::all(3.0),
                fill: ShapeStyle::Color(Color::new(0.2, 0.5, 0.9, 0.8)),
                border: Color::CLEAR,
                border_width: 0.0,
            })
        })
        .collect();

    Scene {
        size: Size::new(400.0, 300.0),
        scale: 1.0,
        background: Color::BLACK,
        commands,
    }
}

#[test]
fn the_drawing_of_a_frame_is_timed_on_a_device_with_timestamps_and_read_back_without_waiting() {
    let context = match GpuContext::new(GpuOptions::from_env()) {
        Ok(context) => context,
        Err(error) => {
            assert!(std::env::var("ELG_GPU_REQUIRED").is_err(), "{error}");
            eprintln!("skipping: {error}");

            return;
        }
    };
    let Some(mut timer) = GpuTimer::new(&context) else {
        eprintln!("skipping: the device has no timestamps");

        return;
    };
    let mut renderer = FrameRenderer::new();
    let mut read = 0;

    // A first frame, untimed and waited for: a software adapter (WARP) compiles the shaders of the pipelines on the
    // GPU's own time when they are first used, which took 1.4 s of the first timed frame on Windows' CI. What is timed
    // here is the drawing of a frame.
    renderer.render_sized(&context, &Arc::new(scene(0)), (400, 300));
    let _ = context.device.poll(wgpu::PollType::wait_indefinitely());

    let started = Instant::now();

    // Frames are drawn between the marks until the time of one has come back: a few frames, at the pace of a screen.
    for step in 1..120 {
        timer.begin(&context);
        renderer.render_sized(&context, &Arc::new(scene(step)), (400, 300));
        timer.end(&context);

        read = timer.last_micros(&context);

        if read > 0 {
            break;
        }

        std::thread::sleep(Duration::from_millis(8));
    }

    // The frame that was timed was drawn since `started`: its time on the GPU is no longer than the time that went by,
    // as it would be if the ticks of the timestamps were read at another rate than the device's.
    let went_by = started.elapsed().as_micros();

    eprintln!("the drawing of a frame took {read} µs on the GPU, in {went_by} µs");

    assert!(read > 0, "no time came back");
    assert!(
        u128::from(read) <= went_by,
        "{read} µs on the GPU, in {went_by} µs that went by"
    );
}
