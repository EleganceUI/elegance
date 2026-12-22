//! A profiler that adds up the zones of each thread and says each second where the time went. An app
//! gets it by running with `ELG_PROFILE=1`; it prints to the standard error stream.

use crate::profile::{Profiler, set_profiler};
use crate::seconds_now;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A zone whose name begins with this is a counter: it says how often something happened, which a line of the report
/// shows however short the time in it is, where the zones that a line shows otherwise are the longest few.
const COUNTER_PREFIX: &str = "count: ";

/// How many of the longest zones of a thread a line shows.
const LONGEST_SHOWN: usize = 8;

/// What one zone added up to in the second.
#[derive(Default, Clone, Copy)]
struct Total {
    count: u64,
    seconds: f64,
    longest: f64,
}

/// The zones of one thread, which only it and the reporter touch.
struct ThreadTotals {
    name: String,
    zones: Mutex<HashMap<&'static str, Total>>,
}

struct Summary {
    threads: Mutex<Vec<Arc<ThreadTotals>>>,
    frames: AtomicU64,
}

thread_local! {
    /// The zones that are open on this thread, with when each began.
    static OPEN: RefCell<Vec<(&'static str, f64)>> = const { RefCell::new(Vec::new()) };
    static MINE: RefCell<Option<Arc<ThreadTotals>>> = const { RefCell::new(None) };
}

static SUMMARY: Summary = Summary {
    threads: Mutex::new(Vec::new()),
    frames: AtomicU64::new(0),
};

impl Summary {
    fn mine(&self) -> Arc<ThreadTotals> {
        MINE.with(|mine| {
            mine.borrow_mut()
                .get_or_insert_with(|| {
                    let thread = std::thread::current();
                    let totals = Arc::new(ThreadTotals {
                        name: thread.name().unwrap_or("thread").to_owned(),
                        zones: Mutex::new(HashMap::new()),
                    });

                    if let Ok(mut all) = self.threads.lock() {
                        all.push(totals.clone());
                    }

                    totals
                })
                .clone()
        })
    }

    /// What every thread did since the last report, one line each.
    fn report(&self) -> Vec<String> {
        let threads = self
            .threads
            .lock()
            .map(|all| all.clone())
            .unwrap_or_default();
        let frames = self.frames.swap(0, Ordering::Relaxed);
        let mut lines = Vec::new();

        for thread in threads {
            let mut zones: Vec<(&'static str, Total)> = match thread.zones.lock() {
                Ok(mut zones) => std::mem::take(&mut *zones).into_iter().collect(),
                Err(_) => continue,
            };

            zones.sort_by(|a, b| b.1.seconds.total_cmp(&a.1.seconds));

            let (counters, timed): (Vec<_>, Vec<_>) = zones
                .iter()
                .partition(|(name, _)| name.starts_with(COUNTER_PREFIX));

            let parts: Vec<String> = timed
                .into_iter()
                .take(LONGEST_SHOWN)
                .chain(counters)
                .map(|(name, total)| {
                    format!(
                        "{name} {}x {:.1}ms (max {:.1})",
                        total.count,
                        total.seconds * 1000.0,
                        total.longest * 1000.0
                    )
                })
                .collect();

            if !parts.is_empty() {
                lines.push(format!("[{}] {}", thread.name, parts.join(" | ")));
            }
        }

        // Prune exited threads (whose TLS `MINE` dropped, leaving `SUMMARY.threads` as the sole `Arc`).
        if let Ok(mut all) = self.threads.lock() {
            all.retain(|t| Arc::strong_count(t) > 1);
        }

        if frames > 0 {
            lines.push(format!("frames marked: {frames}"));
        }

        lines
    }
}

impl Profiler for Summary {
    fn zone_begin(&self, name: &'static str) {
        OPEN.with(|open| open.borrow_mut().push((name, seconds_now())));
    }

    fn zone_end(&self) {
        let Some((name, began)) = OPEN.with(|open| open.borrow_mut().pop()) else {
            return;
        };
        let took = (seconds_now() - began).max(0.0);
        let mine = self.mine();

        if let Ok(mut zones) = mine.zones.lock() {
            let total = zones.entry(name).or_default();

            total.count += 1;
            total.seconds += took;
            total.longest = total.longest.max(took);
        }
    }

    /// A plot is added up as a zone is, its value in millionths: it says how often, the sum and the
    /// most.
    fn plot(&self, name: &'static str, value: i64) {
        let mine = self.mine();

        if let Ok(mut zones) = mine.zones.lock() {
            let total = zones.entry(name).or_default();
            let seconds = value as f64 / 1_000_000.0;

            total.count += 1;
            total.seconds += seconds;
            total.longest = total.longest.max(seconds);
        }
    }

    fn frame_mark(&self) {
        self.frames.fetch_add(1, Ordering::Relaxed);
    }

    fn message(&self, _: &str) {}
}

/// Installs the summary and the thread that reports it when `ELG_PROFILE` is set to something
/// other than 0. Zones are inclusive: one inside another counts in both.
pub fn install_from_env() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);

    // `puffin` is the other profiler's (see `profile_puffin`).
    let wanted = std::env::var("ELG_PROFILE")
        .is_ok_and(|value| !value.is_empty() && value != "0" && value != "puffin");

    if !wanted || INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }

    set_profiler(&SUMMARY);

    let started = std::thread::Builder::new()
        .name("elg-profile".into())
        .spawn(|| {
            loop {
                std::thread::sleep(Duration::from_secs(1));

                for line in SUMMARY.report() {
                    eprintln!("ELG_PROFILE {line}");
                }
            }
        });

    if started.is_err() {
        crate::log_warning("the profile summary could not start its thread");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_says_how_often_and_how_long_each_zone_ran_on_the_thread_and_starts_over() {
        let name = "a zone of the summary test";

        for _ in 0..3 {
            SUMMARY.zone_begin(name);
            std::thread::sleep(Duration::from_millis(2));
            SUMMARY.zone_end();
        }

        let lines = SUMMARY.report();
        let line = lines
            .iter()
            .find(|line| line.contains(name))
            .expect("the zone is in the report");

        assert!(line.contains("3x"), "{line}");

        // What was said is not said again.
        assert!(
            !SUMMARY.report().iter().any(|line| line.contains(name)),
            "the zone is reported once"
        );
    }

    #[test]
    fn a_counter_is_printed_however_short_its_time_and_of_the_rest_only_the_longest_few() {
        let summary = Summary {
            threads: Mutex::new(Vec::new()),
            frames: AtomicU64::new(0),
        };
        let thread = Arc::new(ThreadTotals {
            name: "main".to_owned(),
            zones: Mutex::new(HashMap::new()),
        });

        {
            let mut zones = thread.zones.lock().expect("no one panics here");

            // Ten zones of a second or more, and a counter that took no time at all.
            for (index, name) in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]
                .into_iter()
                .enumerate()
            {
                zones.insert(
                    name,
                    Total {
                        count: 1,
                        seconds: 1.0 + index as f64,
                        longest: 1.0,
                    },
                );
            }

            zones.insert(
                "count: something happened",
                Total {
                    count: 75,
                    seconds: 0.0,
                    longest: 0.0,
                },
            );
        }

        summary
            .threads
            .lock()
            .expect("no one panics here")
            .push(thread);

        let lines = summary.report();
        let line = &lines[0];

        assert!(line.contains("count: something happened 75x"), "{line}");
        // The eight longest of the ten are there, and the two shortest are not.
        assert!(line.contains("j 1x") && line.contains("c 1x"), "{line}");
        assert!(!line.contains(" a 1x") && !line.contains(" b 1x"), "{line}");
    }
}
