//! What an app says of the frame of a window reaches the platform as it was said.

mod common;

use common::*;
use elg_app::{TitleBar, WindowDesc, WindowMaterial};
use std::cell::Cell;
use std::rc::Rc;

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
