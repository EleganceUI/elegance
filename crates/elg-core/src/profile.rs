//! Profiling hooks. They cost one atomic load when no profiler is installed.

use std::sync::OnceLock;

/// Receives zones, plots and messages. A Tracy adapter implements this.
pub trait Profiler: Send + Sync {
    /// A named stretch of work starts on this thread.
    fn zone_begin(&self, name: &'static str);
    /// The same with some text that says which one it is (a window, for instance), for a profiler that
    /// shows it.
    fn zone_begin_with(&self, name: &'static str, _data: &str) {
        self.zone_begin(name);
    }
    /// The innermost open zone on this thread ends.
    fn zone_end(&self);
    /// Records a value on a named plot.
    fn plot(&self, name: &'static str, value: i64);
    /// A frame ended.
    fn frame_mark(&self);
    /// A text message for the timeline.
    fn message(&self, text: &str);
}

static PROFILER: OnceLock<&'static dyn Profiler> = OnceLock::new();

/// Installs the process-wide profiler. Only the first call has any effect.
pub fn set_profiler(profiler: &'static dyn Profiler) {
    let _ = PROFILER.set(profiler);
}

/// Whether a profiler is installed.
pub fn profiling() -> bool {
    PROFILER.get().is_some()
}

/// A zone that ends when dropped. Prefer [`elg_zone!`](crate::elg_zone).
pub struct Zone(bool);

impl Zone {
    /// Starts a zone named `name`, with the text that `data` makes (made only when a profiler is installed).
    pub fn with_data(name: &'static str, data: impl FnOnce() -> String) -> Self {
        match PROFILER.get() {
            Some(profiler) => {
                profiler.zone_begin_with(name, &data());
                Self(true)
            }
            None => Self(false),
        }
    }

    /// Starts a zone named `name`.
    pub fn new(name: &'static str) -> Self {
        match PROFILER.get() {
            Some(profiler) => {
                profiler.zone_begin(name);
                Self(true)
            }
            None => Self(false),
        }
    }
}

impl Drop for Zone {
    fn drop(&mut self) {
        if self.0
            && let Some(profiler) = PROFILER.get()
        {
            profiler.zone_end();
        }
    }
}

/// Records `value` on the plot `name`.
pub fn plot(name: &'static str, value: i64) {
    if let Some(profiler) = PROFILER.get() {
        profiler.plot(name, value);
    }
}

/// Marks the end of a frame.
pub fn frame_mark() {
    if let Some(profiler) = PROFILER.get() {
        profiler.frame_mark();
    }
}

/// Sends a message to the profiler's timeline.
pub fn message(text: &str) {
    if let Some(profiler) = PROFILER.get() {
        profiler.message(text);
    }
}

/// Opens a profiling zone that lasts until the end of the enclosing block.
#[macro_export]
macro_rules! elg_zone {
    ($name:literal) => {
        let _elg_zone = $crate::profile::Zone::new($name);
    };
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn zones_plots_and_frames_reach_the_installed_profiler_and_do_nothing_before() {
        // Without a profiler these are no-ops.
        assert!(!profiling());
        {
            crate::elg_zone!("before");
            plot("ignored", 1);

            // The text of a zone is not even made without a profiler.
            let _zone = Zone::with_data("before with text", || unreachable!("no profiler"));
        }
        static RECORDER: Recorder = Recorder(Mutex::new(Vec::new()));
        set_profiler(&RECORDER);
        {
            crate::elg_zone!("Effects");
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
}
