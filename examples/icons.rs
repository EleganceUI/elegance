//! Icons: `cargo run -p eleganceui-examples --example icons`, or `cargo xtask web icons --serve`. On the
//! web the fonts of the icons are not in the program: the page fetches them when the first icon is made,
//! and they appear when they have come.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;

#[component]
fn Icons() -> impl IntoView {
    elg! {
        VStack(spacing: 16) {
            Text("Icons").font(.large_title)
            HStack(spacing: 12) {
                Image("star")
                Image("heart")
                Image("house")
            }
            .font(.large_title)
            Label("Star", Image::system("star"))
        }
        .padding(24)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(WindowDesc::new("Icons").size(360, 280), Icons);
    app.run()
}
