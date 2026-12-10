//! A counter, in a window: `cargo run -p elegance --example counter`.
//!
//! Text needs fonts, which an app is given until fonts of the system can be found.

use elegance::prelude::*;

#[component]
fn Counter() -> impl IntoView {
    let count = State::new(0);
    let step = count.clone();

    elg! {
        VStack(spacing: 16) {
            Text("{count}").font(.large_title)
            Button("+", move || step.set(step.get() + 1))
        }
        .padding(24)
    }
}

fn main() -> Result<std::process::ExitCode, elg_core::Error> {
    let app = App::new();

    app.window(WindowDesc::new("Counter").size(360, 280), Counter);
    app.run()
}
