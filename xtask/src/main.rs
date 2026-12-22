//! Developer tasks: `cargo xtask <command>`.

mod json;
#[path = "../../crates/elg-net/src/sha256.rs"]
mod sha256;
mod tokens;
mod web;

use std::process::{Command, ExitCode};

fn run(program: &str, args: &[&str]) -> bool {
    run_with(program, args, &[])
}

fn run_with(program: &str, args: &[&str], env: &[(&str, &str)]) -> bool {
    run_in(program, args, env, &[])
}

/// Runs a program with `env` set and the variables named in `unset` taken out.
fn run_in(program: &str, args: &[&str], env: &[(&str, &str)], unset: &[&str]) -> bool {
    let mut command = Command::new(program);

    command.args(args).envs(env.iter().copied());

    for name in unset {
        command.env_remove(name);
    }

    command.status().is_ok_and(|s| s.success())
}

/// The layers that an app is made of, built for the browser (`wasm32-unknown-unknown`): the check that
/// what is written stays free of what the web does not have, such as threads to wait on, the clock of
/// `Instant` and the libraries of the desktop. It is not part of `ci`: it needs that target, which
/// `rustup target add wasm32-unknown-unknown` installs.
fn wasm_check() -> bool {
    let target = "wasm32-unknown-unknown";
    let checks: &[(&str, &[&str])] = &[
        (
            "eleganceui + counter example (default)",
            &[
                "check",
                "--target",
                target,
                "-p",
                "eleganceui",
                "-p",
                "eleganceui-examples",
                "--example",
                "counter",
            ],
        ),
        (
            "eleganceui (webgl)",
            &[
                "check",
                "--target",
                target,
                "-p",
                "eleganceui",
                "--features",
                "webgl",
            ],
        ),
        (
            "eleganceui (no default features)",
            &[
                "check",
                "--target",
                target,
                "-p",
                "eleganceui",
                "--no-default-features",
            ],
        ),
        (
            "wasm clippy (elg-platform, elg-app)",
            &[
                "clippy",
                "--target",
                target,
                "-p",
                "elg-platform",
                "-p",
                "elg-app",
                "--",
                "-D",
                "warnings",
            ],
        ),
    ];

    for (label, args) in checks {
        if !run("cargo", args) {
            eprintln!(
                "xtask: wasm check `{label}` failed for {target}; is the target installed (`rustup target add {target}`)?"
            );

            return false;
        }
    }

    true
}

/// Whether a program can be started.
fn have(program: &str) -> bool {
    Command::new(program).arg("--help").output().is_ok()
}

/// Real windows: the platform's own smoke tests, and an app run through its entry point, on every system, with real
/// input that Elegance makes itself (`SyntheticInput`). Linux needs a display server for them, and a virtual one is
/// made for each run (`xvfb-run`), at a scale of 1 and of 1.5; a virtual X server has no adapter but the CPU one that
/// can present, which is the one asked for. Without `xvfb-run` the checks are left out there, and say so. macOS and
/// Windows have a window system in the session of a user, and the tests run in it as they are, on the adapter they
/// have; the test must not pass by skipping on any of them, so an adapter that can present is required. The tests
/// of popups that are windows of their own say that they have nothing to check where popups are panels (macOS and
/// Windows).
fn window_smoke(patched: bool) -> bool {
    // A virtual display is what makes a window system where there is none: Linux has `xvfb-run`, and the other
    // systems do not need it, as they are in the session of a user.
    let virtual_display = have("xvfb-run");

    if !virtual_display {
        eprintln!(
            "xtask: no xvfb-run, so the window tests run in the session as it is (and say so where there is no display)"
        );
    }

    let tests = [
        ("elg-platform", "window_smoke"),
        ("elg-platform", "input_smoke"),
        ("elg-platform", "resize_smoke"),
        ("elg-platform", "host_smoke"),
        ("elg-app", "run_smoke"),
        ("elg-app", "popup_smoke"),
        ("elg-app", "menu_smoke"),
        ("elg-app", "tooltip_smoke"),
        ("elg-app", "run_thread"),
        ("elg-app", "run_panic"),
    ];

    // Every test is run, whatever fails before it.
    let results: Vec<bool> = tests
        .iter()
        .flat_map(|(package, test)| {
            let scales: &[&str] = if virtual_display {
                &["1", "1.5"]
            } else {
                &[""]
            };

            scales
                .iter()
                .map(move |scale| window_test(virtual_display, package, test, scale, patched))
        })
        .collect();

    results.iter().all(|passed| *passed)
}

