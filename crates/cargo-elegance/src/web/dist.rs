//! What `cargo elegance web` puts in the folder that a host serves (`dist`): the builds with a
//! hash of their content in their names, app static files and icon, a brotli and a gzipped copy of
//! each file, a manifest, the headers a host should send (`_headers`, in the format of Netlify and
//! Cloudflare Pages), and a Caddy configuration with the same.

use crate::sha256::sha256_hex;
use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

/// One cache-control rule for the web dist output, shared across `cache_control`, `_headers`, and
/// `Caddyfile` so every host format stays in sync.
struct CacheRule {
    /// Directory prefixes (without leading `/`, with trailing `/`) matching this policy.
    prefixes: &'static [&'static str],
    header: &'static str,
}

const HASHED_HEADER: &str = "public, max-age=31536000, immutable";
const ASSETS_HEADER: &str = "public, max-age=86400";
const PAGE_HEADER: &str = "no-cache";

const CACHE_RULES: &[CacheRule] = &[
    CacheRule {
        prefixes: &["gpu/", "webgl/", "fonts/"],
        header: HASHED_HEADER,
    },
    CacheRule {
        prefixes: &["assets/"],
        header: ASSETS_HEADER,
    },
];

/// Top-level files and directories owned by Elegance's generated output that app static files may
/// not overwrite.
const RESERVED_FILES: &[&str] = &["index.html", "manifest.json", "_headers", "Caddyfile"];
const RESERVED_PREFIXES: &[&str] = &["gpu", "webgl", "fonts"];

/// A file of the folder.
pub struct Entry {
    /// From the folder, with `/`.
    pub path: String,
    pub bytes: u64,
    pub gzip_bytes: Option<u64>,
    pub brotli_bytes: Option<u64>,
}

/// The `Cache-Control` of a file, by its path from the folder: the hashed builds are kept for a
/// year, the files that the program asks for by their plain names for a day, and the page and the
/// rest are revalidated.
pub fn cache_control(path: &str) -> &'static str {
    let path = path.trim_start_matches('/');

    CACHE_RULES
        .iter()
        .find(|rule| rule.prefixes.iter().any(|prefix| path.starts_with(prefix)))
        .map_or(PAGE_HEADER, |rule| rule.header)
}

/// A file with a hash of its content in its name: the name is the stem, the hash and the rest.
pub fn hashed_name(stem: &str, rest: &str, content: &[u8]) -> String {
    format!("{stem}.{}{rest}", &sha256_hex(content)[..10])
}

/// Copies `from` to `folder/subfolder/<stem>.<hash><rest>` and gives the path from the folder.
pub fn put_hashed(
    folder: &Path,
    subfolder: &str,
    from: &Path,
    stem: &str,
    rest: &str,
) -> Option<String> {
    let content = fs::read(from).ok()?;
    let name = hashed_name(stem, rest, &content);
    let target = folder.join(subfolder);

    fs::create_dir_all(&target).ok()?;
    fs::write(target.join(&name), content).ok()?;

    Some(format!("{subfolder}/{name}"))
}

/// Recursively copies the app's own static files folder (`from`) into the output folder (`to`),
/// rejecting collisions with files and folders owned by the Elegance web build.
pub fn copy_app_assets(from: &Path, to: &Path) -> Result<(), String> {
    if !from.is_dir() {
        return Err(format!(
            "assets folder `{}` does not exist or is not a directory",
            from.display()
        ));
    }

    copy_dir_recursive(from, from, to)
}

fn copy_dir_recursive(root: &Path, current: &Path, output: &Path) -> Result<(), String> {
    let entries = fs::read_dir(current)
        .map_err(|error| format!("could not read {}: {error}", current.display()))?;

    for entry in entries {
        let entry = entry
            .map_err(|error| format!("could not read entry in {}: {error}", current.display()))?;
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map_err(|error| format!("invalid path {}: {error}", path.display()))?;
        let rel_posix = relative.to_string_lossy().replace('\\', "/");

        if is_reserved_path(&rel_posix) {
            return Err(format!(
                "app asset `{rel_posix}` conflicts with a path reserved by Elegance"
            ));
        }

        let target = output.join(relative);

        if path.is_dir() {
            fs::create_dir_all(&target)
                .map_err(|error| format!("could not create {}: {error}", target.display()))?;
            copy_dir_recursive(root, &path, output)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
            }

            fs::copy(&path, &target).map_err(|error| {
                format!(
                    "could not copy {} to {}: {error}",
                    path.display(),
                    target.display()
                )
            })?;
        }
    }

    Ok(())
}

