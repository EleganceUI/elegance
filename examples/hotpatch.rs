//! A window whose root is patched while the app runs: change a string below, save, and the window shows
//! the change in about a second, with what the app keeps outside the views as it was.
//!
//! ```text
//! cargo install dioxus-cli --version =0.7.12
//! dx serve --hot-patch --package eleganceui-examples --example hotpatch --features hotreload
//! ```
//!
//! `dx` patches the crate that is run and what it changes of the workspace crates below it, and carries a
//! patch to every workspace crate that depends on the crate that was edited. That is why the examples are a
//! package of their own, which nothing depends on: an example of the `eleganceui` crate made `dx` ask for
//! crates that it had not built.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;
use std::process::ExitCode;

fn root() -> impl IntoView {
    let greeting = "Hello, hot patch";

    // Said each time the root is made, which a patch makes happen again with the new code.
    eprintln!("hotpatch root made: {greeting}");

    VStack::new()
        .spacing(8.0)
        .child(Text::new(greeting))
        .child(Text::new("Change this text, and save."))
        .padding(24.0)
}

fn main() -> ExitCode {
    let app = App::new();

    app.window_fn(WindowDesc::new("Hot patch").size(420, 160), root);

    app.run().unwrap_or(ExitCode::FAILURE)
}
