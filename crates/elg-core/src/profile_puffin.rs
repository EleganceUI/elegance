//! Sends the zones (`elg_zone!`) to the `puffin` profiler, which `puffin_viewer` shows as a flame graph of
//! each thread and each frame. An app has it with `ELG_PROFILE=puffin` and the `puffin` feature; `elg-app`
//! serves what is collected (see `serve` of its `native` module).

use crate::profile::{Profiler, set_profiler};
use puffin::{GlobalProfiler, ScopeId, ThreadProfiler};
use std::cell::RefCell;
use std::collections::HashMap;

struct Bridge;

thread_local! {
    /// The scope that each zone name is on this thread.
    static SCOPES: RefCell<HashMap<&'static str, ScopeId>> = RefCell::new(HashMap::new());
    /// Where each open zone of this thread began, for puffin to write its end.
    static OPEN: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

static BRIDGE: Bridge = Bridge;

impl Profiler for Bridge {
    fn zone_begin(&self, name: &'static str) {
        self.zone_begin_with(name, "");
    }

    fn zone_begin_with(&self, name: &'static str, data: &str) {
        let scope = SCOPES.with(|scopes| {
            *scopes.borrow_mut().entry(name).or_insert_with(|| {
                ThreadProfiler::call(|thread| thread.register_named_scope(name, "", "", 0))
            })
        });
        let offset = ThreadProfiler::call(|thread| thread.begin_scope(scope, data));

        OPEN.with(|open| open.borrow_mut().push(offset));
    }

    fn zone_end(&self) {
        if let Some(offset) = OPEN.with(|open| open.borrow_mut().pop()) {
            ThreadProfiler::call(|thread| thread.end_scope(offset));
        }
    }

    fn plot(&self, _: &'static str, _: i64) {}

    /// A frame of the app: what puffin shows as one, the unit of its timeline.
    fn frame_mark(&self) {
        GlobalProfiler::lock().new_frame();
    }

    fn message(&self, _: &str) {}
}

/// Installs the bridge when `ELG_PROFILE` is `puffin`. Whether it did.
pub fn install_from_env() -> bool {
    if std::env::var("ELG_PROFILE").as_deref() != Ok("puffin") {
        return false;
    }

    puffin::set_scopes_on(true);
    set_profiler(&BRIDGE);

    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn zones_reach_puffin_as_scopes_of_the_frame() {
        puffin::set_scopes_on(true);

        let seen = Arc::new(Mutex::new(0_usize));
        let counter = seen.clone();
        let sink = GlobalProfiler::lock().add_sink(Box::new(move |frame| {
            *counter.lock().unwrap() += frame.meta().num_scopes;
        }));

        // One zone inside another, then the end of the frame.
        BRIDGE.zone_begin("outer");
        BRIDGE.zone_begin("inner");
        BRIDGE.zone_end();
        BRIDGE.zone_end();
        BRIDGE.frame_mark();

        // The frame that has them is the one that ends now.
        BRIDGE.frame_mark();
        GlobalProfiler::lock().remove_sink(sink);

        assert!(*seen.lock().unwrap() >= 2, "{}", seen.lock().unwrap());
    }
}
