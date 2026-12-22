//! Runs the turns of a loop when the browser allows: at its frames, after a time, and when
//! something happens.

use super::dom;
use super::shared::{clear_turn_hook, request_turn, set_turn_hook};
use crate::NextTurn;
use crate::web::plan::{Plan, plan};
use elg_core::seconds_now;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// How long to wait before asking again, in milliseconds, when the browser refused a frame.
const HIDDEN_RETRY_MS: f64 = 50.0;

/// What was asked of the browser for the next turn, which is to be undone when another is asked.
#[derive(Clone, Copy, PartialEq)]
enum Pending {
    Nothing,
    Frame(i32),
    Timer(i32),
}

/// A turn: what is done, and when the next one is wanted. `None` when the loop has ended.
type Turn = Box<dyn FnMut() -> Option<NextTurn>>;

/// The turns of a loop that the page runs. It is kept alive by what it asks of the browser, so the
/// handle that starts it need not be kept.
pub struct Scheduler;

struct Inner {
    window: web_sys::Window,
    turn: RefCell<Option<Turn>>,
    /// What the last turn said of the next.
    last: Cell<NextTurn>,
    /// Whether something happened since the turn began, that the next must see.
    again: Cell<bool>,
    running: Cell<bool>,
    pending: Cell<Pending>,
    frame: OnceCell<Closure<dyn FnMut()>>,
    timer: OnceCell<Closure<dyn FnMut()>>,
    /// Keeps `Inner` alive while the loop runs; cleared when a turn returns `None`.
    keep_alive: RefCell<Option<Rc<Inner>>>,
}

impl Scheduler {
    /// Starts to run `turn`, the first at the next frame, until it says it is over. A call of
    /// [`request_turn`](super::shared::request_turn) from anywhere makes the next sooner.
    pub fn start(
        turn: impl FnMut() -> Option<NextTurn> + 'static,
    ) -> Result<Scheduler, elg_core::Error> {
        let inner = Rc::new(Inner {
            window: dom::window()?,
            turn: RefCell::new(Some(Box::new(turn))),
            last: Cell::new(NextTurn::Now),
            again: Cell::new(true),
            running: Cell::new(false),
            pending: Cell::new(Pending::Nothing),
            frame: OnceCell::new(),
            timer: OnceCell::new(),
            keep_alive: RefCell::new(None),
        });

        // One closure of each kind for the whole run: a new one for each frame would be a leak.
        for (slot, which) in [(&inner.frame, 0), (&inner.timer, 1)] {
            let weak = Rc::downgrade(&inner);
            let closure = Closure::<dyn FnMut()>::new(move || run(&weak, which));

            let _ = slot.set(closure);
        }

        let weak = Rc::downgrade(&inner);

        set_turn_hook(Rc::new(move || {
            if let Some(inner) = weak.upgrade() {
                inner.ask();
            }
        }));

        *inner.keep_alive.borrow_mut() = Some(inner.clone());
        inner.schedule();

        Ok(Scheduler)
    }

    /// Asks for a turn as soon as the browser allows.
    pub fn request_turn(&self) {
        request_turn();
    }
}

/// The browser's call of a closure: `which` is 0 for a frame and 1 for a timer.
fn run(weak: &Weak<Inner>, which: u8) {
    let Some(inner) = weak.upgrade() else {
        return;
    };

    // What fired is no longer there to cancel.
    let _ = which;
    inner.pending.set(Pending::Nothing);
    inner.turn();
}

impl Inner {
    /// Something happened: a turn is wanted sooner than the last one said.
    fn ask(&self) {
        self.again.set(true);

        // A turn that runs sees it, and plans the next with it known.
        if !self.running.get() {
            self.schedule();
        }
    }

    fn turn(&self) {
        // The turn is taken out while it runs: a call that comes from inside it finds none.
        let Some(mut turn) = self.turn.borrow_mut().take() else {
            return;
        };

        // Before the turn: what happens during it is for the next.
        self.again.set(false);
        self.running.set(true);

        let next = turn();

        self.running.set(false);

        match next {
            Some(next) => {
                *self.turn.borrow_mut() = Some(turn);

                self.last.set(next);
                self.schedule();
            }
            // Over: nothing is asked of the browser again, and the self-reference and hook go.
            None => {
                self.cancel();
                clear_turn_hook();
                let _ = self.keep_alive.borrow_mut().take();
            }
        }
    }

    fn schedule(&self) {
        if self.turn.borrow().is_none() && !self.running.get() {
            return;
        }

        let planned = plan(
            self.last.get(),
            seconds_now(),
            dom::tab_hidden(),
            self.again.get(),
        );

        // A frame that is waited for already is what is wanted.
        if matches!(
            (planned, self.pending.get()),
            (Plan::Frame, Pending::Frame(_))
        ) {
            return;
        }

        self.cancel();

        match planned {
            Plan::Frame => self.ask_frame(),
            Plan::After(milliseconds) => self.ask_timer(milliseconds),
            Plan::Nothing => {}
        }
    }

    fn ask_frame(&self) {
        let Some(closure) = self.frame.get() else {
            return;
        };

        match self
            .window
            .request_animation_frame(closure.as_ref().unchecked_ref())
        {
            Ok(handle) => self.pending.set(Pending::Frame(handle)),
            // A page that stopped would stay stopped: try again by a timer.
            Err(_) => self.ask_timer(HIDDEN_RETRY_MS),
        }
    }

    fn ask_timer(&self, milliseconds: f64) {
        let Some(closure) = self.timer.get() else {
            return;
        };

        let wait = milliseconds.ceil().clamp(0.0, f64::from(i32::MAX)) as i32;

        let asked = self
            .window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                closure.as_ref().unchecked_ref(),
                wait,
            );

        match asked {
            Ok(handle) => self.pending.set(Pending::Timer(handle)),
            Err(_) => elg_core::log_error("the browser refused to run the next turn"),
        }
    }

    fn cancel(&self) {
        match self.pending.replace(Pending::Nothing) {
            Pending::Frame(handle) => {
                let _ = self.window.cancel_animation_frame(handle);
            }
            Pending::Timer(handle) => self.window.clear_timeout_with_handle(handle),
            Pending::Nothing => {}
        }
    }
}
