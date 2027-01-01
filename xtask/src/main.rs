//! Developer tasks: `cargo xtask <command>`.

mod tokens;

use cargo_elegance::web::{BuildOptions, DEFAULT_PORT, Target};
use std::fs;
use std::path::Path;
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
            "database-checks example (databases)",
            &[
                "check",
                "--target",
                target,
                "-p",
                "eleganceui-examples",
                "--features",
                "database-checks",
                "--example",
                "database-checks",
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
                "--features",
                "elg-platform/database",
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
        ("elg-platform", "title_bar_smoke"),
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
        (
            // Embedded webviews, an opt-in feature: the platform backends, view layer, and tests.
            "clippy with webview",
            run(
                "cargo",
                &[
                    "clippy",
                    "-p",
                    "elg-platform",
                    "-p",
                    "elg-ui",
                    "-p",
                    "elg-app",
                    "-p",
                    "eleganceui",
                    "--features",
                    "elg-platform/system,eleganceui/webview,eleganceui/test-utils",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ],
            ),
        ),
        (
            "the headless webview tests",
            run(
                "cargo",
                &[
                    "test",
                    "-p",
                    "eleganceui",
                    "--features",
                    "webview,test-utils",
                    "--test",
                    "webview",
                ],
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

/// What only the build on the patched wgpu-hal (`third_party/wgpu-hal`, `patches/wgpu-hal.toml`) can show: it passes
/// clippy with the feature `patched-wgpu-hal`, a Vulkan window that is resized does not wait for the device at each size
/// (`resize_smoke`), and on Windows a DX12 device persists its compiled shaders between runs (`dx12_shaders`). `ci` runs
/// on the wgpu-hal of crates.io and does none of it. A build with the patch changes the wgpu-hal entry of `Cargo.lock`,
/// which a build without it changes back.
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
                "dx12_shaders",
            ],
        );
    }

    passed
}

const DEFAULT_EXAMPLE: &str = "counter";

/// Parses `cargo xtask web [EXAMPLE] [--release] [--no-webgl] [--serve [PORT]]` into
/// `cargo-elegance` build options targeting `eleganceui-examples`.
fn parse_example_web_args(args: &[String]) -> Option<BuildOptions> {
    let mut example = DEFAULT_EXAMPLE.to_owned();
    let mut options = BuildOptions {
        package: Some("eleganceui-examples".to_owned()),
        ..BuildOptions::default()
    };
    let mut args = args.iter().peekable();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--release" => options.release = true,
            "--no-webgl" => options.webgl = false,
            "--serve" => {
                let port = match args.next_if(|next| !next.starts_with("--")) {
                    Some(port) => port.parse().ok()?,
                    None => DEFAULT_PORT,
                };

                options.serve = Some(port);
            }
            name if !name.starts_with("--") => example = name.to_owned(),
            _ => return None,
        }
    }

    options.target = Target::Example(example);

    Some(options)
}

fn web_example(args: &[String]) -> bool {
    let Some(options) = parse_example_web_args(args) else {
        eprintln!("usage: cargo xtask web [EXAMPLE] [--release] [--no-webgl] [--serve [PORT]]");

        return false;
    };

    cargo_elegance::web::run_with(&options)
}

/// `cargo xtask web-perf [EXAMPLE] [flags of tools/web-perf/perf.mjs]`: builds the example for
/// release through `cargo-elegance` and runs `perf.mjs` against the output folder.
fn web_perf(args: &[String]) -> bool {
    let example = args
        .first()
        .filter(|arg| !arg.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| DEFAULT_EXAMPLE.to_owned());
    let flags: Vec<String> = args
        .iter()
        .filter(|arg| **arg != example)
        .cloned()
        .collect();
    let options = BuildOptions {
        package: Some("eleganceui-examples".to_owned()),
        target: Target::Example(example),
        release: true,
        ..BuildOptions::default()
    };
    let folder = match cargo_elegance::web::build(&options) {
        Ok(folder) => folder,
        Err(error) => {
            eprintln!("xtask: {error}");

            return false;
        }
    };

    Command::new("node")
        .arg("tools/web-perf/perf.mjs")
        .arg(&folder)
        .args(&flags)
        .status()
        .is_ok_and(|status| status.success())
}

