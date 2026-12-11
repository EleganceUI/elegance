//! Works out the number that says which build of Elegance, by which compiler, a piece of code is: a
//! module and the app that loads it must have the same, as Rust has no stable interface between
//! two builds.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const PRIME: u64 = 0x0100_0000_01b3;

fn feed(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(PRIME);
    }

    // Between two things, so that where one ends and the next begins is part of what is hashed.
    *hash ^= 0xff;
    *hash = hash.wrapping_mul(PRIME);
}

/// The sources of the crates beside this one, when it is built from a checkout: the names of the
/// symbols of a build do not change when the body of a type does, so a module built against other
/// sources could bind to a dylib that was built from these.
fn sources(root: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();

        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

fn main() {
    let mut hash = OFFSET;
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());

    if let Ok(output) = Command::new(rustc).arg("-vV").output() {
        feed(&mut hash, &output.stdout);
    }

    for name in [
        "TARGET",
        "PROFILE",
        "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_PKG_VERSION",
    ] {
        feed(
            &mut hash,
            std::env::var(name).unwrap_or_default().as_bytes(),
        );
    }

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("a manifest folder"));
    let mut files = Vec::new();

    if let Some(crates) = manifest.parent() {
        for entry in std::fs::read_dir(crates).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();

            // The framework's own crates, and not the tests and examples of the apps beside them.
            if name.starts_with("elg-") {
                sources(&entry.path().join("src"), &mut files);
            }
        }
    }

    files.sort();

    for file in &files {
        println!("cargo:rerun-if-changed={}", file.display());

        feed(&mut hash, file.to_string_lossy().as_bytes());
        feed(&mut hash, &std::fs::read(file).unwrap_or_default());
    }

    println!("cargo:rerun-if-env-changed=RUSTC");

    let mut text = String::new();

    write!(text, "0x{hash:016x}_u64").expect("a string");

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("an output folder"));

    std::fs::write(out.join("build_id.rs"), text).expect("the build id is written");
}
