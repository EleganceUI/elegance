//! The server of `cargo xtask web --serve`: the files of the folder, on `localhost`, with what a host
//! sends (compressed copies, cache headers, tags), so that what is tried here is what is deployed.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// The most of a request that is read, in bytes: the request line and the headers.
const MAX_REQUEST: u64 = 16_384;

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

/// What a request says that the answer depends on.
struct Request {
    method: String,
    path: String,
    accept: String,
    accept_encoding: String,
    if_none_match: Option<String>,
}

/// Reads the request line and the headers, up to a limit, with a time limit.
fn read_request(stream: &TcpStream) -> std::io::Result<Request> {
    // A client that is slow or says nothing holds only its own thread, and not for long; what is read
    // is limited.
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;

    let mut reader = BufReader::new(stream.try_clone()?.take(MAX_REQUEST));
    let mut line = String::new();

    reader.read_line(&mut line)?;

    let mut words = line.split_whitespace();
    let method = words.next().unwrap_or("GET").to_owned();
    let target = words.next().unwrap_or("/");
    let path = target.split(['?', '#']).next().unwrap_or("/").to_owned();
    let mut request = Request {
        method,
        path,
        accept: String::new(),
        accept_encoding: String::new(),
        if_none_match: None,
    };

    loop {
        let mut header = String::new();

        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            return Ok(request);
        }

        if let Some((name, value)) = header.split_once(':') {
            let value = value.trim().to_owned();

            match name.trim().to_ascii_lowercase().as_str() {
                "accept" => request.accept = value,
                "accept-encoding" => request.accept_encoding = value,
                "if-none-match" => request.if_none_match = Some(value),
                _ => {}
            }
        }
    }
}

/// How a file is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Brotli,
    Gzip,
    Plain,
}

impl Encoding {
    /// The compressed copy that the client takes, when there is one: brotli before gzip.
    fn negotiate(accept: &str, has_brotli: bool, has_gzip: bool) -> Self {
        let takes = |name: &str| {
            accept
                .split(',')
                .map(|part| part.split(';').next().unwrap_or("").trim())
                .any(|word| word.eq_ignore_ascii_case(name))
        };

        if has_brotli && takes("br") {
            Self::Brotli
        } else if has_gzip && takes("gzip") {
            Self::Gzip
        } else {
            Self::Plain
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::Brotli => ".br",
            Self::Gzip => ".gz",
            Self::Plain => "",
        }
    }

    fn header(self) -> Option<&'static str> {
        match self {
            Self::Brotli => Some("br"),
            Self::Gzip => Some("gzip"),
            Self::Plain => None,
        }
    }
}

/// A copy of `file` with `suffix` added to its name.
fn with_suffix(file: &Path, suffix: &str) -> PathBuf {
    PathBuf::from(format!("{}{suffix}", file.display()))
}

/// Answers one request for a file of the folder, as a host would: the compressed copy that the
/// client takes, the cache headers of `dist`, a tag that makes a second request a 304.
fn answer(mut stream: TcpStream, folder: &Path) -> std::io::Result<()> {
    let result = answer_request(&mut stream, folder);

    close(&stream);

    result
}

/// How long, and how much, a connection that is being closed is read for what the client still sends.
const LINGER: Duration = Duration::from_secs(1);
const LINGER_LIMIT: usize = 4 * 1024 * 1024;

/// Ends a connection that has been answered, as a web server does (nginx calls it a lingering close): the sending
/// side is shut, so the client sees the end of the answer, and what the client goes on sending is read for a
/// moment. A socket that is closed with bytes in it that nobody read resets the connection, and a reset takes
/// away an answer that the client has not read yet. A browser sends more on a connection that it was told to
/// close (a request that it made before the answer came).
fn close(stream: &TcpStream) {
    let _ = stream.shutdown(Shutdown::Write);

    let end = Instant::now() + LINGER;
    let mut reader = stream;
    let mut sink = [0u8; 8192];
    let mut read = 0;

    while read < LINGER_LIMIT {
        let Some(left) = end.checked_duration_since(Instant::now()) else {
            break;
        };

        if stream.set_read_timeout(Some(left)).is_err() {
            break;
        }

        match reader.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(bytes) => read += bytes,
        }
    }
}