/// Builds a fresh standalone Elegance app outside this workspace (with `eleganceui` as its only
/// dependency, a custom title, icon, and static assets folder) using `cargo-elegance` with zero
/// target arguments, and checks every artifact of the generated web bundle.
fn web_external(args: &[String]) -> bool {
    let release = match args {
        [] => false,
        [flag] if flag == "--release" => true,
        _ => {
            eprintln!("usage: cargo xtask web-external [--release]");

            return false;
        }
    };

    if !run("cargo", &["build", "-p", "cargo-elegance"]) {
        eprintln!("xtask: building `cargo-elegance` failed");

        return false;
    }

    let workspace = match std::env::current_dir() {
        Ok(dir) => dir,
        Err(error) => {
            eprintln!("xtask: could not determine workspace root: {error}");

            return false;
        }
    };
    let target_dir = match cargo_elegance::web::target_directory(&workspace) {
        Ok(folder) => folder,
        Err(error) => {
            eprintln!("xtask: {error}");

            return false;
        }
    };
    let exe_name = format!("cargo-elegance{}", std::env::consts::EXE_SUFFIX);
    let cli = target_dir.join("debug").join(&exe_name);

    if !cli.is_file() {
        eprintln!("xtask: built binary not found at {}", cli.display());

        return false;
    }

    let temp = std::env::temp_dir().join(format!("elegance-external-web-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp);

    let outcome = run_external_web_check(&workspace, &cli, &temp, release);
    let _ = fs::remove_dir_all(&temp);

    match outcome {
        Ok(()) => {
            println!("xtask: external app web build check passed");

            true
        }
        Err(error) => {
            eprintln!("xtask: external app web build check failed: {error}");

            false
        }
    }
}

fn run_external_web_check(
    workspace: &Path,
    cli: &Path,
    temp: &Path,
    release: bool,
) -> Result<(), String> {
    let elegance_path = workspace
        .join("crates")
        .join("eleganceui")
        .to_string_lossy()
        .replace('\\', "/");
    let cargo_toml = format!(
        r#"[package]
name = "external-counter"
version = "0.1.0"
edition = "2024"

[workspace]

[dependencies]
eleganceui = {{ path = "{elegance_path}" }}

[package.metadata.web]
title = "External Counter"
icon = "branding/icon.svg"
assets = "public"
"#
    );
    let main_rs = r#"use std::process::ExitCode;
use eleganceui::prelude::*;

#[component]
fn Counter() -> impl IntoView {
    let mut count = State::new(0);

    elg! {
        VStack(spacing: 16) {
            Text("{count}").font(.large_title)
            HStack(spacing: 8) {
                Button("-", move || count -= 1)
                Button("+", move || count += 1)
            }
        }
        .padding(24)
    }
}

fn main() -> Result<ExitCode, Error> {
    App::new()
        .window(WindowDesc::new("Counter").size(360, 280), Counter)
        .run()
}
"#;
    let icon_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"></svg>"#;
    let app_asset = "hello from external app";

    fs::create_dir_all(temp.join("src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(temp.join("branding")).map_err(|e| e.to_string())?;
    fs::create_dir_all(temp.join("public")).map_err(|e| e.to_string())?;
    fs::write(temp.join("Cargo.toml"), cargo_toml).map_err(|e| e.to_string())?;
    fs::write(temp.join("src/main.rs"), main_rs).map_err(|e| e.to_string())?;
    fs::write(temp.join("branding/icon.svg"), icon_svg).map_err(|e| e.to_string())?;
    fs::write(temp.join("public/hello.txt"), app_asset).map_err(|e| e.to_string())?;

    let target_dir = temp.join("target");
    let mut command = Command::new(cli);

    // The app's own folder, whatever the settings of cargo on this machine say: it goes with the app.
    command
        .current_dir(temp)
        .env("CARGO_TARGET_DIR", &target_dir)
        .args(["elegance", "web"]);

    if release {
        command.arg("--release");
    }

    let status = command
        .status()
        .map_err(|error| format!("could not run {}: {error}", cli.display()))?;

    if !status.success() {
        return Err(format!("`cargo elegance web` exited with {status}"));
    }

    let out = target_dir.join("web").join("external-counter");
    let html = fs::read_to_string(out.join("index.html"))
        .map_err(|e| format!("missing index.html: {e}"))?;

    for expected in [
        "<title>External Counter</title>",
        r#"<link rel="icon" href="./icon.svg" />"#,
        "./gpu/external-counter.",
        "./webgl/external-counter.",
        "fonts/Inter.",
    ] {
        if !html.contains(expected) {
            return Err(format!("index.html did not contain `{expected}`"));
        }
    }

    for folder in ["gpu", "webgl"] {
        let dir = out.join(folder);
        let names: Vec<String> = fs::read_dir(&dir)
            .map_err(|e| format!("missing {folder}/: {e}"))?
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();

        if !names.iter().any(|n| n.ends_with(".js"))
            || !names.iter().any(|n| n.ends_with("_bg.wasm"))
        {
            return Err(format!(
                "{folder}/ missing .js or _bg.wasm artifacts: {names:?}"
            ));
        }
    }

    for required in [
        "manifest.json",
        "_headers",
        "Caddyfile",
        "icon.svg",
        "hello.txt",
        "assets/phosphor/Phosphor.ttf",
        "assets/fonts/Inter-Extended.ttf",
    ] {
        if !out.join(required).is_file() {
            return Err(format!("missing output file `{required}`"));
        }
    }

    let copied_asset = fs::read_to_string(out.join("hello.txt")).map_err(|e| e.to_string())?;
    let copied_icon = fs::read_to_string(out.join("icon.svg")).map_err(|e| e.to_string())?;

    if copied_asset != app_asset {
        return Err("copied app asset contents did not match".to_owned());
    }

    if copied_icon != icon_svg {
        return Err("copied icon contents did not match".to_owned());
    }

    Ok(())
}

fn main() -> ExitCode {
    let command = std::env::args().nth(1).unwrap_or_default();
    let ok = match command.as_str() {
        "ci" => ci(),
        "patched" => patched(),
        "wasm-check" => wasm_check(),
        "web" => web_example(&std::env::args().skip(2).collect::<Vec<_>>()),
        "web-perf" => web_perf(&std::env::args().skip(2).collect::<Vec<_>>()),
        "web-external" => web_external(&std::env::args().skip(2).collect::<Vec<_>>()),
        "design-tokens" => {
            tokens::design_tokens(std::env::args().nth(2).as_deref() == Some("--check"))
        }
        _ => {
            eprintln!(
                "usage: cargo xtask <ci|patched|wasm-check|web [EXAMPLE] [--release] [--no-webgl] [--serve [PORT]]|web-perf [EXAMPLE] [--webgl] [--cpu N] [--kbps N] [--rtt MS] [--scheme light|dark]|web-external [--release]|design-tokens [--check]>\n\nGPU tests skip when there is no adapter; set ELG_GPU_REQUIRED=1 to make that a failure."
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xtask_web_args_map_to_examples_package() {
        let args = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        let options = parse_example_web_args(&args(&["other", "--release", "--serve", "9000"]))
            .expect("valid options");

        assert_eq!(options.package.as_deref(), Some("eleganceui-examples"));
        assert_eq!(options.target, Target::Example("other".to_owned()));
        assert!(options.release);
        assert!(options.webgl);
        assert_eq!(options.serve, Some(9000));

        assert!(
            !parse_example_web_args(&args(&["--no-webgl"]))
                .unwrap()
                .webgl
        );

        let default_serve = parse_example_web_args(&args(&["--serve"])).unwrap();
        assert_eq!(
            default_serve.target,
            Target::Example(DEFAULT_EXAMPLE.to_owned())
        );
        assert_eq!(default_serve.serve, Some(DEFAULT_PORT));

        assert!(parse_example_web_args(&args(&["--nope"])).is_none());
        assert!(parse_example_web_args(&args(&["--serve", "port"])).is_none());
    }
}
