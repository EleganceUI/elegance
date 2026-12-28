//! The zones of work that a frame is made of are timed through the profiler hook, which a page uses
//! to say what fills its first frame. The profiler is the process's, so this test has a file of its own.

use elg_core::profile::{Profiler, set_profiler};
use elg_geometry::Size;
use elg_paint::Color;
use elg_ui::{
    EnvironmentValues, IntoView, LayoutExt, Mount, Rectangle, ShapeExt, TreeRef, build_frame,
};
use std::sync::Mutex;

struct Recorder(Mutex<Vec<String>>);

impl Profiler for Recorder {
    fn zone_begin(&self, name: &'static str) {
        self.0.lock().unwrap().push(format!("begin {name}"));
    }

    fn zone_end(&self) {
        self.0.lock().unwrap().push("end".to_owned());
    }

    fn plot(&self, _: &'static str, _: i64) {}

    fn frame_mark(&self) {}

    fn message(&self, _: &str) {}
}

static RECORDER: Recorder = Recorder(Mutex::new(Vec::new()));

#[test]
fn a_frame_is_laid_out_and_then_painted_in_zones_of_their_own() {
    set_profiler(&RECORDER);

    let tree = TreeRef::new();
    let view = Rectangle.fill(Color::WHITE).into_view().frame(10.0, 10.0);
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());

    RECORDER.0.lock().unwrap().clear();
    build_frame(
        &tree,
        mount.root(),
        Size::new(40.0, 40.0),
        1.0,
        Color::BLACK,
    );

    // Layout is measuring and then placing (with the syncs that placing runs), and then the paint.
    assert_eq!(
        *RECORDER.0.lock().unwrap(),
        [
            "begin layout",
            "begin measure",
            "end",
            "begin place",
            "begin syncs (elements made or ended in layout)",
            "end",
            "end",
            "end",
            "begin paint",
            "end"
        ]
    );
}
