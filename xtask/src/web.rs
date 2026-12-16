//! `cargo xtask web`: an example built for the browser, and a small server to try it on.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

const TARGET: &str = "wasm32-unknown-unknown";

/// The example that the page of `examples/web/` loads, unless another is named: an ordinary example
/// of `examples/`, which is the same program as on a desktop.
const DEFAULT_EXAMPLE: &str = "counter";

const DEFAULT_PORT: u16 = 8080;

/// The most of a request that is read, in bytes: its first line says what is asked.
const MAX_REQUEST_LINE: u64 = 8192;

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

    let Some(folder) = build(&options) else {
        return false;
    };

    println!("xtask: the page is in {}", folder.display());

    match options.serve {
        Some(port) => serve(&folder, port),
        None => true,
    }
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

/// Builds the example, makes the modules of it that a page loads, and puts the page beside them. The
/// folder that has them, which is served as it is.
///
/// There are two builds: `pkg/` draws with the browser's WebGPU alone, and `pkg-webgl/` also has
/// WebGL (about 0.8 MB more to send). The page loads the second only where WebGPU gives no adapter.
fn build(options: &Options) -> Option<PathBuf> {
    check_bindgen_version()?;

    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| PathBuf::from("target"), Into::into);
    let folder = target.join("web").join(&options.example);

    // What an earlier build left is not what is served.
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).ok()?;

    build_variant(options, &target, &folder.join("pkg"), false)?;

    if options.webgl {
        build_variant(options, &target, &folder.join("pkg-webgl"), true)?;
    }

    copy_icon_fonts(&folder)?;
    copy_extended_fonts(&folder)?;

    let page = fs::read_to_string("examples/web/index.html").ok()?;
    let page = page.replace("{{example}}", &options.example);

    fs::write(folder.join("index.html"), page).ok()?;

    Some(folder)
}

/// One build of the example, and the module that `wasm-bindgen` makes of it, in `out`.
fn build_variant(options: &Options, target: &Path, out: &Path, webgl: bool) -> Option<()> {
    // A build for the page is the one tuned for size (`[profile.web]`), not the one for speed.
    let profile = if options.release { "web" } else { "debug" };
    let mut cargo = Command::new("cargo");

    cargo.args(["build", "--target", TARGET, "-p", "elegance-examples"]);
    cargo.args(["--example", &options.example]);

    if options.release {
        cargo.args(["--profile", "web"]);
    }

    if webgl {
        cargo.args(["--features", "webgl"]);
    }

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
fn check_bindgen_version() -> Option<()> {
    let wanted = locked_version("wasm-bindgen")?;
    let output = Command::new("wasm-bindgen").arg("--version").output();
    let said = output
        .as_ref()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned());

    if said.as_deref().is_some_and(|said| said.contains(&wanted)) {
        return Some(());
    }

    eprintln!(
        "xtask: wasm-bindgen {wanted} is needed (Cargo.lock has that version of the library); `cargo install wasm-bindgen-cli --version {wanted} --locked` installs it"
    );

    None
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

/// Serves `folder` on the port, for as long as the task runs. WebGPU is for pages that are on
/// `localhost` or on `https`, which the address is.
fn serve(folder: &Path, port: u16) -> bool {
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("xtask: port {port} cannot be used: {error}");

            return false;
        }
    };

    println!("xtask: serving http://localhost:{port}/ (stop with Ctrl-C)");

    for stream in listener.incoming().flatten() {
        let folder = folder.to_owned();

        thread::spawn(move || {
            let _ = answer(stream, &folder);
        });
    }

    true
}

/// Answers one request for a file of the folder.
fn answer(mut stream: TcpStream, folder: &Path) -> std::io::Result<()> {
    let mut request = String::new();

    // A client that is slow or says nothing holds only its own thread, and not for long; the request
    // line is limited.
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    BufReader::new(stream.try_clone()?.take(MAX_REQUEST_LINE)).read_line(&mut request)?;

    let target = request.split_whitespace().nth(1).unwrap_or("/");
    let path = target.split(['?', '#']).next().unwrap_or("/");

    let Some(file) = file_for(folder, path) else {
        return respond(&mut stream, "404 Not Found", "text/plain", b"not found");
    };

    match fs::read(&file) {
        Ok(bytes) => respond(&mut stream, "200 OK", content_type(&file), &bytes),
        Err(_) => respond(&mut stream, "404 Not Found", "text/plain", b"not found"),
    }
}

/// The file that `path` asks for, which is inside `folder`: a path that goes out of it is none.
fn file_for(folder: &Path, path: &str) -> Option<PathBuf> {
    let relative = path.trim_start_matches('/');
    let relative = if relative.is_empty() {
        "index.html"
    } else {
        relative
    };
    let mut file = folder.to_owned();

    for part in relative.split('/') {
        // A colon is a drive on Windows, and a path that has one is not inside the folder.
        if part.is_empty() || part == "." || part == ".." || part.contains(['\\', ':']) {
            return None;
        }

        file.push(part);
    }

    Some(file)
}

fn content_type(file: &Path) -> &'static str {
    match file.extension().and_then(|extension| extension.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    // Not kept: what is served is what the last build made.
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_that_goes_out_of_the_folder_is_not_served() {
        let folder = Path::new("/srv/page");

        assert_eq!(file_for(folder, "/"), Some(folder.join("index.html")));
        assert_eq!(
            file_for(folder, "/pkg/a.wasm"),
            Some(folder.join("pkg").join("a.wasm"))
        );
        assert_eq!(file_for(folder, "/../secret"), None);
        assert_eq!(file_for(folder, "/pkg/../../secret"), None);
        // An absolute path is read as one inside the folder, which is not where the system has it.
        assert_eq!(
            file_for(folder, "//etc/passwd"),
            Some(folder.join("etc").join("passwd"))
        );
        assert_eq!(file_for(folder, "/a\\b"), None);
        // A drive of Windows: a part with a colon is no name of a file.
        assert_eq!(file_for(folder, "/C:/Windows/win.ini"), None);
        assert_eq!(file_for(folder, "/pkg/C:"), None);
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
