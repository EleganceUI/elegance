//! A real window resized again and again: on Vulkan each size is a new swapchain, and making it does not wait for
//! the device to go idle. The swapchain it replaces is retired and destroyed once the GPU is past it (the
//! change to wgpu-hal in `third_party`), so a resize costs no refresh of the screen where waiting for the
//! device waits for the image on it. What wgpu does is read from its own marks of its work
//! (`vkDeviceWaitIdle`, `destroy retired swapchain`), which reach puffin here.
//!
//! One program, as winit makes one event loop to a process. With no display it says so and ends well; the
//! adapter must be one that can present, which under a virtual X server is the CPU one: run it with
//! `ELG_GPU_SOFTWARE=1`.

use elg_geometry::{Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::windowing::WinitPlatform;
use elg_platform::{Event, Platform, WindowDesc};
use elg_render::display::{Command, RectCommand, Scene};
use elg_render::gpu::{GpuContext, GpuOptions};
use elg_render::{FrameMailbox, FrameOutcome, RenderCommand, RenderThread, WindowFrame, WindowId};
use profiling::puffin::{self, GlobalFrameView, GlobalProfiler, Reader, ScopeCollection, Stream};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);

/// How many sizes the window is given.
const SIZES: u32 = 12;

fn main() {
    if !elg_platform::system_has_display() {
        println!("resize_smoke: no display, skipping");

        return;
    }

    match run() {
        Ok(()) => println!("resize_smoke: ok"),
        Err(message) => {
            eprintln!("resize_smoke: {message}");
            std::process::exit(1);
        }
    }
}

fn scene_for(pixels: (u32, u32), scale: f32) -> Arc<Scene> {
    let size = Size::new(pixels.0 as f32 / scale, pixels.1 as f32 / scale);

    let command = Command::Rect(RectCommand {
        rect: Rect::new(4.0, 4.0, size.width - 8.0, size.height - 8.0),
        radii: Default::default(),
        fill: ShapeStyle::Color(Color::new(0.3, 0.5, 0.9, 1.0)),
        border: Color::CLEAR,
        border_width: 0.0,
    });

    Arc::new(Scene {
        size,
        scale,
        background: Color::new(0.1, 0.1, 0.1, 1.0),
        commands: vec![command],
    })
}

