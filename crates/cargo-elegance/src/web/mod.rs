//! `cargo elegance web`: builds any Elegance application for the browser into a deployable folder
//! (`<target>/web/<name>/`) and optionally serves it locally.
//!
//! Each app is built twice by default, `gpu` (WebGPU alone) and `webgl` (WebGPU and WebGL); the
//! generated `index.html` asks the browser which it can run and loads only that one.

mod dist;
mod metadata;
mod outlines;
mod page;
mod project;
pub mod serve;

pub use project::{Project, ResolvedTarget, Target, check_elegance_version, target_directory};

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const TARGET: &str = "wasm32-unknown-unknown";
pub const DEFAULT_PORT: u16 = 8080;

/// Options for building and optionally serving a web bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildOptions {
    pub package: Option<String>,
    pub target: Target,
    pub manifest_path: Option<PathBuf>,
    pub release: bool,
    /// Whether the page also has a build with WebGL, for browsers without WebGPU.
    pub webgl: bool,
    pub serve: Option<u16>,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            package: None,
            target: Target::Auto,
            manifest_path: None,
            release: false,
            webgl: true,
            serve: None,
        }
    }
}

/// CLI entry point for `cargo elegance web [...]`.
pub fn run(args: &[String]) -> bool {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("cargo-elegance: {message}");
            eprintln!(
                "usage: cargo elegance web [-p PACKAGE] [--bin NAME | --example NAME] [--manifest-path PATH] [--release] [--no-webgl] [--serve [PORT]]"
            );

            return false;
        }
    };

    run_with(&options)
}

/// Builds according to `options`, prints the output directory, and serves it if `--serve` was set.
pub fn run_with(options: &BuildOptions) -> bool {
    let folder = match build(options) {
        Ok(folder) => folder,
        Err(error) => {
            eprintln!("cargo-elegance: {error}");

            return false;
        }
    };

    println!("cargo-elegance: the page is in {}", folder.display());

    match options.serve {
        Some(port) => serve::serve(&folder, port),
        None => true,
    }
}

/// Parses CLI arguments following `web`.
pub fn parse(args: &[String]) -> Result<BuildOptions, String> {
    let mut options = BuildOptions::default();
    let mut args = args.iter().peekable();
    let mut target_set = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-p" | "--package" => {
                let pkg = args
                    .next()
                    .ok_or_else(|| format!("`{arg}` requires a package name"))?;

                options.package = Some(pkg.clone());
            }
            "--bin" => {
                if target_set {
                    return Err("only one of `--bin` or `--example` may be given".to_owned());
                }

                let name = args
                    .next()
                    .ok_or_else(|| "`--bin` requires a binary name".to_owned())?;

                options.target = Target::Bin(name.clone());
                target_set = true;
            }
            "--example" => {
                if target_set {
                    return Err("only one of `--bin` or `--example` may be given".to_owned());
                }

                let name = args
                    .next()
                    .ok_or_else(|| "`--example` requires an example name".to_owned())?;

                options.target = Target::Example(name.clone());
                target_set = true;
            }
            "--manifest-path" => {
                let path = args
                    .next()
                    .ok_or_else(|| "`--manifest-path` requires a path to Cargo.toml".to_owned())?;

                options.manifest_path = Some(PathBuf::from(path));
            }
            "--release" => options.release = true,
            "--no-webgl" => options.webgl = false,
            "--serve" => {
                let port = match args.next_if(|next| !next.starts_with('-')) {
                    Some(port) => port
                        .parse()
                        .map_err(|_| format!("invalid port `{port}` for `--serve`"))?,
                    None => DEFAULT_PORT,
                };

                options.serve = Some(port);
            }
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }

    Ok(options)
}