/// Reads the request and writes the answer to it.
fn answer_request(stream: &mut TcpStream, folder: &Path) -> std::io::Result<()> {
    let request = read_request(stream)?;
    let head_only = request.method.eq_ignore_ascii_case("HEAD");

    if !head_only && !request.method.eq_ignore_ascii_case("GET") {
        return respond(stream, "405 Method Not Allowed", &[], &[], false);
    }

    let Some(mut file) = file_for(folder, &request.path) else {
        return respond(stream, "404 Not Found", &[], b"not found", head_only);
    };

    // SPA fallback: client-side route paths fall back to `index.html` while missing static assets 404.
    if !file.is_file() && is_spa_route(&request.path, &request.accept) {
        file = folder.join("index.html");
    }

    let encoding = Encoding::negotiate(
        &request.accept_encoding,
        with_suffix(&file, ".br").is_file(),
        with_suffix(&file, ".gz").is_file(),
    );
    let served = with_suffix(&file, encoding.suffix());
    let Ok(metadata) = fs::metadata(&served) else {
        return respond(stream, "404 Not Found", &[], b"not found", head_only);
    };
    let tag = etag(&metadata);
    let relative = served.strip_prefix(folder).map_or_else(
        |_| request.path.clone(),
        |p| p.to_string_lossy().replace('\\', "/"),
    );
    let relative = relative
        .trim_end_matches(".br")
        .trim_end_matches(".gz")
        .to_owned();
    let mut headers = vec![
        ("Content-Type", content_type(&file).to_owned()),
        (
            "Cache-Control",
            super::dist::cache_control(&relative).to_owned(),
        ),
        ("ETag", tag.clone()),
        ("Vary", "Accept-Encoding".to_owned()),
    ];

    if let Some(name) = encoding.header() {
        headers.push(("Content-Encoding", name.to_owned()));
    }

    if request.if_none_match.as_deref() == Some(tag.as_str()) {
        return respond(stream, "304 Not Modified", &headers, &[], true);
    }

    match fs::read(&served) {
        Ok(bytes) => respond(stream, "200 OK", &headers, &bytes, head_only),
        Err(_) => respond(stream, "404 Not Found", &[], b"not found", head_only),
    }
}

/// A tag for the file as it is now: its size and the time it was changed.
fn etag(metadata: &fs::Metadata) -> String {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs());

    format!("\"{:x}-{modified:x}\"", metadata.len())
}

