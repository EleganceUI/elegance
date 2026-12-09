//! Requests against a server of this process.

use elg_net::{FetchOptions, fetch, fetch_blocking};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

/// A server that answers by path, and counts the requests it got.
struct Server {
    port: u16,
    hits: Arc<AtomicUsize>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();

        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                counted.fetch_add(1, Ordering::Relaxed);
                std::thread::spawn(move || answer(stream));
            }
        });

        Self { port, hits }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

fn answer(mut stream: TcpStream) {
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
    let (status, headers, body): (&str, Vec<String>, Vec<u8>) = match path.as_str() {
        "/ok" => ("200 OK", vec![], b"hello".to_vec()),
        "/redirect" => ("302 Found", vec!["Location: /ok".to_owned()], vec![]),
        "/relative" => ("301 Moved", vec!["Location: ok".to_owned()], vec![]),
        "/loop" => ("302 Found", vec!["Location: /loop".to_owned()], vec![]),
        "/missing" => ("404 Not Found", vec![], b"no".to_vec()),
        "/header-70k" => (
            "200 OK",
            vec![format!("X-Padding: {}", "a".repeat(70 * 1024))],
            b"x".to_vec(),
        ),
        "/big" => ("200 OK", vec![], vec![b'a'; 4096]),
        "/slow" => {
            std::thread::sleep(Duration::from_millis(800));

            ("200 OK", vec![], b"late".to_vec())
        }
        _ => ("404 Not Found", vec![], vec![]),
    };
    let mut reply = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );

    for header in headers {
        reply.push_str(&header);
        reply.push_str("\r\n");
    }

    reply.push_str("\r\n");

    let _ = stream.write_all(reply.as_bytes());
    let _ = stream.write_all(&body);
}

#[test]
fn a_response_is_its_body_and_the_url_that_gave_it() {
    let server = Server::start();
    let response = fetch_blocking(&server.url("/ok"), &FetchOptions::default()).expect("fetched");

    assert_eq!(response.body, b"hello");
    assert_eq!(response.url, server.url("/ok"));
}

#[test]
fn redirects_are_followed_to_the_final_url_up_to_a_limit() {
    let server = Server::start();
    let options = FetchOptions::default();

    for path in ["/redirect", "/relative"] {
        let response = fetch_blocking(&server.url(path), &options).expect("followed");

        assert_eq!(response.body, b"hello", "{path}");
        assert_eq!(response.url, server.url("/ok"), "{path}");
    }

    let error = fetch_blocking(&server.url("/loop"), &options).unwrap_err();

    assert!(error.to_string().contains("more than 5 times"), "{error}");
    assert_eq!(server.hits.load(Ordering::Relaxed), 2 + 2 + 6);
}

#[test]
fn a_status_that_is_not_a_success_is_an_error() {
    let server = Server::start();
    let error = fetch_blocking(&server.url("/missing"), &FetchOptions::default()).unwrap_err();

    assert!(error.to_string().contains("404"), "{error}");
}

#[test]
fn a_header_section_or_a_body_over_the_limit_is_refused() {
    let server = Server::start();
    let header = fetch_blocking(&server.url("/header-70k"), &FetchOptions::default()).unwrap_err();

    assert_eq!(
        header.to_string(),
        "the response's header section is larger than 64 KiB"
    );

    let small = FetchOptions {
        max_body_bytes: 1024,
        ..FetchOptions::default()
    };
    let body = fetch_blocking(&server.url("/big"), &small).unwrap_err();

    assert!(body.to_string().contains("larger than the limit"), "{body}");
    assert!(fetch_blocking(&server.url("/big"), &FetchOptions::default()).is_ok());
}

#[test]
fn a_request_that_takes_too_long_ends_at_its_time_limit() {
    let server = Server::start();
    let options = FetchOptions {
        timeout: Duration::from_millis(200),
        ..FetchOptions::default()
    };
    let started = std::time::Instant::now();

    assert!(fetch_blocking(&server.url("/slow"), &options).is_err());
    assert!(started.elapsed() < Duration::from_millis(700));
}

#[test]
fn a_request_on_a_thread_tells_what_came_and_a_cancelled_one_tells_nothing() {
    let server = Server::start();
    let (sender, receiver) = channel();
    let tell = sender.clone();
    let _task = fetch(&server.url("/ok"), FetchOptions::default(), move |result| {
        let _ = tell.send(result.map(|response| response.body));
    });

    assert_eq!(
        receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("told")
            .expect("fetched"),
        b"hello"
    );

    let tell = sender;
    let task = fetch(
        &server.url("/slow"),
        FetchOptions::default(),
        move |result| {
            let _ = tell.send(result.map(|response| response.body));
        },
    );

    task.cancel();

    assert!(task.is_cancelled());
    assert!(receiver.recv_timeout(Duration::from_millis(1500)).is_err());
}