/// Builds the app and writes the folder that a host serves: the builds, the files that the
/// program asks for, the app's own assets and icon, the page, the compressed copies, the manifest,
/// and the host headers. Returns the output folder.
pub fn build(options: &BuildOptions) -> Result<PathBuf, String> {
    let project = Project::discover(
        options.manifest_path.as_deref(),
        options.package.as_deref(),
        &options.target,
    )?;

    check_elegance_version(crate::VERSION, &project.elg_ui_version)?;
    check_bindgen_version(&project)?;

    let target_name = project.target.name();
    let web_meta = metadata::WebMeta::from_package(project.package_metadata.as_ref(), target_name);
    let named = web_meta.features();
    let fonts = outlines::outlines_from(&project.elg_ui_root).ok_or_else(|| {
        format!(
            "could not read bundled font outlines from {}",
            project.elg_ui_root.display()
        )
    })?;
    let names = outlines::environment(&fonts);

    // Validate page metadata, configured assets folder, and icon before running slow wasm builds.
    let mut meta = web_meta
        .meta(&project.elg_ui_root)
        .map_err(|error| format!("the page metadata could not be read: {error}"))?;
    let assets_from = web_meta
        .assets_dir()
        .map(|dir| project.package_dir.join(dir));

    if let Some(from) = &assets_from
        && !from.is_dir()
    {
        return Err(format!(
            "assets folder `{}` does not exist or is not a directory",
            from.display()
        ));
    }

    if let Some(icon) = meta.icon.as_deref() {
        dist::validate_app_icon(&project.package_dir, assets_from.as_deref(), icon)?;
    }

    let work = project.target_dir.join("web-work").join(target_name);
    let folder = project.target_dir.join("web").join(target_name);

    // What an earlier build left is not what is served.
    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder)
        .map_err(|error| format!("could not create {}: {error}", folder.display()))?;

    build_variant(
        options,
        &project,
        &Variant {
            named: named.as_deref(),
            names: &names,
            webgl: false,
        },
        &work.join("gpu"),
    )?;
    let gpu = put_build(&folder, "gpu", target_name, &work.join("gpu"))
        .ok_or("packaging the WebGPU build failed")?;
    let webgl = if options.webgl {
        build_variant(
            options,
            &project,
            &Variant {
                named: named.as_deref(),
                names: &names,
                webgl: true,
            },
            &work.join("webgl"),
        )?;

        Some(
            put_build(&folder, "webgl", target_name, &work.join("webgl"))
                .ok_or("packaging the WebGL build failed")?,
        )
    } else {
        None
    };

    copy_icon_fonts(&project.elg_ui_root, &folder).ok_or("copying icon fonts failed")?;
    copy_extended_fonts(&project.elg_ui_root, &folder).ok_or("copying extended fonts failed")?;

    outlines::copy(&folder, &fonts).ok_or("copying font outlines failed")?;

    if let Some(from) = &assets_from {
        dist::copy_app_assets(from, &folder)?;
    }

    if let Some(icon) = meta.icon.as_deref() {
        let placed = dist::copy_app_icon(&project.package_dir, &folder, icon)?;

        meta.icon = Some(placed);
    }

    fs::write(
        folder.join("index.html"),
        page::page(
            &meta,
            &gpu,
            webgl.as_ref(),
            &outlines::early(&fonts, web_meta.early_fonts().as_deref()),
        ),
    )
    .map_err(|error| format!("could not write index.html: {error}"))?;

    // The folders whose files have a hash of their content in their names: kept for a year.
    let builds: Vec<&str> = if webgl.is_some() {
        vec!["gpu", "webgl", outlines::FONTS]
    } else {
        vec!["gpu", outlines::FONTS]
    };

    fs::write(folder.join("_headers"), dist::headers(&builds))
        .map_err(|error| format!("could not write _headers: {error}"))?;
    fs::write(folder.join("Caddyfile"), dist::caddyfile(&builds))
        .map_err(|error| format!("could not write Caddyfile: {error}"))?;

    let quality = if options.release {
        dist::BROTLI_RELEASE
    } else {
        dist::BROTLI_DEBUG
    };
    let entries = dist::finish(&folder, quality);

    fs::write(folder.join("manifest.json"), dist::manifest(&entries))
        .map_err(|error| format!("could not write manifest.json: {error}"))?;
    report(&entries);

    Ok(folder)
}