fn is_reserved_path(rel_posix: &str) -> bool {
    let mut parts = rel_posix.split('/');
    let Some(first) = parts.next() else {
        return false;
    };
    let second = parts.next();

    if second.is_none()
        && RESERVED_FILES
            .iter()
            .any(|reserved| reserved.eq_ignore_ascii_case(first))
    {
        return true;
    }

    if RESERVED_PREFIXES
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(first))
    {
        return true;
    }

    first.eq_ignore_ascii_case("assets")
        && second.is_some_and(|sub| {
            sub.eq_ignore_ascii_case("phosphor") || sub.eq_ignore_ascii_case("fonts")
        })
}

/// Validates that `icon` can be found either inside `assets_dir` (if configured) or inside
/// `package_dir`, so typos fail before compiling wasm.
pub fn validate_app_icon(
    package_dir: &Path,
    assets_dir: Option<&Path>,
    icon: &str,
) -> Result<(), String> {
    let trimmed = icon.trim().trim_start_matches("./").trim_start_matches('/');

    if trimmed.is_empty() {
        return Err("`icon` must not be empty".to_owned());
    }

    if let Some(assets) = assets_dir
        && is_safe_relative(trimmed)
        && assets.join(trimmed).is_file()
    {
        return Ok(());
    }

    let source = package_dir.join(icon);

    if !source.is_file() {
        return Err(format!(
            "icon `{icon}` was not found at {} or inside the configured `assets` folder",
            source.display()
        ));
    }

    let file_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("icon `{icon}` has an invalid file name"))?;

    if is_reserved_path(file_name) {
        return Err(format!(
            "icon file name `{file_name}` conflicts with a path reserved by Elegance"
        ));
    }

    Ok(())
}

/// Resolves and copies the page's configured `icon` into `output_dir`, returning the path relative
/// to `index.html`.
///
/// If the icon already exists inside `output_dir` (for example, copied via the app's `assets`
/// folder), it is referenced in place. Otherwise it is resolved relative to `package_dir` and
/// copied to the root of `output_dir` under its file name.
pub fn copy_app_icon(package_dir: &Path, output_dir: &Path, icon: &str) -> Result<String, String> {
    let trimmed = icon.trim().trim_start_matches("./").trim_start_matches('/');

    if trimmed.is_empty() {
        return Err("`icon` must not be empty".to_owned());
    }

    // Already placed inside the output folder (e.g. from the app's static `assets` directory).
    if is_safe_relative(trimmed) && output_dir.join(trimmed).is_file() {
        return Ok(trimmed.to_owned());
    }

    let source = package_dir.join(icon);

    if !source.is_file() {
        return Err(format!(
            "icon `{icon}` was not found at {} or inside the output folder",
            source.display()
        ));
    }

    let file_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("icon `{icon}` has an invalid file name"))?;

    if is_reserved_path(file_name) {
        return Err(format!(
            "icon file name `{file_name}` conflicts with a path reserved by Elegance"
        ));
    }

    let destination = output_dir.join(file_name);

    if destination.exists() {
        return Err(format!(
            "icon `{icon}` cannot be copied to `{file_name}` because an app asset with that name already exists"
        ));
    }

    fs::copy(&source, &destination).map_err(|error| {
        format!(
            "could not copy icon {} to {}: {error}",
            source.display(),
            destination.display()
        )
    })?;

    Ok(file_name.to_owned())
}

fn is_safe_relative(path: &str) -> bool {
    let p = Path::new(path);

    !p.as_os_str().is_empty()
        && p.components()
            .all(|component| matches!(component, Component::Normal(_)))
}

/// The quality of the brotli copies of a release build, the highest there is; a build for debugging
/// takes a quality that is quick, because its modules are tens of megabytes.
pub const BROTLI_RELEASE: u8 = 11;
pub const BROTLI_DEBUG: u8 = 4;

