//! The web as a platform: a page is the window system, a canvas is a window, and the browser calls
//! the program when something happens, so the loop is run by it a turn at a time.
//!
//! What can be said without a browser is here on every target, and is tested on all of them: how the
//! keys, buttons and the wheel of the DOM are told ([`translate`]), how events are kept for the next
//! turn ([`queue`]), and when the next turn is to be run ([`plan`]).

pub mod plan;
pub mod queue;
pub mod translate;