/// What the folder weighs, for the person who built it.
fn report(entries: &[dist::Entry]) {
    for entry in entries
        .iter()
        .filter(|entry| entry.path.ends_with(".wasm") || entry.path.ends_with(".js"))
    {
        let kb = |name: &str, bytes: Option<u64>| {
            bytes.map_or_else(String::new, |bytes| format!(", {} KB {name}", bytes / 1024))
        };
        let gzip = kb("gzipped", entry.gzip_bytes);
        let brotli = kb("brotli", entry.brotli_bytes);

        println!(
            "cargo-elegance:   {} {} KB{gzip}{brotli}",
            entry.path,
            entry.bytes / 1024
        );
    }
}

/// Puts the glue and the wasm that `wasm-bindgen` made in `from` into the folder with the hash of
/// their content in their names, and describes them for the page.
fn put_build(folder: &Path, subfolder: &str, name: &str, from: &Path) -> Option<page::Build> {
    let js = dist::put_hashed(
        folder,
        subfolder,
        &from.join(format!("{name}.js")),
        name,
        ".js",
    )?;
    let wasm_file = from.join(format!("{name}_bg.wasm"));
    let wasm = dist::put_hashed(folder, subfolder, &wasm_file, name, "_bg.wasm")?;
    let bytes = fs::metadata(&wasm_file).ok()?.len();

    Some(page::Build { js, wasm, bytes })
}

/// The arguments of cargo that choose the features of a build. A target that names its features
/// has those and no others (the defaults are off); the WebGL build adds `webgl` (using the
/// package's own `webgl` feature if defined, or `<elegance_dep>/webgl` otherwise).
fn feature_args(
    named: Option<&[String]>,
    webgl: bool,
    package_features: &BTreeSet<String>,
    elegance_dep: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut features = Vec::new();

    if let Some(names) = named {
        args.push("--no-default-features".to_owned());

        for name in names {
            if name.contains('/') || package_features.contains(name) {
                features.push(name.clone());
            } else if let Some(dep) = elegance_dep {
                features.push(format!("{dep}/{name}"));
            } else {
                features.push(name.clone());
            }
        }
    }

    if webgl {
        if package_features.contains("webgl") {
            features.push("webgl".to_owned());
        } else if let Some(dep) = elegance_dep {
            features.push(format!("{dep}/webgl"));
        } else {
            return Err(
                "could not enable WebGL: package has no `webgl` feature and no direct `eleganceui` or `elg-app` dependency (pass `--no-webgl` or add a `webgl` feature)"
                    .to_owned(),
            );
        }
    }

    if !features.is_empty() {
        args.push("--features".to_owned());
        args.push(features.join(","));
    }

    Ok(args)
}

/// Cargo `--config` arguments supplying the 8 MiB wasm stack size and (for `--release`) the size-
/// optimised `web` profile, so external apps do not need to copy either into their own config.
fn cargo_config_args(release: bool) -> Vec<&'static str> {
    let mut args = vec![
        "--config",
        "target.wasm32-unknown-unknown.rustflags=[\"-C\", \"link-arg=-zstack-size=8388608\"]",
    ];

    if release {
        args.extend([
            "--profile",
            "web",
            "--config",
            "profile.web.inherits=\"release\"",
            "--config",
            "profile.web.lto=\"fat\"",
            "--config",
            "profile.web.codegen-units=1",
            "--config",
            "profile.web.opt-level=\"s\"",
            "--config",
            "profile.web.panic=\"abort\"",
        ]);
    }

    args
}

/// What one build of the app is made with.
#[derive(Clone, Copy)]
struct Variant<'a> {
    /// The features the app names for its page.
    named: Option<&'a [String]>,
    /// The names of the files of the complete fonts, for the program to fetch.
    names: &'a str,
    /// Whether this is the build with WebGL.
    webgl: bool,
}

