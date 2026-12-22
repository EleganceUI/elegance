//! Continuous Elegance animations redrawing every frame:
//! `cargo run -p eleganceui-examples --example animation`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;
use elg_paint::Color;

#[component]
fn ContinuousAnimation() -> impl IntoView {
    let active = State::new(false);

    elg! {
        VStack(spacing: 24) {
            Text("Continuous Elegance Animation").font(.title)
            HStack(spacing: 24) {
                RoundedRectangle(16.0)
                    .fill(Color::new(0.24, 0.56, 0.96, 1.0))
                    .frame(96, 96)
                    .offset(move || if active.get() { 60.0 } else { -60.0 }, 0.0)
                    .animation(Animation::smooth(1.2).repeat_forever(true), active)

                RoundedRectangle(48.0)
                    .fill(Color::new(0.95, 0.42, 0.34, 1.0))
                    .frame(72, 72)
                    .opacity(move || if active.get() { 1.0 } else { 0.25 })
                    .scale_effect(move || if active.get() { 1.25 } else { 0.75 })
                    .animation(Animation::smooth(0.9).repeat_forever(true), active)
            }
            .frame(width: 340, height: 140)
        }
        .padding(32)
        .on_appear(move || active.set(true))
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(
        WindowDesc::new("Animation").size(480, 320),
        ContinuousAnimation,
    );
    app.run()
}