/// The cargo options that build on the patched wgpu-hal of this repository (`patches/wgpu-hal.toml`), or none.
fn patch_config(patched: bool) -> &'static [&'static str] {
    if patched {
        &["--config", "patches/wgpu-hal.toml"]
    } else {
        &[]
    }
}

/// The features of the window tests: the system, and with the patched wgpu-hal the feature that says so.
fn system_features(patched: bool) -> &'static str {
    if patched {
        "elg-platform/system,elg-platform/patched-wgpu-hal"
    } else {
        "elg-platform/system"
    }
}

/// One window test, at one scale in a virtual display (`""` in the session as it is, where the scale is the
/// screen's).
fn window_test(
    virtual_display: bool,
    package: &str,
    test: &str,
    scale: &str,
    patched: bool,
) -> bool {
    // What the window tests are of is behind a feature that nothing else turns on when only this
    // package is asked for.
    let mut cargo = vec!["cargo"];

    cargo.extend(patch_config(patched));
    cargo.extend([
        "test",
        "-p",
        package,
        "--features",
        system_features(patched),
    ]);
    cargo.extend(["--test", test]);

    // The input that the tests make is Elegance's own, on every system: where the window system can be given
    // input (all of them but a Wayland session) a test that cannot make it fails and does not skip.
    if !virtual_display {
        return run_with(
            cargo[0],
            &cargo[1..],
            &[("ELG_GPU_REQUIRED", "1"), ("ELG_INPUT_REQUIRED", "1")],
        );
    }

    // No reset: a server that has its last client go starts again, and refuses the next for a moment.
    let mut args = vec!["-a", "-s", "-screen 0 1024x768x24 -noreset"];

    args.extend(cargo.iter().copied());

    // A session of Wayland has `WAYLAND_DISPLAY`, which winit prefers to the virtual display: it is taken out, so that
    // the windows are on the virtual one, where input can be made.
    run_in(
        "xvfb-run",
        &args,
        // The test must not pass by skipping: an adapter that can present is required.
        &[
            ("ELG_GPU_SOFTWARE", "1"),
            ("ELG_GPU_REQUIRED", "1"),
            // The virtual display has no compositing manager, and the popups of these tests
            // are windows of their own.
            ("ELG_POPUP_WINDOWS", "1"),
            ("WINIT_X11_SCALE_FACTOR", scale),
            ("ELG_INPUT_REQUIRED", "1"),
        ],
        &["WAYLAND_DISPLAY", "WAYLAND_SOCKET"],
    )
}

/// Runs cargo with `args` on the software adapter (`ELG_GPU_SOFTWARE=1`), unless `ELG_ONE_ADAPTER=1` says that the
/// machine has one adapter (a runner of CI): the tests ran on it already, and would run on it again, as a request for
/// the software adapter falls back to the one there is. True when it passed or was left out.
fn on_the_software_adapter(args: &[&str]) -> bool {
    if std::env::var("ELG_ONE_ADAPTER").is_ok_and(|value| value == "1") {
        println!(
            "xtask: ELG_ONE_ADAPTER=1, so `cargo {}` on the software adapter is left out: it ran on the one adapter",
            args.join(" ")
        );

        return true;
    }

    run_with("cargo", args, &[("ELG_GPU_SOFTWARE", "1")])
}

