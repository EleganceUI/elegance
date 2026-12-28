//! Motion that follows state and time: `cargo run -p eleganceui-examples --example motion`.
//!
//! Demonstrates a highlight that travels between tabs (`Namespace` and `.matched_geometry`), an animation in named steps
//! that a button starts (`PhaseAnimator`), and a dial that is drawn for the time (`TimelineView` and `Canvas`), each with
//! what it does when the system asks for less motion.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;
use std::f32::consts::TAU;

const SPANS: [(&str, f64); 3] = [("10 s", 10.0), ("30 s", 30.0), ("60 s", 60.0)];

#[component]
fn SpanTab(index: usize, selected: State<usize>, highlight: Namespace) -> impl IntoView {
    elg! {
        Button(SPANS[index].0, move || {
            with_animation(Animation::spring(0.32, 0.82), || selected.set(index));
        })
            .style(PlainButtonStyle)
            .foreground_style(move || {
                if selected.get() == index { ThemeColor::OnAccent } else { ThemeColor::Primary }
            })
            .padding(horizontal: 16, vertical: 7)
            .background_view(elg! {
                ZStack {
                    // One view of this name is there at a time: the new one starts from the frame of the old one.
                    if selected.get() == index {
                        Capsule().fill(.accent).matched_geometry("highlight", highlight.clone())
                    }
                }
            })
    }
}

/// A dial whose hand goes around once in the span that is selected.
#[component]
fn Dial(selected: State<usize>, paused: State<bool>) -> impl IntoView {
    elg! {
        TimelineView(
            // With less motion the hand moves once a second, as that of a clock does.
            TimelineSchedule::animation().reduced_motion(ReducedMotionPolicy::Periodic(1.0)),
        ) { time in
            Canvas(move |dial| {
                let (_, span) = SPANS[selected.get()];
                let turn = (time.elapsed() / span).fract() as f32;
                let center = Point::new(dial.size().width / 2.0, dial.size().height / 2.0);
                let radius = center.x.min(center.y) - 6.0;

                draw_dial(dial, center, radius, turn);
            })
            .frame(150, 150)
            .accessibility_hidden(true)
        }
        .paused(paused)
    }
}

fn draw_dial(dial: &mut GraphicsContext, center: Point, radius: f32, turn: f32) {
    let on_dial = |turn: f32, radius: f32| {
        let angle = turn * TAU - TAU / 4.0;

        Point::new(
            center.x + angle.cos() * radius,
            center.y + angle.sin() * radius,
        )
    };
    let mut line = |from: Point, to: Point, color: Color, width: f32| {
        let mut path = Path::new();

        path.move_to(from).line_to(to);
        dial.stroke_path(&path, color, &StrokeStyle::solid(width));
    };

    for tick in 0..60_u8 {
        let at = f32::from(tick) / 60.0;
        let long = tick % 5 == 0;
        let color = if at <= turn {
            Color::hex(0x3E8EF7)
        } else {
            Color::hex(0x8A8F98).with_opacity(0.45)
        };

        line(
            on_dial(at, radius - if long { 12.0 } else { 7.0 }),
            on_dial(at, radius),
            color,
            if long { 2.5 } else { 1.5 },
        );
    }

    line(
        center,
        on_dial(turn, radius - 20.0),
        Color::hex(0xE5484D),
        2.5,
    );
}

#[derive(Clone, Copy, PartialEq)]
enum Launch {
    Ready,
    Crouch,
    Fly,
    Land,
}

/// A rocket that goes through the steps of a launch once for each press.
#[component]
#[derive(LayoutExt)]
fn Rocket(launches: State<i32>) -> impl IntoView {
    elg! {
        PhaseAnimator(
            [Launch::Ready, Launch::Crouch, Launch::Fly, Launch::Land],
            animation_for: |phase: &Launch| match phase {
                Launch::Fly => Animation::spring(0.45, 0.6),
                _ => Animation::smooth(0.25),
            },
        ) { phase in
            Image("rocket-launch")
                .font(.large_title)
                .foreground_style(.accent)
                .scale_effect(move || match phase.get() {
                    Launch::Crouch => 0.8,
                    Launch::Fly => 1.25,
                    _ => 1.0,
                })
                .offset(0.0, move || match phase.get() {
                    Launch::Crouch => 6.0,
                    Launch::Fly => -44.0,
                    _ => 0.0,
                })
                .accessibility_hidden(true)
        }
        .trigger(launches)
    }
}

#[component]
fn Motion() -> impl IntoView {
    let highlight = Namespace::new();
    let selected = State::new(0_usize);
    let paused = State::new(false);
    let mut launches = State::new(0_i32);

    elg! {
        VStack(spacing: 24) {
            HStack(spacing: 4) {
                ForEach((0..SPANS.len()).collect::<Vec<_>>(), id: |index| *index) { index in
                    SpanTab(index: *index, selected: selected, highlight: highlight.clone())
                }
            }
            .padding(4)
            .background_in(.surface, Capsule())

            HStack(spacing: 48) {
                VStack(spacing: 12) {
                    Dial(selected: selected, paused: paused)
                    Toggle("Pause the dial", paused)
                }
                VStack(spacing: 12) {
                    Rocket(launches: launches).frame(width: 120, height: 150, alignment: .bottom)
                    Button("Launch", move || launches += 1)
                }
            }
        }
        .padding(28)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    App::new()
        .window(WindowDesc::new("Motion").size(520, 340), Motion)
        .run()
}
