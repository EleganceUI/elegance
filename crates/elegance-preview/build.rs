//! The app finds the library of the framework that is next to it, as `cargo run` makes it find it
//! with the path for libraries, when it is run on its own.

fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let origin = match os.as_str() {
        "linux" => "$ORIGIN",
        "macos" => "@loader_path",
        _ => return,
    };

    // The binary is in `target/<profile>`, and a test is in its `deps`.
    for folder in ["", "/.."] {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{origin}{folder}");
    }
}
