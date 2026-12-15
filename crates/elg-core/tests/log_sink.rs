//! A host that has no stderr says where log lines go. This is a program of its own: the sink is for
//! the whole process.

use elg_core::{LogLevel, log_error, log_warning, recent_log_lines, set_log_sink};
use std::sync::Mutex;

static HEARD: Mutex<Vec<(LogLevel, String)>> = Mutex::new(Vec::new());

fn hear(level: LogLevel, line: &str) {
    // A sink may log itself, and is not waited for: this one does, once.
    if line.contains("heard") {
        log_warning("the sink logged");
    }

    HEARD.lock().unwrap().push((level, line.to_owned()));
}

fn ignore(_: LogLevel, _: &str) {}

#[test]
fn lines_go_to_the_sink_with_their_level_and_stay_in_the_history() {
    assert!(set_log_sink(hear));
    assert!(!set_log_sink(ignore), "once for the process");

    log_error("the heard line");

    let heard = HEARD.lock().unwrap().clone();

    // The line the sink logged is the first to be recorded: it was logged from inside the sink, which
    // is not called with the lock of the history held.
    assert_eq!(
        heard,
        [
            (
                LogLevel::Warning,
                "[elg:warning] the sink logged".to_owned()
            ),
            (LogLevel::Error, "[elg:error] the heard line".to_owned()),
        ]
    );
    assert!(
        recent_log_lines()
            .iter()
            .any(|line| line == "[elg:error] the heard line")
    );
}
