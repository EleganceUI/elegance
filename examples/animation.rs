//! Continuous and keyframe Elegance animations:
//! `cargo run -p eleganceui-examples --example animation`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;

#[component]
fn ContinuousAnimation() -> impl IntoView {
    let active = State::new(false);
    let mut shakes = State::new(0i32);
    let pulsing = State::new(true);

    let bounce = elg! {
        KeyframeTimeline {
            KeyframeTrack(.offset_y) {
                LinearKeyframe(0.0, duration: 0.08)
                SpringKeyframe(-28.0, duration: 0.36, spring: .bouncy)
                SpringKeyframe(0.0, duration: 0.44, spring: .smooth)
            }
            KeyframeTrack(.scale_y) {
                SpringKeyframe(0.86, duration: 0.1, spring: .snappy)
                SpringKeyframe(1.14, duration: 0.28, spring: .bouncy)
                SpringKeyframe(1.0, duration: 0.42, spring: .smooth)
            }
            KeyframeTrack(.rotation) {
                CubicKeyframe(-6.0, duration: 0.26)
                CubicKeyframe(6.0, duration: 0.26)
                CubicKeyframe(0.0, duration: 0.36)
            }
        }
    };

    let shake = elg! {
        KeyframeTimeline {
            KeyframeTrack(.offset_x) {
                SpringKeyframe(-14.0, duration: 0.07, spring: .snappy)
                SpringKeyframe(14.0, duration: 0.07, spring: .snappy)
                SpringKeyframe(-8.0, duration: 0.07, spring: .snappy)
                SpringKeyframe(8.0, duration: 0.07, spring: .snappy)
                SpringKeyframe(0.0, duration: 0.12, spring: .smooth)
            }
            KeyframeTrack(.skew_x) {
                LinearKeyframe(-8.0, duration: 0.07)
                LinearKeyframe(8.0, duration: 0.07)
                LinearKeyframe(-4.0, duration: 0.07)
                LinearKeyframe(0.0, duration: 0.19)
            }
        }
    };

    let pulse = elg! {
        KeyframeTimeline {
            KeyframeTrack(.scale) {
                CubicKeyframe(1.14, duration: 0.55)
                CubicKeyframe(1.0, duration: 0.55)
            }
            KeyframeTrack(.opacity) {
                CubicKeyframe(0.55, duration: 0.55)
                CubicKeyframe(1.0, duration: 0.55)
            }
        }
    };

    elg! {
        VStack(spacing: 24) {
            Text("Implicit & Keyframe Animations").font(.title)

            HStack(spacing: 28) {
                RoundedRectangle(16.0)
                    .fill(Color::new(0.24, 0.56, 0.96, 1.0))
                    .frame(84, 84)
                    .offset(move || if active.get() { 44.0 } else { -44.0 }, 0.0)
                    .animation(Animation::smooth(1.2).repeat_forever(true), active)

                RoundedRectangle(16.0)
                    .fill(LinearGradient::colors([Color::hex(0x47CF73), Color::hex(0x3EA6FF)]))
                    .overlay(Text("Bounce").foreground_style(.white))
                    .frame(84, 84)
                    .keyframe_animator(bounce, repeating: true, anchor: .bottom)

                RoundedRectangle(42.0)
                    .fill(Color::new(0.95, 0.42, 0.34, 1.0))
                    .overlay(Text("Pulse").foreground_style(.white))
                    .frame(84, 84)
                    .keyframe_animator(pulse, active: pulsing, repeating: true)
            }
            .frame(height: 140)

            HStack(spacing: 16) {
                Button("Trigger Shake", move || shakes += 1)
                    .keyframe_animator(shake, trigger: shakes)
                Toggle("Pulse active", pulsing)
            }
        }
        .padding(32)
        .on_appear(move || active.set(true))
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(
        WindowDesc::new("Animation").size(560, 360),
        ContinuousAnimation,
    );
    app.run()
}