/// Whether a missing request path should fall back to `index.html` for client-side routing.
/// Paths inside the static asset folders (`/gpu/`, `/webgl/`, `/fonts/`, `/assets/`) always 404
/// when missing (matching the generated `Caddyfile`). Elsewhere, a browser navigation requesting
/// `text/html` falls back even if the final segment contains a dot (such as `/files/router.rs`);
/// non-HTML requests fall back only when the final segment has no dot.
fn is_spa_route(path: &str, accept: &str) -> bool {
    let first = path.trim_start_matches('/').split('/').next().unwrap_or("");
    if matches!(first, "gpu" | "webgl" | "fonts" | "assets") {
        return false;
    }

    let accepts_html = accept
        .split(',')
        .map(|part| part.split(';').next().unwrap_or("").trim())
        .any(|mime| mime.eq_ignore_ascii_case("text/html"));
    if accepts_html {
        return true;
    }

    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");

    !last.contains('.')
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
        Some("json") => "application/json",
        Some("ttf") => "font/ttf",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// Writes the answer: the status, the headers, and the body unless it is for a HEAD request or empty.
fn respond(
    stream: &mut TcpStream,
    status: &str,
    headers: &[(&str, String)],
    body: &[u8],
    without_body: bool,
) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {status}\r\n");

    if !headers.iter().any(|(name, _)| *name == "Content-Type") {
        head.push_str("Content-Type: text/plain\r\n");
    }

    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }

    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        if status.starts_with("304") {
            0
        } else {
            body.len()
        }
    ));
    stream.write_all(head.as_bytes())?;

    if !without_body {
        stream.write_all(body)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::TcpListener;

    /// A folder with a page (and its gzipped copy) and a hashed file, served on a port of its own.
    fn served() -> (std::net::SocketAddr, PathBuf) {
        // One folder for each call: the tests run side by side, and the tag of a file is its size and
        // time, which another test writing the same file would change.
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

        let number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("elg-serve-{}-{number}", std::process::id()));

        fs::create_dir_all(folder.join("gpu")).unwrap();
        fs::write(folder.join("index.html"), b"<html>plain</html>").unwrap();
        fs::write(folder.join("index.html.gz"), b"gzipped bytes").unwrap();
        fs::write(folder.join("app.js"), b"plain code").unwrap();
        fs::write(folder.join("app.js.gz"), b"gzipped code").unwrap();
        fs::write(folder.join("app.js.br"), b"brotli code").unwrap();
        fs::write(folder.join("gpu").join("a.0123456789.js"), b"code").unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let root = folder.clone();

        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let root = root.clone();

                thread::spawn(move || {
                    let _ = answer(stream, &root);
                });
            }
        });

        (address, folder)
    }

    /// What the server says to a request: the head, lower-cased, and the body.
    fn ask(address: std::net::SocketAddr, request: &str) -> (String, Vec<u8>) {
        let mut stream = TcpStream::connect(address).unwrap();

        stream.write_all(request.as_bytes()).unwrap();

        let mut reply = Vec::new();

        stream.read_to_end(&mut reply).unwrap();

        let split = reply.windows(4).position(|w| w == b"\r\n\r\n").unwrap();

        (
            String::from_utf8_lossy(&reply[..split]).to_lowercase(),
            reply[split + 4..].to_vec(),
        )
    }

    #[test]
    fn a_client_that_takes_brotli_gets_the_brotli_copy_before_the_gzipped_one() {
        let (address, _folder) = served();
        let get = |extra: &str| format!("GET /app.js HTTP/1.1\r\nHost: x\r\n{extra}\r\n");

        let (head, body) = ask(address, &get("Accept-Encoding: gzip, br\r\n"));

        assert!(head.contains("content-encoding: br"), "{head}");
        assert!(head.contains("vary: accept-encoding"), "{head}");
        assert_eq!(body, b"brotli code");

        let (head, body) = ask(address, &get("Accept-Encoding: gzip\r\n"));

        assert!(head.contains("content-encoding: gzip"), "{head}");
        assert_eq!(body, b"gzipped code");
    }

    #[test]
    fn an_answer_is_not_lost_to_what_the_client_goes_on_sending_after_its_request() {
        let (address, _folder) = served();
        let mut stream = TcpStream::connect(address).unwrap();

        // A browser that has more to say on the connection (another request, which the answer's `Connection: close`
        // does not stop it from sending): a server that closes with that unread resets the connection, and a reset
        // takes away an answer that the client has not read yet.
        let request = b"GET /app.js HTTP/1.1\r\nHost: x\r\nAccept-Encoding: br\r\n\r\n";
        let mut more = request.to_vec();

        more.extend(std::iter::repeat_n(b'x', 256 * 1024));

        let _ = stream.write_all(&more);

        let mut reply = Vec::new();

        stream.read_to_end(&mut reply).unwrap();

        assert!(reply.ends_with(b"brotli code"), "{} bytes", reply.len());
    }

    #[test]
    fn the_server_sends_what_a_host_does_the_copy_the_client_takes_the_cache_headers_and_a_304() {
        let (address, folder) = served();
        let get =
            |path: &str, extra: &str| format!("GET {path} HTTP/1.1\r\nHost: x\r\n{extra}\r\n");

        // A client that takes gzip gets the copy, marked as such, and the page is not cached.
        let (head, body) = ask(address, &get("/", "Accept-Encoding: gzip, br\r\n"));

        assert!(head.starts_with("http/1.1 200"), "{head}");
        assert!(head.contains("content-encoding: gzip"), "{head}");
        assert!(head.contains("cache-control: no-cache"), "{head}");
        assert!(head.contains("vary: accept-encoding"), "{head}");
        assert_eq!(body, b"gzipped bytes");

        // One that does not gets the file as it is.
        let (head, body) = ask(address, &get("/index.html", ""));

        assert!(!head.contains("content-encoding"), "{head}");
        assert_eq!(body, b"<html>plain</html>");

        // The tag of the first answer makes the second a 304 with no body.
        let tag = head
            .lines()
            .find_map(|line| line.strip_prefix("etag: "))
            .unwrap()
            .to_owned();
        let (head, body) = ask(
            address,
            &get("/index.html", &format!("If-None-Match: {tag}\r\n")),
        );

        assert!(head.starts_with("http/1.1 304"), "{head}");
        assert!(body.is_empty());

        // A hashed build is kept for a year.
        let (head, _) = ask(address, &get("/gpu/a.0123456789.js", ""));

        assert!(
            head.contains("cache-control: public, max-age=31536000, immutable"),
            "{head}"
        );
        assert!(head.contains("content-type: text/javascript"), "{head}");

        // HEAD has the headers and no body; what is not asked for is refused or missing.
        let (head, body) = ask(address, "HEAD / HTTP/1.1\r\nHost: x\r\n\r\n");

        assert!(head.starts_with("http/1.1 200") && body.is_empty());

        let (head, _) = ask(address, "POST / HTTP/1.1\r\nHost: x\r\n\r\n");

        assert!(head.starts_with("http/1.1 405"), "{head}");

        let (head, _) = ask(address, &get("/missing.js", ""));

        assert!(head.starts_with("http/1.1 404"), "{head}");

        // A clean SPA route path without a file extension falls back to index.html.
        let (head, body) = ask(address, &get("/channels/general", ""));

        assert!(head.starts_with("http/1.1 200"), "{head}");
        assert!(head.contains("cache-control: no-cache"), "{head}");
        assert_eq!(body, b"<html>plain</html>");

        // A browser navigation to a deep SPA route containing a dot (such as `/files/router.rs`)
        // also falls back to index.html, while missing files inside static folders still 404.
        let (head, body) = ask(
            address,
            &get(
                "/files/crates/elg-ui/router.rs",
                "Accept: text/html,application/xhtml+xml\r\n",
            ),
        );
        assert!(head.starts_with("http/1.1 200"), "{head}");
        assert_eq!(body, b"<html>plain</html>");

        let (head, _) = ask(address, &get("/gpu/missing.wasm", "Accept: text/html\r\n"));
        assert!(head.starts_with("http/1.1 404"), "{head}");

        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn brotli_is_taken_before_gzip_and_only_when_there_is_a_copy() {
        use Encoding::{Brotli, Gzip, Plain};

        assert_eq!(Encoding::negotiate("gzip, br", true, true), Brotli);
        assert_eq!(Encoding::negotiate("gzip, deflate", true, true), Gzip);
        assert_eq!(
            Encoding::negotiate("br;q=1.0, gzip;q=0.8", false, true),
            Gzip
        );
        assert_eq!(Encoding::negotiate("br", false, false), Plain);
        assert_eq!(Encoding::negotiate("", true, true), Plain);
    }

    #[test]
    fn a_path_that_goes_out_of_the_folder_is_not_served() {
        let folder = Path::new("/srv/page");

        assert_eq!(file_for(folder, "/"), Some(folder.join("index.html")));
        assert_eq!(
            file_for(folder, "/gpu/a.wasm"),
            Some(folder.join("gpu").join("a.wasm"))
        );
        assert_eq!(file_for(folder, "/../secret"), None);
        assert_eq!(file_for(folder, "/gpu/../../secret"), None);
        // An absolute path is read as one inside the folder, which is not where the system has it.
        assert_eq!(
            file_for(folder, "//etc/passwd"),
            Some(folder.join("etc").join("passwd"))
        );
        assert_eq!(file_for(folder, "/a\\b"), None);
        // A drive of Windows: a part with a colon is no name of a file.
        assert_eq!(file_for(folder, "/C:/Windows/win.ini"), None);
        assert_eq!(file_for(folder, "/gpu/C:"), None);
    }
}