/// One build of the target, and the module that `wasm-bindgen` makes of it, in `out`.
fn build_variant(
    options: &BuildOptions,
    project: &Project,
    variant: &Variant,
    out: &Path,
) -> Result<(), String> {
    let Variant {
        named,
        names,
        webgl,
    } = *variant;
    let label = if webgl { "WebGL" } else { "WebGPU" };
    let profile = if options.release { "web" } else { "debug" };
    let feature_flags = feature_args(
        named,
        webgl,
        &project.package_features,
        project.elegance_dep.as_deref(),
    )?;
    let mut cargo = Command::new("cargo");

    // Run inside the target workspace so Cargo reads that project's `.cargo/config.toml` rather
    // than whichever directory `cargo elegance` was invoked from.
    cargo.current_dir(&project.workspace_root);
    cargo.args(["build", "--target", TARGET]);
    cargo.arg("--manifest-path").arg(&project.manifest_path);
    cargo.args(["-p", &project.package_name]);

    match &project.target {
        ResolvedTarget::Bin(name) => cargo.args(["--bin", name]),
        ResolvedTarget::Example(name) => cargo.args(["--example", name]),
    };

    cargo.args(cargo_config_args(options.release));
    cargo.args(feature_flags);
    cargo.env("ELG_FONT_OUTLINES", names);

    if !cargo.status().is_ok_and(|status| status.success()) {
        return Err(format!(
            "building the {label} variant for {TARGET} failed; is the target installed (`rustup target add {TARGET}`)?"
        ));
    }

    let wasm = built_wasm_path(&project.target_dir, profile, &project.target)?;
    let target_name = project.target.name();
    let mut bindgen = Command::new("wasm-bindgen");

    bindgen.args(["--target", "web", "--out-name", target_name]);

    // The names of functions are a tenth of the module, and only a backtrace reads them.
    if options.release {
        bindgen.args(["--remove-name-section", "--remove-producers-section"]);
    }

    let status = bindgen.arg("--out-dir").arg(out).arg(&wasm).status();

    if !status.is_ok_and(|status| status.success()) {
        return Err(format!("wasm-bindgen failed on {}", wasm.display()));
    }

    Ok(())
}

fn built_wasm_path(
    target_dir: &Path,
    profile: &str,
    target: &ResolvedTarget,
) -> Result<PathBuf, String> {
    let base = target_dir.join(TARGET).join(profile);
    let dir = match target {
        ResolvedTarget::Bin(_) => base,
        ResolvedTarget::Example(_) => base.join("examples"),
    };
    let name = target.name();
    let exact = dir.join(format!("{name}.wasm"));

    if exact.is_file() {
        return Ok(exact);
    }

    let underscored = dir.join(format!("{}.wasm", name.replace('-', "_")));

    if underscored.is_file() {
        return Ok(underscored);
    }

    Err(format!(
        "could not find built wasm artifact at {} (or {})",
        exact.display(),
        underscored.display()
    ))
}

/// Where the page looks for the fonts of the built-in icons (`assets/phosphor/` beside it).
fn copy_icon_fonts(elg_ui_root: &Path, folder: &Path) -> Option<()> {
    let from = elg_ui_root.join("assets").join("phosphor");
    let to = folder.join("assets").join("phosphor");

    fs::create_dir_all(&to).ok()?;

    for entry in fs::read_dir(from).ok()?.flatten() {
        let path = entry.path();

        if path.extension().is_some_and(|extension| extension == "ttf") {
            fs::copy(&path, to.join(path.file_name()?)).ok()?;
        }
    }

    Some(())
}

/// Where the page looks for the extended Inter and JetBrains Mono (`assets/fonts/` beside it).
fn copy_extended_fonts(elg_ui_root: &Path, folder: &Path) -> Option<()> {
    let from = elg_ui_root.join("assets").join("fonts").join("extended");
    let to = folder.join("assets").join("fonts");

    fs::create_dir_all(&to).ok()?;

    for entry in fs::read_dir(from).ok()?.flatten() {
        let path = entry.path();

        if path.extension().is_some_and(|extension| extension == "ttf") {
            fs::copy(&path, to.join(path.file_name()?)).ok()?;
        }
    }

    Some(())
}

