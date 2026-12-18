//! With the `puffin` feature, what wgpu does is in a recording too: its own marks of its work reach the
//! profiler as zones, beside those of Elegance.
#![cfg(feature = "puffin")]

use elg_render::gpu::{GpuContext, GpuOptions};
use profiling::puffin::{self, GlobalProfiler};
use std::sync::{Arc, Mutex};

#[test]
fn the_marks_wgpu_puts_on_its_own_work_reach_the_profiler() {
    let context = match GpuContext::new(GpuOptions::from_env()) {
        Ok(context) => context,
        Err(error) => {
            assert!(
                std::env::var("ELG_GPU_REQUIRED").is_err(),
                "no adapter, and ELG_GPU_REQUIRED is set: {error}"
            );
            eprintln!("skipping: {error}");

            return;
        }
    };

    puffin::set_scopes_on(true);

    let names = Arc::new(Mutex::new(Vec::new()));
    let seen = names.clone();
    let sink = GlobalProfiler::lock().add_sink(Box::new(move |frame| {
        let mut seen = seen.lock().unwrap();

        seen.extend(
            frame
                .scope_delta
                .iter()
                .map(|scope| scope.name().to_string()),
        );
    }));

    // Work that wgpu marks: a submit.
    context.queue.submit([]);

    GlobalProfiler::lock().new_frame();
    GlobalProfiler::lock().new_frame();
    GlobalProfiler::lock().remove_sink(sink);

    let names = names.lock().unwrap();

    assert!(
        names.iter().any(|name| name == "Queue::submit"),
        "the zones were {names:?}"
    );
}
