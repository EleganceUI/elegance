//! Ctrl+F12: a translucent panel of frame times in the corner of every window, and gone again at the
//! next press.

mod common;

use common::*;
use elg_app::{InputEvent, Key, Modifiers, WindowDesc};
use elg_platform::{Event, WindowId};
use std::cell::RefCell;
use std::rc::Rc;

fn ctrl_f12(window: u32) -> Event {
    Event::Input {
        window: WindowId(window),
        event: InputEvent::Key {
            pressed: true,
            key: Key::Function(12),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
            repeat: false,
        },
    }
}

#[test]
fn control_f12_puts_a_dark_panel_in_the_corner_of_the_window_and_the_next_press_takes_it_away() {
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

    h.app.window(
        WindowDesc::new("perf").size(400, 300),
        Counting::new(seen, move |number, _| {
            // What the window showed at its corner before this frame was built.
            if let Some(record) = shown.lock().unwrap().get(&elg_render::WindowId(1)) {
                let record = record.lock().unwrap();

                if record.size.0 > 20 && !record.pixels.is_empty() {
                    let at = ((20 * record.size.0 + 20) * 4) as usize;

                    log.borrow_mut().push([
                        record.pixels[at],
                        record.pixels[at + 1],
                        record.pixels[at + 2],
                    ]);
                }
            }

            match number {
                2 | 8 => control.send(ctrl_f12(1)),
                16 => handle.quit(),
                _ => {}
            }

            // Frames go on, so that the panel is made and taken away.
            true
        }),
    );

    h.run().expect("the run ends well");

    let corner = corner.borrow();
    let before = corner[0];
    let last = *corner.last().unwrap();

    // The corner is the window's own colour, then the plate's, then the window's again.
    assert!(
        corner.iter().any(|c| *c != before),
        "the panel never showed: {corner:?}"
    );
    assert_eq!(
        last, before,
        "the second press did not take it away: {corner:?}"
    );
}
