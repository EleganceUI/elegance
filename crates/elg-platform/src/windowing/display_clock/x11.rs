//! The ticks of the display on X11: the Present extension, which the X server answers at a vertical blank of the
//! screen. On a connection of its own, the thread asks to be told of the refresh after the last one it was told of
//! (`PresentNotifyMSC` on the root window, which the server follows on the CRTC that shows most of it) and waits for
//! the answer (`CompleteNotify`), again and again. A server without Present, or whose display cannot be reached, gives
//! no clock, and the app keeps the pace itself, as it did.
//!
//! A server with no screen to follow (a virtual display, as Xvfb) fakes its refreshes, as slowly as once a second for a
//! window on no CRTC. A clock that slow would hold each frame, so once the answers have come slower than any display
//! refreshes several times in a row, the server is not asked again, and the thread ticks at 60 Hz.

use super::Tick;
use super::thread::ThreadSource;
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::present::{self, CompleteKind, ConnectionExt as _, EventMask};
use x11rb::rust_connection::RustConnection;

/// Longer than a refresh of any display (one of 20 Hz).
const SLOWER_THAN_A_DISPLAY: Duration = Duration::from_millis(50);
/// How many answers in a row that are slower than that make the server's refreshes fake.
const SLOW_ANSWERS: u32 = 4;

pub(super) type Source = ThreadSource;

pub(super) fn source(tick: Tick) -> Option<Source> {
    let mut refresh = Refresh::connect()?;

    ThreadSource::new(move || refresh.wait(), tick)
}

/// What the thread asks the server with.
struct Refresh {
    connection: RustConnection,
    root: u32,
    serial: u32,
    /// The count of the refresh (MSC) that was told of last; 0 before the first.
    last: u64,
    /// How many answers in a row came slower than a display refreshes.
    slow: u32,
}

impl Refresh {
    /// A connection to the display's server that is told of its refreshes; none without Present.
    fn connect() -> Option<Self> {
        let (connection, screen) = RustConnection::connect(None).ok()?;

        connection
            .extension_information(present::X11_EXTENSION_NAME)
            .ok()??;
        connection.present_query_version(1, 0).ok()?.reply().ok()?;

        let root = connection.setup().roots.get(screen)?.root;
        let listener = connection.generate_id().ok()?;

        connection
            .present_select_input(listener, root, EventMask::COMPLETE_NOTIFY)
            .ok()?
            .check()
            .ok()?;

        Some(Self {
            connection,
            root,
            serial: 0,
            last: 0,
            slow: 0,
        })
    }

    /// Waits for the next refresh: true when the server told of it. False at once where its refreshes are fake.
    fn wait(&mut self) -> bool {
        if self.slow >= SLOW_ANSWERS {
            return false;
        }

        let asked_at = Instant::now();
        let told = self.ask();

        if told && asked_at.elapsed() > SLOWER_THAN_A_DISPLAY {
            self.slow += 1;
        } else {
            self.slow = 0;
        }

        told
    }

    /// Asks the server to tell of the next refresh, and waits for it to.
    fn ask(&mut self) -> bool {
        self.serial = self.serial.wrapping_add(1);

        // The refresh after the last that was told of, or, where that has gone by (the clock was stopped), the next
        // one: what the divisor of 1 says.
        let asked = self
            .connection
            .present_notify_msc(self.root, self.serial, self.last + 1, 1, 0);

        if asked.is_err() || self.connection.flush().is_err() {
            return false;
        }

        loop {
            match self.connection.wait_for_event() {
                Ok(Event::PresentCompleteNotify(done))
                    if done.serial == self.serial && done.kind == CompleteKind::NOTIFY_MSC =>
                {
                    self.last = done.msc;

                    return true;
                }
                Ok(_) => continue,
                Err(_) => return false,
            }
        }
    }
}