/// What `cargo xtask ci` runs. Formatting, the generated files and clippy come first and end the run when they fail:
/// they are quick, and tests of code that does not pass them are not worth the time they take. Every other step then
/// runs, whatever fails before it, and the run says which failed: a system that has not run some of them before
/// (macOS and Windows ran none of the app's) says all that is wrong in one run, and not one failure at a time.
fn ci() -> bool {
    let checks = run("cargo", &["fmt", "--all", "--check"])
        && tokens::design_tokens(true)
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
        );

    if !checks {
        return false;
    }

    // An array runs each step, in order: nothing short-circuits.
    let steps = [
        (
            // Every failing test program is reported, not the first alone.
            "the tests of the workspace",
            run("cargo", &["test", "--workspace", "--no-fail-fast"]),
        ),
        (
            // The facade must also compile without default features (`inspector`, `image-formats`).
            "eleganceui without default features",
            run(
                "cargo",
                &["check", "-p", "eleganceui", "--no-default-features"],
            ),
        ),
        (
            // The decoders of image files are features: with none of them built, a format is an
            // error that says so, and this path has tests that the build above does not run.
            "the tests of elg-media without the image formats",
            run(
                "cargo",
                &["test", "-p", "elg-media", "--no-default-features", "--lib"],
            ),
        ),
        (
            // The renderer's tests again on the CPU adapter, where effects are checked at full
            // strength and fewer effects are checked on the adapter they are meant for.
            "the tests of elg-render on the software adapter",
            on_the_software_adapter(&["test", "-p", "elg-render", "--no-fail-fast"]),
        ),
        (
            "the tests of elg-app on the software adapter",
            on_the_software_adapter(&["test", "-p", "elg-app", "--no-fail-fast"]),
        ),
        (
            // Frames of another Vulkan device imported into the renderer's, on the CPU adapter, which
            // can import memory and cannot export semaphores: release is by completion there. The
            // test must not pass by skipping.
            "the import of frames of another Vulkan device",
            run_with(
                "cargo",
                &[
                    "test",
                    "-p",
                    "elg-platform",
                    "--features",
                    "system",
                    "--test",
                    "gpu_image_vulkan",
                ],
                &[("ELG_GPU_SOFTWARE", "1"), ("ELG_GPU_REQUIRED", "1")],
            ),
        ),
        (
            // Without the inspector: its code is left out, and F12 is the app's.
            "clippy of elg-app without the inspector",
            run(
                "cargo",
                &[
                    "clippy",
                    "-p",
                    "elg-app",
                    "--no-default-features",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ],
            ),
        ),
        (
            "the inspector test of elg-app without the inspector",
            run_with(
                "cargo",
                &[
                    "test",
                    "-p",
                    "elg-app",
                    "--no-default-features",
                    "--test",
                    "inspector",
                ],
                &[("ELG_GPU_SOFTWARE", "1")],
            ),
        ),
        (
            // Hot patching, which is a feature that `dx` runs: the handling of what the server says, and that
            // a patch makes the roots of the windows again.
            "clippy of elg-app with hot patching",
            run(
                "cargo",
                &[
                    "clippy",
                    "-p",
                    "elg-app",
                    "--features",
                    "hotreload",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ],
            ),
        ),
        (
            "the tests of elg-app with hot patching",
            run(
                "cargo",
                &["test", "-p", "elg-app", "--features", "hotreload", "--lib"],
            ),
        ),
        (
            // The profiler of puffin, a feature that is off: the bridge of the zones to it and the server.
            "clippy of elg-core and elg-app with the profiler",
            run(
                "cargo",
                &[
                    "clippy",
                    "-p",
                    "elg-core",
                    "-p",
                    "elg-app",
                    "--features",
                    "puffin",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ],
            ),
        ),
        (
            "the tests of elg-core with the profiler",
            run(
                "cargo",
                &["test", "-p", "elg-core", "--features", "puffin", "--lib"],
            ),
        ),
        ("the window tests", window_smoke(false)),
    ];
    let failed: Vec<&str> = steps
        .iter()
        .filter(|(_, passed)| !passed)
        .map(|(name, _)| *name)
        .collect();

    if !failed.is_empty() {
        eprintln!("xtask: failed: {}", failed.join("; "));
    }

    failed.is_empty()
}

