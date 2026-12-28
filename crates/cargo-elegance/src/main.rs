//! `cargo elegance <command>`: build and serve Elegance applications.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1).peekable();

    // Cargo invokes `cargo elegance ...` as `cargo-elegance elegance ...`.
    if args.peek().is_some_and(|arg| arg == "elegance") {
        args.next();
    }

    let Some(command) = args.next() else {
        print_usage();

        return ExitCode::FAILURE;
    };
    let rest: Vec<String> = args.collect();
    let ok = match command.as_str() {
        "web" => cargo_elegance::web::run(&rest),
        "--version" | "-V" => {
            println!("cargo-elegance {}", cargo_elegance::VERSION);

            true
        }
        "--help" | "-h" | "help" => {
            print_usage();

            true
        }
        other => {
            eprintln!("cargo-elegance: unknown command `{other}`");
            print_usage();

            false
        }
    };

    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn print_usage() {
    eprintln!(
        "usage: cargo elegance web [-p PACKAGE] [--bin NAME | --example NAME] [--manifest-path PATH] [--release] [--no-webgl] [--serve [PORT]]\n\
         \n\
         Builds an Elegance application for the browser and writes a deployable folder under <target>/web/<name>/."
    );
}
