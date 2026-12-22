//! `cargo xtask web`: an example built for the browser, put in a folder that a host serves (`dist`),
//! and a small server to try it on.
//!
//! Each example is built twice, `gpu` (WebGPU alone) and `webgl` (WebGPU and WebGL); the page that the
//! build writes asks the browser which it can run and loads only that one.

mod dist;
mod metadata;
mod outlines;
mod page;
mod serve;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const TARGET: &str = "wasm32-unknown-unknown";

/// The example that the page loads unless another is named: an ordinary example of `examples/`,
/// which is the same program as on a desktop.
const DEFAULT_EXAMPLE: &str = "counter";

const DEFAULT_PORT: u16 = 8080;

struct Options {
    example: String,
    release: bool,
    /// Whether the page also has a build with WebGL, for the browsers that have no WebGPU.
    webgl: bool,
    serve: Option<u16>,
}

/// `args` are what follows `web`: `[EXAMPLE] [--release] [--no-webgl] [--serve [PORT]]`.
pub fn web(args: &[String]) -> bool {
    let Some(options) = parse(args) else {
        eprintln!("usage: cargo xtask web [EXAMPLE] [--release] [--no-webgl] [--serve [PORT]]");

        return false;
    };

    let folder = match build(&options) {
        Ok(folder) => folder,
        Err(error) => {
            eprintln!("xtask: {error}");

            return false;
        }
    };

    println!("xtask: the page is in {}", folder.display());

    match options.serve {
        Some(port) => serve::serve(&folder, port),
        None => true,
    }
}

/// `cargo xtask web-perf [EXAMPLE] [flags of tools/web-perf/perf.mjs]`: builds the example for release and
/// has `perf.mjs` load it, cold and warm, on a slowed network and CPU. Needs Node and a Chromium.
pub fn perf(args: &[String]) -> bool {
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

    if !web(&[example.clone(), "--release".to_owned()]) {
        return false;
    }

    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| PathBuf::from("target"), Into::into);
    let folder = target.join("web").join(&example);

    Command::new("node")
        .arg("tools/web-perf/perf.mjs")
        .arg(&folder)
        .args(&flags)
        .status()
        .is_ok_and(|status| status.success())
}

fn parse(args: &[String]) -> Option<Options> {
    let mut options = Options {
        example: DEFAULT_EXAMPLE.into(),
        release: false,
        webgl: true,
        serve: None,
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
            name if !name.starts_with("--") => options.example = name.to_owned(),
            _ => return None,
        }
    }

    Some(options)
}

/// Builds the example and writes the folder that a host serves: the builds, the files that the
/// program asks for, the page, the compressed copies, the manifest and the headers. Returns the folder.
fn build(options: &Options) -> Result<PathBuf, String> {
    check_bindgen_version()?;

    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| PathBuf::from("target"), Into::into);
    let work = target.join("web-work").join(&options.example);
    let folder = target.join("web").join(&options.example);

    // What an earlier build left is not what is served.
    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder)
        .map_err(|error| format!("could not create {}: {error}", folder.display()))?;

    // Read once: the features, page metadata, and early fonts of the example from `cargo metadata`.
    let example_meta = metadata::ExampleMeta::load(&options.example)
        .map_err(|error| format!("the example metadata could not be read: {error}"))?;
    let named = example_meta.features();
    let fonts = outlines::outlines().ok_or("could not read bundled font outlines")?;
    let names = outlines::environment(&fonts);

    build_variant(
        options,
        &Variant {
            named: named.as_deref(),
            names: &names,
            webgl: false,
        },
        &target,
        &work.join("gpu"),
    )
    .ok_or("building the WebGPU variant failed")?;
    let gpu = put_build(&folder, "gpu", &options.example, &work.join("gpu"))
        .ok_or("packaging the WebGPU build failed")?;
    let webgl = if options.webgl {
        build_variant(
            options,
            &Variant {
                named: named.as_deref(),
                names: &names,
                webgl: true,
            },
            &target,
            &work.join("webgl"),
        )
        .ok_or("building the WebGL variant failed")?;

        Some(
            put_build(&folder, "webgl", &options.example, &work.join("webgl"))
                .ok_or("packaging the WebGL build failed")?,
        )
    } else {
        None
    };

    copy_icon_fonts(&folder).ok_or("copying icon fonts failed")?;
    copy_extended_fonts(&folder).ok_or("copying extended fonts failed")?;

    outlines::copy(&folder, &fonts).ok_or("copying font outlines failed")?;

    let meta = example_meta
        .meta()
        .map_err(|error| format!("the page metadata could not be read: {error}"))?;

    fs::write(
        folder.join("index.html"),
        page::page(
            &meta,
            &gpu,
            webgl.as_ref(),
            &outlines::early(&fonts, example_meta.early_fonts().as_deref()),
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
            "xtask:   {} {} KB{gzip}{brotli}",
            entry.path,
            entry.bytes / 1024
        );
    }
}

/// Puts the glue and the wasm that `wasm-bindgen` made in `from` into the folder with the hash of
/// their content in their names, and describes them for the page.
fn put_build(folder: &Path, subfolder: &str, example: &str, from: &Path) -> Option<page::Build> {
    let js = dist::put_hashed(
        folder,
        subfolder,
        &from.join(format!("{example}.js")),
        example,
        ".js",
    )?;
    let wasm_file = from.join(format!("{example}_bg.wasm"));
    let wasm = dist::put_hashed(folder, subfolder, &wasm_file, example, "_bg.wasm")?;
    let bytes = fs::metadata(&wasm_file).ok()?.len();

    Some(page::Build { js, wasm, bytes })
}

