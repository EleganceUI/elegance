//! A text is laid out once for a width, not again each time a parent asks its size, its place and its
//! drawing. The profiler is the process's, so this test has a file of its own.

mod common;

use common::test_fonts;
use elg_core::profile::{Profiler, set_profiler};
use elg_geometry::{Point, ProposedSize};
use elg_ui::{EnvironmentValues, FontsKey, HStack, IntoView, Mount, Text, TreeRef, VStack};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Layouts(AtomicUsize);

impl Profiler for Layouts {
    fn zone_begin(&self, name: &'static str) {
        if name == "text layout" {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn zone_end(&self) {}

    fn plot(&self, _: &'static str, _: i64) {}

    fn frame_mark(&self) {}

    fn message(&self, _: &str) {}
}

static LAYOUTS: Layouts = Layouts(AtomicUsize::new(0));

/// A frame as the app makes it: measured, placed and painted at `width`.
fn frame(tree: &TreeRef, root: elg_ui::ElementId, width: f32) {
    let proposal = ProposedSize {
        width: Some(width),
        height: Some(700.0),
    };

    let _ = tree.size_that_fits(root, proposal);

    tree.place_settled(root, Point::default(), proposal);

    let _ = tree.paint(root, 1.0);
}

#[test]
fn a_frame_at_a_width_that_was_laid_out_makes_no_text_layout_and_a_new_width_makes_few() {
    set_profiler(&LAYOUTS);

    const LINES: usize = 40;
    const COLUMNS: usize = 4;

    let mut stack = VStack::new();

    for line in 0..LINES {
        let mut row = HStack::new();

        for column in 0..COLUMNS {
            row = row.child(Text::new(format!(
                "line {line} column {column} with some words"
            )));
        }

        stack = stack.child(row);
    }

    let view = stack.into_view();
    let mut environment = EnvironmentValues::new();

    environment.set::<FontsKey>(Some(test_fonts()));

    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, environment);
    let texts = LINES * COLUMNS;

    frame(&tree, mount.root(), 500.0);

    // The same width again: everything is as it was.
    LAYOUTS.0.store(0, Ordering::Relaxed);
    frame(&tree, mount.root(), 500.0);

    assert_eq!(
        LAYOUTS.0.load(Ordering::Relaxed),
        0,
        "laid out again at the same width"
    );

    // A new width, as a window being resized has at every frame: each text is laid out for the widths that
    // its parents ask it for, which is a few, and not again for each of the three phases.
    LAYOUTS.0.store(0, Ordering::Relaxed);
    frame(&tree, mount.root(), 520.0);

    let made = LAYOUTS.0.load(Ordering::Relaxed);

    assert!(
        made <= texts * 3,
        "{made} layouts for {texts} texts at a new width: more than three for each"
    );
}
