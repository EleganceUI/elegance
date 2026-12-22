#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// The entry point: opens a window showing the root component.

mod components;
mod root;

use std::process::ExitCode;

use eleganceui::{App, Error, WindowDesc};

fn main() -> Result<ExitCode, Error> {
    App::new()
        .window(WindowDesc::new("Hello Elegance").size(640, 420), root::Root)
        .run()
}