/// Writes a brotli copy (`file.br`, at `brotli_quality`) and a gzipped copy (`file.gz`) of each
/// file of the folder that is worth it, with the `brotli` and `gzip` programs of the system, and
/// lists what is in the folder. Without a program the folder has no copies of that kind, and says
/// so.
pub fn finish(folder: &Path, brotli_quality: u8) -> Vec<Entry> {
    let mut files = Vec::new();

    list(folder, folder, &mut files);
    files.sort();

    let gzip = has_program("gzip", "--version");
    let brotli = has_program("brotli", "--version");

    if !gzip {
        eprintln!("cargo-elegance: no `gzip` program, so the files have no gzipped copy");
    }

    if !brotli {
        eprintln!("cargo-elegance: no `brotli` program, so the files have no brotli copy");
    }

    let quality = format!("--quality={brotli_quality}");

    files
        .into_iter()
        .filter(|path| !path.ends_with(".gz") && !path.ends_with(".br"))
        .map(|path| {
            let full = folder.join(&path);
            let bytes = fs::metadata(&full).map_or(0, |m| m.len());
            let worth = compressible(&path);
            let gzip_bytes = (gzip && worth)
                .then(|| compressed_copy(&full, "gzip", &["-9", "-n", "-c"], "gz"))
                .flatten();
            let brotli_bytes = (brotli && worth)
                .then(|| compressed_copy(&full, "brotli", &[quality.as_str(), "-c"], "br"))
                .flatten();

            Entry {
                path,
                bytes,
                gzip_bytes,
                brotli_bytes,
            }
        })
        .collect()
}

fn has_program(program: &str, probe: &str) -> bool {
    Command::new(program).arg(probe).output().is_ok()
}

/// Whether a file gets compressed copies: text, code, wasm and fonts do.
fn compressible(path: &str) -> bool {
    [".html", ".js", ".wasm", ".json", ".ttf", ".svg", ".css"]
        .iter()
        .any(|extension| path.ends_with(extension))
}

/// `file.<suffix>` next to `file`, made by `program` (which writes the copy to its output), and
/// its size.
fn compressed_copy(file: &Path, program: &str, args: &[&str], suffix: &str) -> Option<u64> {
    let copy = PathBuf::from(format!("{}.{suffix}", file.display()));
    let output = Command::new(program).args(args).arg(file).output().ok()?;

    if !output.status.success() {
        eprintln!(
            "cargo-elegance: `{program}` could not compress {}: {}",
            file.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );

        return None;
    }

    fs::write(&copy, &output.stdout).ok()?;

    Some(output.stdout.len() as u64)
}

fn list(root: &Path, folder: &Path, files: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();

        if path.is_dir() {
            list(root, &path, files);
        } else if let Ok(relative) = path.strip_prefix(root) {
            files.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// `manifest.json`: every file with its size and the sizes of its gzipped and brotli copies.
pub fn manifest(entries: &[Entry]) -> String {
    let mut text = String::from("{\n  \"files\": [\n");

    for (index, entry) in entries.iter().enumerate() {
        let size = |bytes: Option<u64>| bytes.map_or_else(|| "null".to_owned(), |b| b.to_string());
        let (gzip, brotli) = (size(entry.gzip_bytes), size(entry.brotli_bytes));
        let comma = if index + 1 < entries.len() { "," } else { "" };

        let _ = writeln!(
            text,
            "    {{ \"path\": {}, \"bytes\": {}, \"gzip_bytes\": {gzip}, \"brotli_bytes\": {brotli} }}{comma}",
            json_string(&entry.path),
            entry.bytes
        );
    }

    text.push_str("  ]\n}\n");

    text
}

fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);

    out.push('"');

    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            other => out.push(other),
        }
    }

    out.push('"');

    out
}

