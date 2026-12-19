//! Zones, plots and frames reach the profiler that is installed, and do nothing before. This is a program of its
//! own: the profiler is for the whole process, and a test that runs beside this one would be recorded in it.

use elg_core::profile::{Profiler, Zone, frame_mark, message, plot, profiling, set_profiler};
use std::sync::Mutex;

struct Recorder(Mutex<Vec<String>>);

impl Profiler for Recorder {
    fn zone_begin(&self, name: &'static str) {
        self.0.lock().unwrap().push(format!("begin {name}"));
    }

    fn zone_end(&self) {
        self.0.lock().unwrap().push("end".into());
    }

    fn plot(&self, name: &'static str, value: i64) {
        self.0.lock().unwrap().push(format!("plot {name} {value}"));
    }

    fn frame_mark(&self) {
        self.0.lock().unwrap().push("frame".into());
    }

    fn message(&self, text: &str) {
        self.0.lock().unwrap().push(format!("message {text}"));
    }
}

static RECORDER: Recorder = Recorder(Mutex::new(Vec::new()));

#[test]
fn zones_plots_and_frames_reach_the_installed_profiler_and_do_nothing_before() {
    // Without a profiler these are no-ops.
    assert!(!profiling());

    {
        elg_core::elg_zone!("before");
        plot("ignored", 1);

        // The text of a zone is not even made without a profiler.
        let _zone = Zone::with_data("before with text", || unreachable!("no profiler"));
    }

    set_profiler(&RECORDER);

    {
        elg_core::elg_zone!("Effects");
        plot("Effects per flush", 3);
    }

    {
        // A profiler that does not show the text of a zone gets the zone.
        let _zone = Zone::with_data("Effects", || "window 2".to_owned());
    }

    frame_mark();
    message("hello");

    assert_eq!(
        *RECORDER.0.lock().unwrap(),
        [
            "begin Effects",
            "plot Effects per flush 3",
            "end",
            "begin Effects",
            "end",
            "frame",
            "message hello"
        ]
    );
}
