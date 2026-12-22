//! F7: a translucent panel of frame times in the corner of every window, and gone again at the
//! next press.

mod common;

use common::*;
use elg_app::{InputEvent, Key, Modifiers, WindowDesc};
use elg_platform::{Event, WindowId};
use std::cell::RefCell;
use std::rc::Rc;

fn f7(window: u32) -> Event {
    Event::Input {
        window: WindowId(window),
        event: InputEvent::Key {
            pressed: true,
            key: Key::Function(7),
            modifiers: Modifiers::default(),
            repeat: false,
        },
    }
}

#[test]
fn f7_puts_a_dark_panel_in_the_corner_of_the_window_and_the_next_press_takes_it_away() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();
    let handle = h.app.handle();
    let control = h.control.clone();
    let seen = Rc::new(Seen::default());
    let corner: Rc<RefCell<Vec<[u8; 3]>>> = Rc::new(RefCell::new(Vec::new()));
    let log = corner.clone();
    let shown = h.shown.clone();

    let stage = Rc::new(std::cell::Cell::new(0_u8));
    let seen_before = Rc::new(std::cell::Cell::new(None::<[u8; 3]>));
    let seen_panel = Rc::new(std::cell::Cell::new(false));
    let seen_after = Rc::new(std::cell::Cell::new(false));
    let before_out = seen_before.clone();
    let panel_out = seen_panel.clone();
    let after_out = seen_after.clone();

    h.app.window(
        WindowDesc::new("perf").size(400, 300),
        Counting::new(seen, move |number, _| {
            // Synchronize transitions on actual rendered pixels arriving (instead of fixed frame
            // numbers), so slow/software GPUs never race against the render thread.
            let pixel = shown
                .lock()
                .unwrap()
                .get(&elg_render::WindowId(1))
                .and_then(|record| {
                    let record = record.lock().unwrap();
                    if record.size.0 > 20 && !record.pixels.is_empty() {
                        let at = ((20 * record.size.0 + 20) * 4) as usize;
                        Some([
                            record.pixels[at],
                            record.pixels[at + 1],
                            record.pixels[at + 2],
                        ])
                    } else {
                        None
                    }
                });

            if let Some(rgb) = pixel {
                log.borrow_mut().push(rgb);

                match stage.get() {
                    0 => {
                        seen_before.set(Some(rgb));
                        stage.set(1);
                        control.send(f7(1));
                    }
                    1 if Some(rgb) != seen_before.get() => {
                        seen_panel.set(true);
                        stage.set(2);
                        control.send(f7(1));
                    }
                    2 if Some(rgb) == seen_before.get() => {
                        seen_after.set(true);
                        stage.set(3);
                        handle.quit();
                    }
                    _ => {}
                }
            }

            if number >= 200 {
                handle.quit();
            }

            // Frames go on, so that the panel is made and taken away.
            true
        }),
    );

    h.run().expect("the run ends well");

    let corner = corner.borrow();
    assert!(
        before_out.get().is_some(),
        "no initial rendered frame arrived: {corner:?}"
    );
    assert!(panel_out.get(), "the panel never showed: {corner:?}");
    assert!(
        after_out.get(),
        "the second press did not take it away: {corner:?}"
    );
}