/// The arguments of cargo that choose the features of a build. An example that names its features has
/// these and no others (the defaults are off); the build with WebGL adds that one.
fn feature_args(named: Option<&[String]>, webgl: bool) -> Vec<String> {
    let mut args = Vec::new();
    let mut features = Vec::new();

    if let Some(names) = named {
        args.push("--no-default-features".to_owned());

        features.extend(names.iter().map(|name| format!("eleganceui/{name}")));
    }

    if webgl {
        features.push("webgl".to_owned());
    }

    if !features.is_empty() {
        args.push("--features".to_owned());
        args.push(features.join(","));
    }

    args
}

/// What one build of the example is made with.
#[derive(Clone, Copy)]
struct Variant<'a> {
    /// The features the example names for its page.
    named: Option<&'a [String]>,
    /// The names of the files of the complete fonts, for the program to fetch.
    names: &'a str,
    /// Whether this is the build with WebGL.
    webgl: bool,
}

/// One build of the example, and the module that `wasm-bindgen` makes of it, in `out`.
fn build_variant(options: &Options, variant: &Variant, target: &Path, out: &Path) -> Option<()> {
    let Variant {
        named,
        names,
        webgl,
    } = *variant;

    // A build for the page is the one tuned for size (`[profile.web]`), not the one for speed.
    let profile = if options.release { "web" } else { "debug" };
    let mut cargo = Command::new("cargo");

    cargo.args(["build", "--target", TARGET, "-p", "eleganceui-examples"]);
    cargo.args(["--example", &options.example]);

    if options.release {
        cargo.args(["--profile", "web"]);
    }

    cargo.args(feature_args(named, webgl));
    cargo.env("ELG_FONT_OUTLINES", names);

    if !cargo.status().is_ok_and(|status| status.success()) {
        eprintln!(
            "xtask: the build for {TARGET} failed; is the target installed (`rustup target add {TARGET}`)?"
        );

        return None;
    }

    let wasm = target
        .join(TARGET)
        .join(profile)
        .join("examples")
        .join(format!("{}.wasm", options.example));
    let mut bindgen = Command::new("wasm-bindgen");

    bindgen.args(["--target", "web", "--out-name", &options.example]);

    // The names of functions are a tenth of the module, and only a backtrace reads them (a panic of
    // a page says where it was and has no backtrace).
    if options.release {
        bindgen.args(["--remove-name-section", "--remove-producers-section"]);
    }

    let bindgen = bindgen.arg("--out-dir").arg(out).arg(&wasm).status();

    if !bindgen.is_ok_and(|status| status.success()) {
        eprintln!("xtask: wasm-bindgen failed on {}", wasm.display());

        return None;
    }

    Some(())
}

/// Where the page looks for the fonts of the built-in icons (`assets/phosphor/` beside it), which are
/// not in the module: they are fetched when the first icon is made.
fn copy_icon_fonts(folder: &Path) -> Option<()> {
    let from = Path::new("crates/elg-ui/assets/phosphor");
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

/// Where the page looks for the extended Inter and JetBrains Mono (`assets/fonts/` beside it): the
/// Greek, Cyrillic and other characters that the bundled Latin fonts lack, fetched when the first
/// text has one.
fn copy_extended_fonts(folder: &Path) -> Option<()> {
    let from = Path::new("crates/elg-ui/assets/fonts/extended");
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
fn check_bindgen_version() -> Result<(), String> {
    let wanted =
        locked_version("wasm-bindgen").ok_or("could not find `wasm-bindgen` in Cargo.lock")?;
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
        "wasm-bindgen {wanted} is needed (Cargo.lock has that version of the library); `cargo install wasm-bindgen-cli --version {wanted} --locked` installs it"
    ))
}

/// The version of the package `name` in `Cargo.lock`.
fn locked_version(name: &str) -> Option<String> {
    let lock = fs::read_to_string("Cargo.lock").ok()?;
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
    fn an_example_that_names_its_features_has_those_and_not_the_defaults() {
        let inspector = ["inspector".to_owned()];

        assert_eq!(
            feature_args(Some(&inspector), false),
            [
                "--no-default-features",
                "--features",
                "eleganceui/inspector"
            ]
        );
        assert_eq!(
            feature_args(Some(&inspector), true),
            [
                "--no-default-features",
                "--features",
                "eleganceui/inspector,webgl"
            ]
        );
        assert_eq!(
            feature_args(Some(&[]), true),
            ["--no-default-features", "--features", "webgl"]
        );
        assert_eq!(feature_args(None, true), ["--features", "webgl"]);
        assert!(feature_args(None, false).is_empty());
    }

    #[test]
    fn the_options_say_the_example_the_profile_and_the_port() {
        let args = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        let options = parse(&args(&["other", "--release", "--serve", "9000"])).unwrap();

        assert_eq!(options.example, "other");
        assert!(options.release);
        assert!(options.webgl, "both builds, unless one is not wanted");
        assert_eq!(options.serve, Some(9000));

        assert!(!parse(&args(&["--no-webgl"])).unwrap().webgl);

        let options = parse(&args(&["--serve"])).unwrap();

        assert_eq!(options.example, DEFAULT_EXAMPLE);
        assert_eq!(options.serve, Some(DEFAULT_PORT));
        assert!(parse(&args(&["--nope"])).is_none());
        assert!(parse(&args(&["--serve", "port"])).is_none());
    }
}
