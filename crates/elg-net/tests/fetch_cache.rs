//! Requests that go through the cache, against a server of this process.

use elg_net::{FetchOptions, HttpCache, fetch_blocking};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct Server {
    port: u16,
    hits: Arc<Mutex<HashMap<String, usize>>>,
    not_modified: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let hits: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
        let not_modified = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (counted, revalidated, stopping) = (hits.clone(), not_modified.clone(), stop.clone());

        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if stopping.load(Ordering::SeqCst) {
                    return;
                }

                let (counted, revalidated) = (counted.clone(), revalidated.clone());

                std::thread::spawn(move || answer(stream, &counted, &revalidated));
            }
        });

        Self {
            port,
            hits,
            not_modified,
            stop,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn hits(&self, path: &str) -> usize {
        self.hits.lock().unwrap().get(path).copied().unwrap_or(0)
    }

    /// The server goes: later requests are refused.
    fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);

        let _ = TcpStream::connect(("127.0.0.1", self.port));

        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn answer(mut stream: TcpStream, hits: &Mutex<HashMap<String, usize>>, not_modified: &AtomicUsize) {
    let mut request = Vec::new();
    let mut byte = [0_u8; 1];

    while !request.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).unwrap_or(0) == 0 {
            return;
        }

        request.push(byte[0]);
    }

    let text = String::from_utf8_lossy(&request).into_owned();
    let path = text.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let asks_about = |tag: &str| {
        text.lines().any(|line| {
            line.to_ascii_lowercase().starts_with("if-none-match:") && line.contains(tag)
        })
    };

    *hits.lock().unwrap().entry(path.clone()).or_default() += 1;

    let (status, headers, body): (&str, Vec<&str>, &str) = match path.as_str() {
        "/cached" => ("200 OK", vec!["Cache-Control: max-age=60"], "cached"),
        "/revalidate" if asks_about("v1") => {
            not_modified.fetch_add(1, Ordering::SeqCst);

            ("304 Not Modified", vec!["ETag: v1"], "")
        }
        "/revalidate" => (
            "200 OK",
            vec!["Cache-Control: no-cache", "ETag: v1"],
            "fresh",
        ),
        "/aged" if asks_about("a") => ("304 Not Modified", vec![], ""),
        "/aged" => (
            "200 OK",
            vec!["ETag: a", "Cache-Control: max-age=600", "Age: 600"],
            "aged",
        ),
        "/gone-on-304" if asks_about("g") => {
            ("304 Not Modified", vec!["Cache-Control: no-store"], "")
        }
        "/gone-on-304" => ("200 OK", vec!["ETag: g", "Cache-Control: no-cache"], "kept"),
        "/nostore" => (
            "200 OK",
            vec!["Cache-Control: no-store", "ETag: n"],
            "secret",
        ),
        "/two-fields" => (
            "200 OK",
            vec!["Cache-Control: max-age=600", "Cache-Control: no-store"],
            "two",
        ),
        "/latest" => ("302 Found", vec!["Location: /v123.png"], ""),
        "/v123.png" => ("200 OK", vec!["Cache-Control: max-age=31536000"], "v123"),
        "/moved" => (
            "302 Found",
            vec!["Location: /hello", "Cache-Control: max-age=60"],
            "",
        ),
        "/permanent" => ("301 Moved", vec!["Location: /hello"], ""),
        "/hello" => ("200 OK", vec![], "hello"),
        "/stale-redirect" => (
            "302 Found",
            vec!["Location: /stale", "Cache-Control: max-age=0"],
            "",
        ),
        "/strict-redirect" => (
            "302 Found",
            vec![
                "Location: /stale",
                "Cache-Control: max-age=0, must-revalidate",
            ],
            "",
        ),
        "/stale" => (
            "200 OK",
            vec!["Cache-Control: max-age=0", "ETag: s"],
            "stale",
        ),
        _ => ("404 Not Found", vec![], ""),
    };
    let mut reply = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );

    for header in headers {
        reply.push_str(header);
        reply.push_str("\r\n");
    }

    reply.push_str("\r\n");
    reply.push_str(body);

    let _ = stream.write_all(reply.as_bytes());
}

struct Cached {
    options: FetchOptions,
    cache: Arc<HttpCache>,
    directory: PathBuf,
}

fn cached(name: &str) -> Cached {
    let directory =
        std::env::temp_dir().join(format!("elg-fetch-cache-{name}-{}", std::process::id()));

    let _ = std::fs::remove_dir_all(&directory);

    let cache = Arc::new(HttpCache::new(&directory, 1 << 20));

    Cached {
        options: FetchOptions {
            cache: Some(cache.clone()),
            ..FetchOptions::default()
        },
        cache,
        directory,
    }
}

