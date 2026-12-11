//! What an app says of the frame of a window reaches the platform as it was said.

mod common;

use common::*;
use elg_app::{Backend, OffscreenBackend, TitleBar, WindowDesc, WindowHandle, WindowMaterial};
use elg_platform::{Event, WindowId};
use elg_reactive::Scope;
use elg_render::{FrameMailbox, RenderCommand, RenderThread};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

#[test]
fn the_title_bar_and_what_shows_through_are_given_to_the_platform_and_a_plain_window_has_none_of_it()
 {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let seen = Rc::new(Seen::default());
    let handle = h.app.handle();
    let frames = Rc::new(Cell::new(0));
    let counted = frames.clone();

    h.app.window(
        WindowDesc::new("Plain").size(60, 40),
        Counting::new(seen.clone(), move |_, _| {
            counted.set(counted.get() + 1);
            handle.quit();

            false
        }),
    );
    h.app.window(
        WindowDesc::new("Custom")
            .size(60, 40)
            .title_bar(TitleBar::Hidden)
            .transparent(true)
            .material(WindowMaterial::Mica),
        Counting::new(seen, |_, _| false),
    );

    assert!(h.run().is_ok());

    let descs = h.control.descs.borrow().clone();

    assert_eq!(descs.len(), 2);
    assert_eq!(
        (descs[0].title_bar, descs[0].transparent, descs[0].material),
        (TitleBar::System, false, WindowMaterial::None)
    );
    assert_eq!(
        (descs[1].title_bar, descs[1].transparent, descs[1].material),
        (TitleBar::Hidden, true, WindowMaterial::Mica)
    );
}

/// What a window says of itself in each frame: maximized, active, and its title bar. The test sends
/// what the platform reports between frames, and the effect records every run.
#[test]
fn a_view_reads_whether_its_window_is_maximized_and_active_and_follows_the_platform() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let reads = Rc::new(RefCell::new(Vec::new()));
    let record = reads.clone();
    let scope = Rc::new(Scope::new());
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let title_bars = Rc::new(RefCell::new(Vec::new()));
    let bars = title_bars.clone();

    h.app.window(
        WindowDesc::new("Facts")
            .size(60, 40)
            .title_bar(TitleBar::Integrated),
        Counting::new(Rc::default(), move |number, request| {
            let window = request.window.clone();

            match number {
                1 => {
                    bars.borrow_mut().push(window.title_bar());

                    let record = record.clone();
                    let reading = window.clone();

                    scope.run(|| {
                        elg_reactive::effect(move || {
                            record
                                .borrow_mut()
                                .push((reading.is_maximized(), reading.is_active()));
                        });
                    });

                    control.send(Event::MaximizedChanged {
                        window: WindowId(1),
                        maximized: true,
                    });
                    window.request_frame();
                }
                2 => {
                    control.send(Event::FocusChanged {
                        window: WindowId(1),
                        focused: true,
                    });
                    window.request_frame();
                }
                3 => {
                    control.send(Event::MaximizedChanged {
                        window: WindowId(1),
                        maximized: false,
                    });
                    window.request_frame();
                }
                4 => {
                    control.send(Event::MaximizedChanged {
                        window: WindowId(1),
                        maximized: true,
                    });
                    window.request_frame();
                }
                5 => {
                    window.close();
                    window.request_frame();
                }
                _ => handle.quit(),
            }

            false
        }),
    );

    assert!(h.run().is_ok());

    // Not maximized and not active at first; each report is one run of the effect, and the window
    // going is one more, which leaves both false.
    assert_eq!(
        *reads.borrow(),
        vec![
            (false, false),
            (true, false),
            (true, true),
            (false, true),
            (true, true),
            (false, false)
        ]
    );
    assert_eq!(*title_bars.borrow(), vec![TitleBar::Integrated]);
}

#[test]
fn a_handle_to_no_window_is_not_maximized_nor_active_and_has_the_system_frame() {
    let none = WindowHandle::none();

    assert!(!none.is_maximized());
    assert!(!none.is_active());
    assert_eq!(none.title_bar(), TitleBar::System);
}

/// A backend that is the offscreen one and notes which windows it was told were see-through, in the
/// order it was told.
struct Noting {
    inside: OffscreenBackend,
    told: Rc<RefCell<Vec<bool>>>,
}

impl Backend for Noting {
    fn start(
        &mut self,
        mailbox: Arc<FrameMailbox<RenderCommand>>,
        first: (elg_render::WindowId, &dyn elg_platform::Window),
        see_through: bool,
    ) -> Result<RenderThread, elg_core::Error> {
        self.told.borrow_mut().push(see_through);

        self.inside.start(mailbox, first, see_through)
    }

    fn add_window(
        &mut self,
        id: elg_render::WindowId,
        window: &dyn elg_platform::Window,
        see_through: bool,
    ) -> Result<RenderCommand, elg_core::Error> {
        self.told.borrow_mut().push(see_through);

        self.inside.add_window(id, window, see_through)
    }
}

#[test]
fn the_renderer_is_told_which_windows_are_see_through_the_first_and_those_added_after() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let told = Rc::new(RefCell::new(Vec::new()));
    let (inside, _) = OffscreenBackend::new(elg_render::gpu::GpuOptions::from_env());
    let seen = Rc::new(Seen::default());

    h.app.window(
        WindowDesc::new("A").size(60, 40).transparent(true),
        Counting::new(seen.clone(), |_, _| false),
    );
    h.app.window(
        WindowDesc::new("B").size(60, 40),
        Counting::new(seen.clone(), move |_, _| {
            handle.quit();

            false
        }),
    );
    h.app.window(
        WindowDesc::new("C").size(60, 40).transparent(true),
        Counting::new(seen, |_, _| false),
    );

    let backend = Noting {
        inside,
        told: told.clone(),
    };

    assert!(h.run_on(Box::new(backend)).is_ok());
    assert_eq!(*told.borrow(), vec![true, false, true]);
}