/// Compiles the renderer's shaders with FXC on the Direct3D 12 adapter of this machine and writes them to the file
/// that Elegance ships (`crates/elg-platform/src/gpu_image/dx12/shaders.bin`), for a debug build and for a release
/// build of wgpu, which compile them differently: the test `dx12_built_in_shaders`, told to write. Run it on Windows
/// when a shader, a layout of the renderer or wgpu changes; the test fails until it is.
fn dx12_shaders() -> bool {
    if std::env::consts::OS != "windows" {
        eprintln!("xtask: dx12-shaders compiles with the Direct3D 12 of Windows: run it there");

        return false;
    }

    let write = [("ELG_WRITE_DX12_SHADERS", "1")];
    let test = [
        "--config",
        "patches/wgpu-hal.toml",
        "test",
        "-p",
        "elg-platform",
        "--features",
        "system,patched-wgpu-hal",
        "--test",
        "dx12_built_in_shaders",
    ];
    let release: Vec<&str> = test.iter().copied().chain(["--release"]).collect();

    let debug_written = run_with("cargo", &test, &write);
    let release_written = debug_written && run_with("cargo", &release, &write);
    let verified = release_written && run("cargo", &test) && run("cargo", &release);

    // Restore `Cargo.lock` so `wgpu-hal` points back to crates.io instead of `third_party/wgpu-hal`.
    let _ = run("cargo", &["check", "-q", "-p", "xtask"]);

    verified
}

/// What only the build on the patched wgpu-hal (`third_party/wgpu-hal`, `patches/wgpu-hal.toml`) can show: it passes
/// clippy with the feature `patched-wgpu-hal`, a Vulkan window that is resized does not wait for the device at each size
/// (`resize_smoke`), and on Windows the renderer's shaders are the ones that Elegance ships compiled
/// (`dx12_built_in_shaders`, `dx12_shaders`). `ci` runs on the wgpu-hal of crates.io and does none of it. A build with the
/// patch changes the wgpu-hal entry of `Cargo.lock`, which a build without it changes back.
fn patched() -> bool {
    let passed = patched_checks();

    // A build without the patch puts the `wgpu-hal` entry of `Cargo.lock` back as it is committed, whatever the checks said.
    let _ = run("cargo", &["check", "-q", "-p", "xtask"]);

    passed
}

fn patched_checks() -> bool {
    let features = "elg-platform/patched-wgpu-hal,elg-render/patched-wgpu-hal";
    let clippy = run(
        "cargo",
        // After the subcommand: `cargo --config .. clippy` does not hand the option to the cargo that clippy runs.
        &[
            "clippy",
            "--config",
            "patches/wgpu-hal.toml",
            "--workspace",
            "--all-targets",
            "--features",
            features,
            "--",
            "-D",
            "warnings",
        ],
    );

    if !clippy {
        return false;
    }

    let virtual_display = have("xvfb-run");
    let scales: &[&str] = if virtual_display {
        &["1", "1.5"]
    } else {
        &[""]
    };
    let resized: Vec<bool> = scales
        .iter()
        .map(|scale| window_test(virtual_display, "elg-platform", "resize_smoke", scale, true))
        .collect();
    let mut passed = resized.iter().all(|ok| *ok);

    if std::env::consts::OS == "windows" {
        for test in ["dx12_built_in_shaders", "dx12_shaders"] {
            passed &= run(
                "cargo",
                &[
                    "--config",
                    "patches/wgpu-hal.toml",
                    "test",
                    "-p",
                    "elg-platform",
                    "--features",
                    "system,patched-wgpu-hal",
                    "--test",
                    test,
                ],
            );
        }
    }

    passed
}

fn main() -> ExitCode {
    let command = std::env::args().nth(1).unwrap_or_default();
    let ok = match command.as_str() {
        "ci" => ci(),
        "patched" => patched(),
        "wasm-check" => wasm_check(),
        "web" => web::web(&std::env::args().skip(2).collect::<Vec<_>>()),
        "web-perf" => web::perf(&std::env::args().skip(2).collect::<Vec<_>>()),
        "dx12-shaders" => dx12_shaders(),
        "design-tokens" => {
            tokens::design_tokens(std::env::args().nth(2).as_deref() == Some("--check"))
        }
        _ => {
            eprintln!(
                "usage: cargo xtask <ci|patched|wasm-check|web [EXAMPLE] [--release] [--no-webgl] [--serve [PORT]]|web-perf [EXAMPLE] [--webgl] [--cpu N] [--kbps N] [--rtt MS] [--scheme light|dark]|design-tokens [--check]|dx12-shaders>\n\nGPU tests skip when there is no adapter; set ELG_GPU_REQUIRED=1 to make that a failure."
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