/// Posts a frame of the window as it is now, and says what became of it.
fn frame(
    platform: &mut WinitPlatform,
    mailbox: &FrameMailbox<RenderCommand>,
    window: elg_platform::WindowId,
) -> Result<FrameOutcome, String> {
    let (pixels, scale) = {
        let window = platform.window(window).ok_or("the window is gone")?;

        (window.pixel_size(), window.scale())
    };

    let frame = WindowFrame::new(WindowId(1), pixels, scale, scene_for(pixels, scale));
    let sequence = mailbox.post_frame(frame);
    let end = Instant::now() + WAIT;

    while !mailbox.wait_until_done(sequence, Duration::from_millis(20)) {
        platform.poll_event();

        if Instant::now() > end {
            return Err(format!("frame {sequence} was not done in time"));
        }
    }

    // A frame whose image could not be shown (the window system gave no image to draw into: a window that was just
    // shown again, a compositor that has not taken the one before) is done and has no answer yet: the thread
    // tries again by itself and answers then. The answer is waited for, with the window system served meanwhile.
    let answer_by = Instant::now() + WAIT;
    let mut results = Vec::new();

    loop {
        mailbox.take_results(&mut results, false);

        if let Some(result) = results.iter().find(|r| r.sequence == sequence) {
            return Ok(result.outcome);
        }

        if Instant::now() > answer_by {
            return Err(format!("frame {sequence} has no outcome"));
        }

        platform.poll_event();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Asks the window for `size` points and waits until the system says it has another size.
fn resize(
    platform: &mut WinitPlatform,
    window: elg_platform::WindowId,
    size: (f32, f32),
) -> Result<(), String> {
    let before = platform.window(window).ok_or("no window")?.pixel_size();

    platform
        .window(window)
        .ok_or("no window")?
        .request_size(size);

    let end = Instant::now() + WAIT;
    let mut seen = Vec::new();

    while Instant::now() < end {
        let event = platform.wait_event(Some(Duration::from_millis(100)));

        if let Some(Event::Resized { pixel_size, .. }) = event
            && pixel_size != before
        {
            return Ok(());
        }

        // What came, for the message of a resize that does not.
        if let Some(event) = event
            && seen.len() < 20
        {
            seen.push(format!("{event:?}"));
        }
    }

    let known = platform.window(window).ok_or("no window")?;

    Err(format!(
        "the window was not resized to {size:?} points: it was {before:?} pixels and is {:?} at scale {}; the events were {seen:?}",
        known.pixel_size(),
        known.scale()
    ))
}

/// How many times the zone `name` ran, at any depth, in the frames that `view` has.
fn runs_of(view: &GlobalFrameView, name: &str) -> usize {
    let view = view.lock();
    let scopes = view.scope_collection();
    let mut runs = 0;

    // A frame that cannot be unpacked (where puffin packs them) counts for nothing.
    let unpacked = view.recent_frames().flat_map(|frame| frame.unpacked());

    for frame in unpacked {
        for info in frame.thread_streams.values() {
            runs += runs_in(&info.stream, Reader::from_start(&info.stream), scopes, name);
        }
    }

    runs
}

fn runs_in(stream: &Stream, reader: Reader<'_>, scopes: &ScopeCollection, name: &str) -> usize {
    let mut runs = 0;

    for scope in reader {
        let Ok(scope) = scope else {
            break;
        };

        let named = scopes
            .fetch_by_id(&scope.id)
            .is_some_and(|details| details.name() == name);

        if named {
            runs += 1;
        }

        if let Ok(inside) = Reader::with_offset(stream, scope.child_begin_position) {
            runs += runs_in(stream, inside, scopes, name);
        }
    }

    runs
}

fn run() -> Result<(), String> {
    let mut platform = WinitPlatform::new().map_err(|e| e.to_string())?;
    let window = platform
        .create_window(&WindowDesc {
            title: "Elegance resize".into(),
            size: (120.0, 80.0),
            ..WindowDesc::default()
        })
        .map_err(|e| e.to_string())?;

    // Only Vulkan makes a swapchain for each size: DirectX 12 and Metal keep theirs and resize it, so what is counted
    // below is of Vulkan alone, and elsewhere what is checked is that every size was shown.
    let backend = GpuContext::new(GpuOptions::from_env())
        .map(|context| context.info().backend)
        .map_err(|e| e.to_string())?;

    let handles = platform
        .window(window)
        .ok_or("no window")?
        .handles()
        .map_err(|e| e.to_string())?;

    // SAFETY: the window is kept until the render thread has removed it and stopped, as the end of this
    // function does in that order.
    let raw = unsafe { handles.raw_window() };
    let mailbox = Arc::new(FrameMailbox::new());

    let started = RenderThread::start(
        mailbox.clone(),
        GpuOptions::from_env(),
        Some((WindowId(1), raw)),
        false,
    );

    let thread = match started {
        Ok(thread) => thread,
        Err(error) => {
            if error.window_in_use {
                std::mem::forget(platform);
            }
            if std::env::var_os("ELG_GPU_REQUIRED").is_none() {
                println!("resize_smoke: no adapter that can present, skipping: {error}");

                return Ok(());
            }

            return Err(error.to_string());
        }
    };

    platform.window(window).ok_or("no window")?.show();

    if frame(&mut platform, &mailbox, window)? != FrameOutcome::Presented {
        return Err("the first frame was not presented".into());
    }

    // What wgpu does from here on is recorded.
    puffin::set_scopes_on(true);
    GlobalProfiler::lock().new_frame();

    let view = GlobalFrameView::default();
    let (custom_made_before, custom_destroyed_before) =
        elg_platform::windowing::vulkan_swapchain_stats();

    for step in 1..=SIZES {
        resize(&mut platform, window, (120.0 + 10.0 * step as f32, 80.0))?;

        if frame(&mut platform, &mailbox, window)? != FrameOutcome::Presented {
            return Err(format!("the frame of size {step} was not presented"));
        }
    }

    GlobalProfiler::lock().new_frame();
    puffin::set_scopes_on(false);

    let (custom_made_after, custom_destroyed_after) =
        elg_platform::windowing::vulkan_swapchain_stats();
    let custom_made = custom_made_after.saturating_sub(custom_made_before);
    let custom_destroyed = custom_destroyed_after.saturating_sub(custom_destroyed_before);
    let made = runs_of(&view, "Device::create_swapchain");
    let waited = runs_of(&view, "vkDeviceWaitIdle");
    let destroyed = runs_of(&view, "destroy retired swapchain");
    // Custom swapchain zones also emit `Device::create_swapchain` / `destroy retired swapchain`
    // into puffin, so take the max with the atomic counters rather than double-counting.
    let total_made = made.max(custom_made);
    let total_destroyed = destroyed.max(custom_destroyed);

    println!(
        "resize_smoke: {SIZES} sizes, {total_made} swapchains made (custom {custom_made}), \
         {waited} waits for the device, {total_destroyed} retired swapchains destroyed (custom {custom_destroyed})"
    );

    if backend == wgpu::Backend::Vulkan {
        if total_made < SIZES as usize {
            return Err(format!(
                "{total_made} swapchains were made for {SIZES} sizes"
            ));
        }

        // Retired swapchains are destroyed without waiting for the device either by the patched
        // wgpu-hal or by the custom Vulkan swapchain path.
        if cfg!(feature = "patched-wgpu-hal") || custom_made > 0 {
            if waited > 0 {
                return Err(format!(
                    "making {total_made} swapchains waited {waited} times for the device to go idle"
                ));
            }

            // Each is destroyed at an acquire once the GPU is past it: the last one or two may still be waiting.
            if total_destroyed + 2 < total_made {
                return Err(format!(
                    "{total_destroyed} of {total_made} replaced swapchains were destroyed: the rest are kept"
                ));
            }
        }
    } else {
        println!(
            "resize_smoke: {backend:?} keeps its swapchain across sizes: every one of the {SIZES} sizes was shown, and no swapchain is counted"
        );
    }

    // The window is removed in the order that keeps its handles valid; what is left of its swapchains goes
    // with its surface.
    let removal = mailbox.post_command(RenderCommand::RemoveWindow(WindowId(1)));

    if !mailbox.wait_until_done(removal, WAIT) {
        return Err("the window was not removed in time".into());
    }

    let errors = thread.device_errors();

    if !thread.stop() {
        return Err("the render thread did not stop".into());
    }

    if errors > 0 {
        return Err(format!("the device reported {errors} errors"));
    }

    platform.destroy_window(window);

    Ok(())
}
