//! Views for a module that is shown by `elegance-preview`: change what they say, build this crate again,
//! and the window shows the change.
//!
//! ```text
//! cargo build -p elegance-preview
//! target/debug/elegance-preview --module target/debug/libelegance_example_views.so \
//!     --build "cargo build -p elegance-example-views" --watch crates/elegance-example-views/src
//! ```

// The framework is the library that the app that loads this module links, and not a copy of it.
extern crate elegance_dylib;

use elegance::{IntoView, LifecycleExt, Text, ViewExt};
use std::sync::atomic::{AtomicU32, Ordering};

static APPEARED: AtomicU32 = AtomicU32::new(0);

/// How many times the root of this module has appeared, which the tests read from the library.
#[unsafe(no_mangle)]
pub extern "C" fn example_appeared() -> u32 {
    APPEARED.load(Ordering::SeqCst)
}

fn hello() -> impl IntoView {
    Text::new("Hello from the module")
        .padding(24.0)
        .on_appear(|| {
            APPEARED.fetch_add(1, Ordering::SeqCst);
        })
}

fn a_longer_text() -> impl IntoView {
    Text::new(
        "A text that is longer, and wraps over a few lines where there is not much room for it.",
    )
    .padding(24.0)
}

elg_hot_reload::module!(
    hello,
    previews: ["Hello" => hello, "A longer text" => a_longer_text]
);
