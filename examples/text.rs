//! The bundled fonts: Inter, its italic, JetBrains Mono, and Greek and Cyrillic, which are not in the
//! program: on the web the page fetches them when the first of these characters is drawn.
//! `cargo run -p eleganceui-examples --example text`, or `cargo xtask web text --serve`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;

#[component]
fn Text_() -> impl IntoView {
    elg! {
        VStack(spacing: 10) {
            Text("Inter: The quick brown fox").font(Font::inter(20.0, 400_u16))
            Text("Inter italic: The quick brown fox").font(Font::inter(20.0, 400_u16).italic(true))
            Text("Inter bold: The quick brown fox").font(Font::inter(20.0, 700_u16))
            Text("Mono: let x = 0;").font(Font::mono(18.0, 400_u16))
            Text("Greek: Ελληνικά Ωμέγα").font(Font::inter(20.0, 400_u16))
            Text("Cyrillic: Привет, мир").font(Font::inter(20.0, 400_u16))
            Text("Platform font: Hello").font(.body)
        }
        .padding(24)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(WindowDesc::new("Text").size(460, 340), Text_);
    app.run()
}