/// `_headers`: what a host should send. The page is revalidated each time, the hashed builds are
/// kept for a year, the files that the program asks for by their plain names for a day.
pub fn headers(builds: &[&str]) -> String {
    let mut text =
        format!("/\n  Cache-Control: {PAGE_HEADER}\n/index.html\n  Cache-Control: {PAGE_HEADER}\n");

    for build in builds {
        let _ = write!(text, "/{build}/*\n  Cache-Control: {HASHED_HEADER}\n");
    }

    let _ = write!(
        text,
        "/assets/*\n  Cache-Control: {ASSETS_HEADER}\n/*.wasm\n  Content-Type: application/wasm\n"
    );

    text
}

/// A Caddy configuration with the same headers, with the compressed copies served as they are and
/// the rest compressed.
pub fn caddyfile(builds: &[&str]) -> String {
    let hashed = builds
        .iter()
        .map(|build| format!("/{build}/*"))
        .collect::<Vec<_>>()
        .join(" ");

    format!(
        "# Serves this folder with the headers of `_headers`, HTTP/2 and HTTP/3, SPA fallback for\n\
         # client-side routes, and automatic TLS where the address is a domain:\n\
         # `caddy run --config Caddyfile`, or `caddy file-server --listen :8080`.\n\
         {{$SITE_ADDRESS::8080}} {{\n\
         \troot * .\n\
         \tencode zstd gzip\n\
         \t@hashed path {hashed}\n\
         \theader @hashed Cache-Control \"{HASHED_HEADER}\"\n\
         \t@assets path /assets/*\n\
         \theader @assets Cache-Control \"{ASSETS_HEADER}\"\n\
         \t@page path / /index.html\n\
         \theader @page Cache-Control \"{PAGE_HEADER}\"\n\
         \t@spa {{\n\
         \t\tnot path {hashed} /assets/*\n\
         \t\tnot file\n\
         \t}}\n\
         \trewrite @spa /index.html\n\
         \tfile_server {{\n\
         \t\tprecompressed br gzip\n\
         \t}}\n\
         }}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_the_hash_of_the_content_and_changes_with_it() {
        let a = hashed_name("app", "_bg.wasm", b"one");
        let b = hashed_name("app", "_bg.wasm", b"two");

        assert!(a.starts_with("app.") && a.ends_with("_bg.wasm"));
        assert_eq!(a.len(), "app.".len() + 10 + "_bg.wasm".len());
        assert_ne!(a, b);
        assert_eq!(a, hashed_name("app", "_bg.wasm", b"one"));
    }

    #[test]
    fn the_headers_keep_the_hashed_builds_for_a_year_and_the_page_not_at_all() {
        let text = headers(&["gpu", "webgl", "fonts"]);

        assert!(text.contains("/index.html\n  Cache-Control: no-cache"));
        assert!(text.contains("/gpu/*\n  Cache-Control: public, max-age=31536000, immutable"));
        assert!(text.contains("/webgl/*\n  Cache-Control: public, max-age=31536000, immutable"));
        assert!(text.contains("/*.wasm\n  Content-Type: application/wasm"));
        assert!(text.contains("/fonts/*\n  Cache-Control: public, max-age=31536000, immutable"));
    }

    #[test]
    fn app_assets_and_icon_are_copied_and_reserved_paths_are_rejected() {
        let root = std::env::temp_dir().join(format!("elg-app-assets-{}", std::process::id()));
        let pkg = root.join("pkg");
        let static_dir = pkg.join("public");
        let out = root.join("out");

        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(static_dir.join("images")).unwrap();
        fs::create_dir_all(pkg.join("branding")).unwrap();
        fs::create_dir_all(&out).unwrap();

        fs::write(static_dir.join("images/logo.png"), b"pngdata").unwrap();
        fs::write(static_dir.join("in-public.ico"), b"ico").unwrap();
        fs::write(pkg.join("branding/app.svg"), b"<svg/>").unwrap();

        copy_app_assets(&static_dir, &out).unwrap();
        assert_eq!(fs::read(out.join("images/logo.png")).unwrap(), b"pngdata");

        // Icon already copied via assets is kept in place.
        assert_eq!(
            copy_app_icon(&pkg, &out, "in-public.ico").unwrap(),
            "in-public.ico"
        );

        // Icon outside assets is copied from the package directory.
        assert_eq!(
            copy_app_icon(&pkg, &out, "branding/app.svg").unwrap(),
            "app.svg"
        );
        assert_eq!(fs::read(out.join("app.svg")).unwrap(), b"<svg/>");

        // Copying another icon with the same file name as an existing app asset fails instead of overwriting.
        fs::write(pkg.join("branding/in-public.ico"), b"other").unwrap();
        assert!(copy_app_icon(&pkg, &out, "branding/in-public.ico").is_err());

        // Missing icon fails clearly.
        assert!(copy_app_icon(&pkg, &out, "missing.png").is_err());

        // Reserved Elegance files (case-insensitively) cannot be overwritten by app assets.
        assert!(is_reserved_path("Index.html"));
        assert!(is_reserved_path("GPU/x.png"));
        assert!(is_reserved_path("Assets/Fonts/custom.ttf"));
        fs::write(static_dir.join("index.html"), b"override").unwrap();
        assert!(copy_app_assets(&static_dir, &out).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_escapes_special_characters_in_paths() {
        let text = manifest(&[Entry {
            path: "app\"quote\\slash.txt".into(),
            bytes: 4,
            gzip_bytes: None,
            brotli_bytes: None,
        }]);

        assert!(crate::json::parse(&text).is_ok(), "{text}");
    }

    #[test]
    fn a_folder_gets_a_brotli_and_a_gzipped_copy_of_what_is_worth_it_and_a_second_run_does_not_list_them()
     {
        if !has_program("gzip", "--version") || !has_program("brotli", "--version") {
            return;
        }

        let folder = std::env::temp_dir().join(format!("elg-dist-{}", std::process::id()));
        let page = "<html>".repeat(500);

        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("index.html"), &page).unwrap();
        fs::write(folder.join("photo.png"), &page).unwrap();

        let entries = finish(&folder, BROTLI_DEBUG);
        let page_entry = entries.iter().find(|e| e.path == "index.html").unwrap();

        assert!(folder.join("index.html.br").is_file());
        assert!(folder.join("index.html.gz").is_file());
        assert!(page_entry.brotli_bytes.unwrap() < page_entry.bytes);
        assert!(page_entry.gzip_bytes.unwrap() < page_entry.bytes);
        assert!(
            !folder.join("photo.png.br").exists(),
            "a png is not worth it"
        );

        let again = finish(&folder, BROTLI_DEBUG);

        assert_eq!(
            again.len(),
            entries.len(),
            "the copies are not files of their own"
        );

        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_caddyfile_serves_the_brotli_copies_before_the_gzipped_ones() {
        let text = caddyfile(&["gpu", "fonts"]);

        assert!(text.contains("precompressed br gzip"));
        assert!(text.contains("@hashed path /gpu/*"));
        assert!(text.contains("rewrite @spa /index.html"));
    }

    #[test]
    fn the_cache_control_of_a_path_is_the_one_of_the_headers_file() {
        assert_eq!(cache_control("index.html"), "no-cache");
        assert_eq!(cache_control("/"), "no-cache");
        assert_eq!(
            cache_control("gpu/app.0123456789.js"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(
            cache_control("/webgl/x.wasm"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(cache_control("assets/fonts/a.ttf"), "public, max-age=86400");
        assert_eq!(
            cache_control("assets/fonts/Inter-Extended.ttf"),
            "public, max-age=86400"
        );
        assert_eq!(
            cache_control("fonts/Inter.0123abcdef.ttf"),
            "public, max-age=31536000, immutable"
        );
    }

    #[test]
    fn the_manifest_lists_each_file_once_with_its_sizes() {
        let text = manifest(&[
            Entry {
                path: "index.html".into(),
                bytes: 10,
                gzip_bytes: Some(8),
                brotli_bytes: Some(7),
            },
            Entry {
                path: "gpu/a.wasm".into(),
                bytes: 100,
                gzip_bytes: None,
                brotli_bytes: None,
            },
        ]);

        assert!(text.contains(
            "\"path\": \"index.html\", \"bytes\": 10, \"gzip_bytes\": 8, \"brotli_bytes\": 7 },"
        ));
        assert!(
            text.contains(
                "\"path\": \"gpu/a.wasm\", \"bytes\": 100, \"gzip_bytes\": null, \"brotli_bytes\": null }\n"
            )
        );
    }
}
