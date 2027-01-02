//! Real-window smoke test for dynamically opening, focusing, and closing a secondary window
//! after `App::run()` has started.

use elg_app::{App, Built, FrameRequest, WindowContent, WindowDesc, WindowHandle};
use elg_core::ErrorKind;
use elg_geometry::{CornerRadii, Rect};
use elg_paint::{Color, ShapeStyle};
use elg_platform::raw_window_handle::RawWindowHandle;
use elg_render::display::{Command, RectCommand, Scene};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn main() {
    if !elg_platform::system_has_display() {
        println!("multi_window_smoke: no display, skipping");

        return;
    }

    let finished = Arc::new(AtomicBool::new(false));
    let watchdog_done = finished.clone();

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(30));

        if !watchdog_done.load(Ordering::SeqCst) {
            eprintln!("multi_window_smoke: timed out after 30s");
            std::process::exit(1);
        }
    });

    let result = run();
    finished.store(true, Ordering::SeqCst);

    match result {
        Ok(()) => println!("multi_window_smoke: ok"),
        Err(message) => {
            eprintln!("multi_window_smoke: {message}");
            std::process::exit(1);
        }
    }
}

type FirstFrameHook = Box<dyn FnOnce(&FrameRequest)>;

struct SolidContent {
    color: Color,
    frames: Rc<Cell<u32>>,
    on_first_frame: Option<FirstFrameHook>,
}

impl WindowContent for SolidContent {
    fn build(&mut self, request: &FrameRequest) -> Built {
        let number = self.frames.get() + 1;

        self.frames.set(number);

        if number == 1
            && let Some(hook) = self.on_first_frame.take()
        {
            hook(request);
        }

        Built {
            scene: Scene {
                size: request.size,
                scale: request.scale,
                background: self.color,
                commands: vec![Command::Rect(RectCommand {
                    rect: Rect::new(8.0, 8.0, 24.0, 24.0),
                    radii: CornerRadii::all(4.0),
                    fill: ShapeStyle::Color(Color::WHITE),
                    border: Color::CLEAR,
                    border_width: 0.0,
                })],
            },
            animating: false,
        }
    }
}

/// Whether the window has the handle that the window system of this platform gives.
fn has_handle_of_the_system(window: &WindowHandle) -> bool {
    let Some(native) = window.native_handles() else {
        return false;
    };

    match native.window {
        RawWindowHandle::Win32(_) => cfg!(windows),
        RawWindowHandle::AppKit(_) => cfg!(target_os = "macos"),
        RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_) | RawWindowHandle::Wayland(_) => {
            cfg!(target_os = "linux")
        }
        _ => false,
    }
}

fn run() -> Result<(), String> {
    let app = App::new();
    let app_handle = app.handle();
    let primary_frames = Rc::new(Cell::new(0_u32));
    let secondary_frames = Rc::new(Cell::new(0_u32));
    let events = Rc::new(RefCell::new(Vec::<&'static str>::new()));

    let secondary_frames_in = secondary_frames.clone();
    let events_in = events.clone();

    app.window(
        WindowDesc::new("Multi-window primary").size(180, 120),
        SolidContent {
            color: Color::new(0.15, 0.2, 0.3, 1.0),
            frames: primary_frames.clone(),
            on_first_frame: Some(Box::new(move |request| {
                if has_handle_of_the_system(&request.window) {
                    events_in.borrow_mut().push("primary-has-handle");
                }

                let primary_window = request.window.clone();
                let secondary_frames = secondary_frames_in.clone();
                let events = events_in.clone();

                request.window.on_presented(move |was| {
                    if !was {
                        primary_window.close();
                        return;
                    }

                    events.borrow_mut().push("primary-presented");

                    let sec_events = events.clone();
                    let sec_frames = secondary_frames.clone();
                    let secondary = app_handle
                        .open_window(
                            WindowDesc::new("Multi-window secondary")
                                .size(160, 100)
                                .position(100, 100),
                            SolidContent {
                                color: Color::new(0.25, 0.15, 0.3, 1.0),
                                frames: sec_frames,
                                on_first_frame: Some(Box::new(move |sec_req| {
                                    let sec_window = sec_req.window.clone();
                                    let sec_events = sec_events.clone();

                                    sec_req.window.on_presented(move |was| {
                                        if was {
                                            sec_events.borrow_mut().push("secondary-presented");
                                        }
                                        sec_window.close();
                                    });
                                    sec_req.window.request_frame();
                                })),
                            },
                        )
                        .expect("open secondary window");

                    secondary.focus();

                    let close_events = events.clone();
                    let close_primary = primary_window.clone();
                    secondary.on_close(move || {
                        close_events.borrow_mut().push("secondary-closed");
                        close_primary.close();
                    });
                });

                request.window.request_frame();
            })),
        },
    );

    match app.run() {
        Ok(_) => {}
        Err(error)
            if error.kind() == ErrorKind::Gpu && std::env::var_os("ELG_GPU_REQUIRED").is_none() =>
        {
            println!("multi_window_smoke: no adapter that can present, skipping: {error}");

            return Ok(());
        }
        Err(error) => return Err(format!("the run failed: {error}")),
    }

    let seen = events.borrow().clone();
    if seen
        != vec![
            "primary-has-handle",
            "primary-presented",
            "secondary-presented",
            "secondary-closed",
        ]
    {
        return Err(format!("unexpected lifecycle events: {seen:?}"));
    }

    if primary_frames.get() == 0 || secondary_frames.get() == 0 {
        return Err(format!(
            "expected frames in both windows, got primary={} secondary={}",
            primary_frames.get(),
            secondary_frames.get()
        ));
    }

    Ok(())
}
