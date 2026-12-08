//! Developer tasks: `cargo xtask <command>`.

use std::process::{Command, ExitCode};

fn run(program: &str, args: &[&str]) -> bool {
    run_with(program, args, &[])
}

fn run_with(program: &str, args: &[&str], env: &[(&str, &str)]) -> bool {
    Command::new(program)
        .args(args)
        .envs(env.iter().copied())
        .status()
        .is_ok_and(|s| s.success())
}

fn main() -> ExitCode {
    let command = std::env::args().nth(1).unwrap_or_default();
    let ok = match command.as_str() {
        "ci" => {
            run("cargo", &["fmt", "--all", "--check"])
                && run(
                    "cargo",
                    &[
                        "clippy",
                        "--workspace",
                        "--all-targets",
                        "--",
                        "-D",
                        "warnings",
                    ],
                )
                && run("cargo", &["test", "--workspace"])
                // The renderer's tests again on the CPU adapter, where effects are checked at full
                // strength and fewer effects are checked on the adapter they are meant for.
                && run_with(
                    "cargo",
                    &["test", "-p", "elg-gpu"],
                    &[("ELG_GPU_SOFTWARE", "1")],
                )
        }
        _ => {
            eprintln!(
                "usage: cargo xtask <ci>\n\nGPU tests skip when there is no adapter; set ELG_GPU_REQUIRED=1 to make that a failure."
            );
            false
        }
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
