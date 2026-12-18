//! A window that shows a lazy list of rows, resized again and again as a hand does, has the rows that a window
//! of the last size has when it is made at that size: none are left out for good. This is the run loop, with
//! frames held to the refresh of the screen, and not the tree alone.

mod common;

use common::*;
use elg_app::{Built, FrameRequest, ViewContent, WindowContent, WindowDesc};
use elg_render::display::{Command, Scene};
use elg_ui::{ForEach, IntoView, LazyVStack, ScrollView, Text};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The glyph runs that show in a scene: those that are in the viewport of the scroll view that holds them, as
/// the rows that a person sees. (Rows that are made past it are kept, and are not what goes missing.)
fn glyph_runs(commands: &[Command]) -> usize {
    commands
        .iter()
        .map(|command| match command {
            Command::Glyphs(_) => 1,
            Command::Scroll(scroll) => scroll
                .children
                .iter()
                .filter(|child| match child {
                    Command::Glyphs(run) => {
                        let top = run.bounds.y - scroll.offset.y;

                        top >= scroll.viewport.y && top < scroll.viewport.y + scroll.viewport.height
                    }
                    _ => false,
                })
                .count(),
            Command::Clip(clip) => glyph_runs(&clip.children),
            _ => 0,
        })
        .sum()
}

fn list() -> elg_ui::View {
    let rows: Vec<u32> = (0..80).collect();

    ScrollView::new(LazyVStack::new(ForEach::new(
        rows,
        |row: &u32| *row,
        |row: &u32| Text::new(format!("row {row}")).into_view(),
    )))
    .into_view()
}

/// Content that is a list, and keeps the last scene it made.
struct Listing {
    inner: ViewContent,
    last: Rc<RefCell<Option<Scene>>>,
    on_build: Box<dyn FnMut(usize)>,
    builds: usize,
}

impl WindowContent for Listing {
    fn build(&mut self, request: &FrameRequest) -> Built {
        let built = self.inner.build(request);

        self.builds += 1;
        *self.last.borrow_mut() = Some(built.scene.clone());
        (self.on_build)(self.builds);

        built
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }
}

/// The glyph runs of the last scene of a window that was resized by `sizes`, one for each frame, and then
/// left at its last size for a while.
fn rows_after(sizes: &[(u32, u32)]) -> Option<usize> {
    if !have_gpu() {
        return None;
    }

    let mut h = Harness::new();

    h.app.set_fonts(test_fonts());

    let handle = h.app.handle();
    let control = h.control.clone();
    let last = Rc::new(RefCell::new(None));
    let sizes = sizes.to_vec();
    // Set when the last size was given: the run ends a while after, from another thread, as frames are
    // not built once there is nothing more to draw, and a frame built to see the time would be one more.
    let given = Arc::new(AtomicBool::new(false));
    let flag = given.clone();
    let quitter = handle.clone();

    std::thread::spawn(move || {
        while !given.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }

        std::thread::sleep(Duration::from_millis(700));
        quitter.quit();
    });

    h.app.window(
        WindowDesc::new("rows").size(300, 400),
        Listing {
            inner: ViewContent::new(list()),
            last: last.clone(),
            builds: 0,
            on_build: Box::new(move |number| {
                let window = control.created.borrow()[0].0;

                // A screen of 75 Hz, so that frames are held to it as they are on a real one.
                control.log(window).refresh_millihertz.set(Some(75_000));

                if let Some(size) = sizes.get(number - 1) {
                    control.resize(window, *size);
                }

                if number >= sizes.len() {
                    flag.store(true, Ordering::SeqCst);
                }
            }),
        },
    );

    h.run().expect("the run ends well");

    let scene = last.borrow().clone()?;

    Some(glyph_runs(&scene.commands))
}

#[test]
fn a_list_resized_up_and_down_has_the_rows_of_a_window_made_at_the_last_size() {
    let _one = one_at_a_time();

    // A hand on the edge: sizes that go down to a few rows and up again, some many times over.
    let mut seed = 99_u64;
    let mut sizes = Vec::new();

    for _ in 0..120 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);

        sizes.push((300, 60 + ((seed >> 33) % 700) as u32));
    }

    // The last size is a large one.
    sizes.push((300, 700));

    let Some(after) = rows_after(&sizes) else {
        return;
    };
    let fresh = rows_after(&[(300, 700)]).expect("a gpu, as before");
    let small = rows_after(&[(300, 100)]).expect("a gpu, as before");

    // What is counted tells a small window from a large one, or the check below says nothing.
    assert!(
        small + 5 < fresh,
        "{small} rows in 100 points, {fresh} in 700"
    );
    assert_eq!(after, fresh, "rows are missing after resizing at random");

    // Up and down between the smallest and the largest, frame after frame, as a hand does at the edge.
    let mut edge: Vec<(u32, u32)> = (0..120)
        .map(|n| (300, if n % 2 == 0 { 60 } else { 700 }))
        .collect();

    edge.push((300, 700));

    let after_edge = rows_after(&edge).expect("a gpu, as before");

    assert_eq!(
        after_edge, fresh,
        "rows are missing after resizing up and down"
    );
}