/// The tool and the library it makes the module for must be of one version.
fn check_bindgen_version(project: &Project) -> Result<(), String> {
    let wanted = project
        .wasm_bindgen_version
        .clone()
        .or_else(|| locked_version(&project.workspace_root.join("Cargo.lock"), "wasm-bindgen"))
        .ok_or("could not find `wasm-bindgen` in the project's Cargo.lock or dependency graph")?;
    let output = Command::new("wasm-bindgen").arg("--version").output();
    let matched = output.as_ref().ok().is_some_and(|output| {
        output.status.success()
            && String::from_utf8_lossy(&output.stdout)
                .split_whitespace()
                .nth(1)
                == Some(wanted.as_str())
    });

    if matched {
        return Ok(());
    }

    Err(format!(
        "wasm-bindgen {wanted} is needed (the project's Cargo.lock has that version of the library); \
         `cargo install wasm-bindgen-cli --version {wanted} --locked` installs it"
    ))
}

/// The version of the package `name` in `lock_path`.
fn locked_version(lock_path: &Path, name: &str) -> Option<String> {
    let lock = fs::read_to_string(lock_path).ok()?;
    let mut lines = lock.lines();

    while let Some(line) = lines.next() {
        if line == format!("name = \"{name}\"") {
            let version = lines.next()?.strip_prefix("version = \"")?;

            return version.strip_suffix('"').map(str::to_owned);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_args_handle_external_apps_and_local_features() {
        let inspector = ["inspector".to_owned()];
        let empty_features = BTreeSet::new();
        let with_webgl = BTreeSet::from(["webgl".to_owned()]);

        // External app with no local `webgl` feature enables `eleganceui/webgl`.
        assert_eq!(
            feature_args(None, true, &empty_features, Some("eleganceui")).unwrap(),
            ["--features", "eleganceui/webgl"]
        );
        assert!(
            feature_args(None, false, &empty_features, Some("eleganceui"))
                .unwrap()
                .is_empty()
        );

        // Renamed dependency works too.
        assert_eq!(
            feature_args(Some(&inspector), true, &empty_features, Some("elg")).unwrap(),
            [
                "--no-default-features",
                "--features",
                "elg/inspector,elg/webgl"
            ]
        );

        // Package defining its own `webgl` feature (such as `examples/`) uses it.
        assert_eq!(
            feature_args(Some(&inspector), false, &with_webgl, Some("eleganceui")).unwrap(),
            [
                "--no-default-features",
                "--features",
                "eleganceui/inspector"
            ]
        );
        assert_eq!(
            feature_args(Some(&inspector), true, &with_webgl, Some("eleganceui")).unwrap(),
            [
                "--no-default-features",
                "--features",
                "eleganceui/inspector,webgl"
            ]
        );
        assert_eq!(
            feature_args(Some(&[]), true, &with_webgl, Some("eleganceui")).unwrap(),
            ["--no-default-features", "--features", "webgl"]
        );
    }

    #[test]
    fn cli_arguments_parse_package_target_profile_and_serve() {
        let args = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();

        // No arguments: defaults to auto target, debug, both builds, no serve.
        let bare = parse(&[]).unwrap();
        assert_eq!(bare.package, None);
        assert_eq!(bare.target, Target::Auto);
        assert!(!bare.release);
        assert!(bare.webgl);
        assert_eq!(bare.serve, None);

        let full = parse(&args(&[
            "-p",
            "my-app",
            "--bin",
            "desktop",
            "--release",
            "--no-webgl",
            "--serve",
            "9000",
        ]))
        .unwrap();
        assert_eq!(full.package.as_deref(), Some("my-app"));
        assert_eq!(full.target, Target::Bin("desktop".to_owned()));
        assert!(full.release);
        assert!(!full.webgl);
        assert_eq!(full.serve, Some(9000));

        let ex = parse(&args(&["--example", "counter", "--serve"])).unwrap();
        assert_eq!(ex.target, Target::Example("counter".to_owned()));
        assert_eq!(ex.serve, Some(DEFAULT_PORT));

        // Rejects conflicting targets and invalid flags.
        assert!(parse(&args(&["--bin", "a", "--example", "b"])).is_err());
        assert!(parse(&args(&["--nope"])).is_err());
        assert!(parse(&args(&["--serve", "port"])).is_err());
    }
}
