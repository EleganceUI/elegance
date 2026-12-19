//! A program run by the loop of the window system: the loop calls it, a turn at a time, and it says when
//! it wants to be called again.
//!
//! What is checked is what an app on a desktop depends on: windows are made in `start` and in a turn;
//! a turn that asks for a time is called then, with nothing else to wake the loop; a turn that asks for an
//! event is called when another thread wakes it; events are delivered to the turn; `finish` runs while the
//! loop is there and its result is the result of the run.
//!
//! One program, as winit makes one event loop to a process. With no display it says so and ends well.

use elg_core::{Error, seconds_now};
use elg_platform::{Event, Host, HostStep, NextTurn, Platform, WindowDesc, system_desktop};
use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How long the whole run may take before it is said to have hung.
const LIMIT: f64 = 20.0;

/// The time asked for, in seconds.
const TIMER: f64 = 0.3;

#[derive(Default)]
struct Report {
    started: bool,
    turns: u32,
    /// How long after the turn that asked for it the turn that was due at a time came.
    timer_waited: Option<f64>,
    /// The turn after the waker was called by another thread saw the event of it.
    woken: bool,
    /// A window was made, and destroyed, in a turn.
    window_in_a_turn: bool,
    finished: bool,
    failure: Option<String>,
}

enum Phase {
    /// The first turn: asks for a time.
    First,
    /// Waits for the time that was asked for.
    Timer {
        asked: f64,
        due: f64,
    },
    /// Waits for another thread to call the waker.
    Waker {
        called: Arc<AtomicBool>,
    },
    Over,
}

struct Probe {
    platform: Option<Box<dyn Platform>>,
    report: Rc<RefCell<Report>>,
    phase: Phase,
    began: f64,
}

impl Probe {
    fn fail(&mut self, why: &str) -> HostStep {
        self.report.borrow_mut().failure = Some(why.to_string());
        self.phase = Phase::Over;

        HostStep::Finished
    }

    fn platform(&mut self) -> &mut dyn Platform {
        self.platform.as_deref_mut().expect("the platform is there")
    }

    /// The events that the loop delivered since the last turn.
    fn events(&mut self) -> Vec<Event> {
        let mut seen = Vec::new();

        while let Some(event) = self.platform().poll_event() {
            seen.push(event);
        }

        seen
    }
}

impl Host for Probe {
    fn start(&mut self) -> Result<(), Error> {
        let window = self.platform().create_window(&WindowDesc {
            title: "Elegance host".into(),
            size: (200.0, 120.0),
            ..WindowDesc::default()
        })?;

        if let Some(window) = self.platform().window(window) {
            window.show();
        }

        self.report.borrow_mut().started = true;

        Ok(())
    }

    fn turn(&mut self) -> HostStep {
        self.report.borrow_mut().turns += 1;

        let now = seconds_now();
        let events = self.events();

        if now - self.began > LIMIT {
            return self.fail("the loop took too long");
        }

        match &self.phase {
            Phase::First => {
                let due = now + TIMER;

                self.phase = Phase::Timer { asked: now, due };

                HostStep::Next(NextTurn::At(due))
            }
            Phase::Timer { asked, due } => {
                // Events of the window may end a wait early: only the time that was asked for ends this one.
                if now < *due {
                    return HostStep::Next(NextTurn::At(*due));
                }

                self.report.borrow_mut().timer_waited = Some(now - asked);

                let called = Arc::new(AtomicBool::new(false));
                let waker = self.platform().waker();
                let flag = called.clone();

                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(150));
                    flag.store(true, Ordering::SeqCst);
                    waker();
                });

                self.phase = Phase::Waker { called };

                HostStep::Next(NextTurn::OnEvent)
            }
            Phase::Waker { called } => {
                if !called.load(Ordering::SeqCst) {
                    return HostStep::Next(NextTurn::OnEvent);
                }

                // The waker is told as an event, in a turn after it was called.
                if !events.iter().any(|event| matches!(event, Event::Wake)) {
                    return HostStep::Next(NextTurn::OnEvent);
                }

                self.report.borrow_mut().woken = true;

                // A window made in a turn, with the loop of the callback that runs it.
                let made = self.platform().create_window(&WindowDesc {
                    title: "Elegance host, second".into(),
                    size: (80.0, 60.0),
                    ..WindowDesc::default()
                });

                match made {
                    Ok(window) => {
                        let there = self.platform().window(window).is_some();

                        self.platform().destroy_window(window);
                        self.report.borrow_mut().window_in_a_turn = there;
                    }
                    Err(error) => return self.fail(&format!("no window in a turn: {error}")),
                }

                self.phase = Phase::Over;

                HostStep::Finished
            }
            Phase::Over => HostStep::Finished,
        }
    }

    fn finish(&mut self) -> Result<ExitCode, Error> {
        // The platform and its windows go while the loop is there.
        self.platform = None;
        self.report.borrow_mut().finished = true;

        Ok(ExitCode::SUCCESS)
    }
}

fn main() {
    let has_display =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();

    if !has_display {
        println!("host_smoke: no display, skipping");

        return;
    }

    // A loop that never calls the host again would wait for ever: this ends it.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs_f64(LIMIT + 10.0));
        eprintln!("host_smoke: the loop never called the host again");
        std::process::exit(1);
    });

    match run() {
        Ok(()) => println!("host_smoke: ok"),
        Err(message) => {
            eprintln!("host_smoke: {message}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<(), String> {
    let (system, platform) = system_desktop().map_err(|error| error.to_string())?;
    let report = Rc::new(RefCell::new(Report::default()));
    let mut probe = Probe {
        platform: Some(platform),
        report: report.clone(),
        phase: Phase::First,
        began: seconds_now(),
    };

    let code = system.run(&mut probe).map_err(|error| error.to_string())?;
    let report = report.borrow();

    if let Some(failure) = &report.failure {
        return Err(failure.clone());
    }

    if code != ExitCode::SUCCESS {
        return Err("the run did not end well".into());
    }

    if !report.started || !report.finished {
        return Err("the host was not started and finished".into());
    }

    let waited = report
        .timer_waited
        .ok_or("the time that was asked for never came")?;

    // The loop slept until the time; it does not call a turn at once for one that is due later.
    if waited < TIMER - 0.01 {
        return Err(format!("the turn due at {TIMER} s came after {waited} s"));
    }

    if !report.woken {
        return Err("the waker of the platform did not wake the loop".into());
    }

    if !report.window_in_a_turn {
        return Err("a window could not be made in a turn".into());
    }

    println!(
        "host_smoke: {} turns, the time came after {waited:.2} s",
        report.turns
    );

    Ok(())
}
