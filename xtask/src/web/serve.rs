//! The server of `cargo xtask web --serve`: files of the folder, on `localhost`.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

/// The most of a request that is read, in bytes: its first line says what is asked.
const MAX_REQUEST_LINE: u64 = 8192;

/// Serves `folder` on the port, for as long as the task runs. WebGPU is for pages that are on
/// `localhost` or on `https`, which the address is.
pub fn serve(folder: &Path, port: u16) -> bool {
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
}