impl Drop for Cached {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn text(result: Result<elg_net::Response, elg_core::Error>) -> String {
    String::from_utf8(result.expect("fetched").body).expect("text")
}

#[test]
fn what_is_fresh_is_answered_from_the_cache_and_what_is_stale_is_asked_about() {
    let server = Server::start();
    let c = cached("fresh");
    let get = |path: &str| fetch_blocking(&server.url(path), &c.options);

    assert_eq!(text(get("/cached")), "cached");
    assert_eq!(text(get("/cached")), "cached");
    assert_eq!(server.hits("/cached"), 1);

    assert_eq!(text(get("/revalidate")), "fresh");
    assert_eq!(text(get("/revalidate")), "fresh");
    assert_eq!(server.hits("/revalidate"), 2);
    assert_eq!(server.not_modified.load(Ordering::SeqCst), 1);

    // Stale at once, asked about, and fresh after the answer.
    assert_eq!(text(get("/aged")), "aged");
    assert_eq!(text(get("/aged")), "aged");
    assert_eq!(server.hits("/aged"), 2);
    assert_eq!(text(get("/aged")), "aged");
    assert_eq!(server.hits("/aged"), 2);
}

#[test]
fn a_304_that_says_no_store_answers_once_and_the_entry_goes() {
    let server = Server::start();
    let c = cached("no-store-304");
    let url = server.url("/gone-on-304");

    assert_eq!(text(fetch_blocking(&url, &c.options)), "kept");
    assert!(c.cache.find(&url).is_some());
    assert_eq!(text(fetch_blocking(&url, &c.options)), "kept");
    assert!(c.cache.find(&url).is_none());
    assert_eq!(server.hits("/gone-on-304"), 2);
}

#[test]
fn what_says_no_store_is_not_kept_in_any_of_its_fields() {
    let server = Server::start();
    let c = cached("no-store");

    for path in ["/nostore", "/two-fields"] {
        assert!(fetch_blocking(&server.url(path), &c.options).is_ok());
        assert!(fetch_blocking(&server.url(path), &c.options).is_ok());
        assert_eq!(server.hits(path), 2, "{path}");
        assert!(c.cache.find(&server.url(path)).is_none(), "{path}");
    }
}

#[test]
fn a_response_reached_through_a_redirect_is_kept_under_its_own_url_only() {
    let server = Server::start();
    let c = cached("redirect-final");

    assert_eq!(
        text(fetch_blocking(&server.url("/latest"), &c.options)),
        "v123"
    );
    assert_eq!(
        c.cache.find(&server.url("/v123.png")).unwrap().lifetime,
        31_536_000
    );
    assert!(c.cache.find(&server.url("/latest")).is_none());

    assert_eq!(
        text(fetch_blocking(&server.url("/latest"), &c.options)),
        "v123"
    );
    assert_eq!(server.hits("/latest"), 2);
    assert_eq!(server.hits("/v123.png"), 1);
}

#[test]
fn redirects_are_kept_under_their_own_url_and_followed_from_the_cache_while_fresh() {
    let server = Server::start();
    let c = cached("redirects");

    assert_eq!(
        text(fetch_blocking(&server.url("/moved"), &c.options)),
        "hello"
    );
    assert_eq!(c.cache.find(&server.url("/moved")).unwrap().status, 302);
    assert_eq!(
        text(fetch_blocking(&server.url("/moved"), &c.options)),
        "hello"
    );
    assert_eq!(server.hits("/moved"), 1);
    assert_eq!(server.hits("/hello"), 2);

    assert_eq!(
        text(fetch_blocking(&server.url("/permanent"), &c.options)),
        "hello"
    );
    assert_eq!(
        text(fetch_blocking(&server.url("/permanent"), &c.options)),
        "hello"
    );
    assert_eq!(server.hits("/permanent"), 1);

    // A redirect that is only stale goes back to the server.
    assert_eq!(
        text(fetch_blocking(&server.url("/stale-redirect"), &c.options)),
        "stale"
    );
    assert_eq!(
        text(fetch_blocking(&server.url("/stale-redirect"), &c.options)),
        "stale"
    );
    assert_eq!(server.hits("/stale-redirect"), 2);

    // The hops that the cache serves count toward the limit.
    let none = FetchOptions {
        max_redirects: 0,
        ..c.options.clone()
    };
    let error = fetch_blocking(&server.url("/moved"), &none).unwrap_err();

    assert!(error.to_string().contains("more than 0"), "{error}");
}

#[test]
fn a_stale_copy_answers_when_the_server_is_gone_unless_it_must_be_revalidated() {
    let server = Server::start();
    let c = cached("offline");

    assert_eq!(
        text(fetch_blocking(&server.url("/stale-redirect"), &c.options)),
        "stale"
    );
    assert!(fetch_blocking(&server.url("/strict-redirect"), &c.options).is_ok());

    server.stop();

    // The stale redirect is followed, and then the stale copy.
    assert_eq!(
        text(fetch_blocking(&server.url("/stale-redirect"), &c.options)),
        "stale"
    );

    // Without the cache, or with a redirect that must be revalidated, it fails.
    assert!(fetch_blocking(&server.url("/stale-redirect"), &FetchOptions::default()).is_err());
    assert!(fetch_blocking(&server.url("/strict-redirect"), &c.options).is_err());
}
