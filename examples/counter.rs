//! A counter, in a window: `cargo run -p eleganceui-examples --example counter`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;

#[component]
fn Counter() -> impl IntoView {
    let mut count = State::new(0);

    elg! {
        VStack(spacing: 16) {
            Text("{count}").font(.large_title)
            HStack(spacing: 8) {
                Button("−", move || count -= 1)
                Button("+", move || count += 1)
            }
        }
        .padding(24)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(WindowDesc::new("Counter").size(360, 280), Counter);
    app.run()
}
