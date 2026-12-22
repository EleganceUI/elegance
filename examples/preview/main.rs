#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Preview: a component shown on its own, with sample data, and the whole app. The previews of the bindings were
// found by a host (`cargo elegance preview`); here they are a window of their own, and what reloads it
// as you edit is hot patching:
//
//   cargo run --example preview                       the app
//   cargo run --example preview -- previews           the previews of components/profile_card.rs
//   dx serve --hot-patch --package eleganceui-examples --features hotreload --example preview [-- previews]

mod components;
mod root;

use std::process::ExitCode;

use eleganceui::prelude::*;

fn previews_root() -> impl IntoView {
    components::Previews
}

fn app_root() -> impl IntoView {
    root::Root
}

fn main() -> Result<ExitCode, Error> {
    let previews = std::env::args().nth(1).as_deref() == Some("previews");
    let window = WindowDesc::new("Preview").size(760, 560);

    if previews {
        App::new().window_fn(window, previews_root).run()
    } else {
        App::new().window_fn(window, app_root).run()
    }
}
