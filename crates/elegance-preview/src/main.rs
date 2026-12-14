//! The host of a module of views: a window that shows its root or its previews, with the badge of the
//! last build, and that loads the module again when its file is a new one.
//!
//! ```text
//! elegance-preview --module target/debug/libviews.so [--build "cargo build -p views"]
//!                  [--watch crates/views/src]... [--root | --previews] [--app-hash N]
//! ```

// The framework is the library that the module links too, and not a copy of it.
extern crate elegance_dylib;

use elegance::{App, WindowDesc};
use elg_hot_reload::{HotReload, HotReloadOptions, HotReloadShow};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: elegance-preview --module FILE [--build COMMAND] [--watch PATH]... \
[--root | --previews] [--app-hash N]";

/// What the arguments say, or why they are not right.
fn options(arguments: impl Iterator<Item = String>) -> Result<HotReloadOptions, String> {
    let mut arguments = arguments;
    let mut module = None;
    let mut options = HotReloadOptions::new(PathBuf::new());

    options.show = HotReloadShow::Previews;

    while let Some(argument) = arguments.next() {
        let mut value = |name: &str| arguments.next().ok_or(format!("{name} needs a value"));

        match argument.as_str() {
            "--module" => module = Some(PathBuf::from(value("--module")?)),
            "--build" => options.build_command = Some(value("--build")?),
            "--watch" => options.watch.push(PathBuf::from(value("--watch")?)),
            "--app-hash" => {
                options.app_hash = value("--app-hash")?
                    .parse()
                    .map_err(|_| "--app-hash needs a number".to_owned())?;
            }
            "--root" => options.show = HotReloadShow::Root,
            "--previews" => options.show = HotReloadShow::Previews,
            other => return Err(format!("what is {other}?")),
        }
    }

    options.module = module.ok_or("--module is needed")?;

    Ok(options)
}

fn main() -> ExitCode {
    let options = match options(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(problem) => {
            eprintln!("{problem}\n{USAGE}");

            return ExitCode::from(2);
        }
    };

    let app = App::new();
    let host = HotReload::new(options);

    app.window(
        WindowDesc::new("Elegance preview").size(900, 700),
        host.view(),
    );

    match app.run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error}");

            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(arguments: &[&str]) -> Result<HotReloadOptions, String> {
        options(arguments.iter().map(|argument| (*argument).to_owned()))
    }

    #[test]
    fn the_arguments_make_the_options() {
        let options = parsed(&[
            "--module",
            "views.so",
            "--build",
            "cargo build",
            "--watch",
            "a",
            "--watch",
            "b",
            "--root",
            "--app-hash",
            "7",
        ])
        .expect("good arguments");

        assert_eq!(options.module, PathBuf::from("views.so"));
        assert_eq!(options.build_command.as_deref(), Some("cargo build"));
        assert_eq!(options.watch, [PathBuf::from("a"), PathBuf::from("b")]);
        assert_eq!(options.show, HotReloadShow::Root);
        assert_eq!(options.app_hash, 7);
    }

    #[test]
    fn previews_are_what_is_shown_unless_the_root_is_asked_for_and_a_module_is_needed() {
        assert_eq!(
            parsed(&["--module", "m"]).unwrap().show,
            HotReloadShow::Previews
        );
        assert!(parsed(&[]).is_err());
        assert!(parsed(&["--module"]).is_err());
        assert!(parsed(&["--module", "m", "--app-hash", "x"]).is_err());
        assert!(parsed(&["--module", "m", "--nope"]).is_err());
    }
}
