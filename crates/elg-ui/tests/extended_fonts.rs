//! The Greek, Cyrillic and other characters that the bundled Latin fonts lack: a file beyond the
//! program, fetched the first time a text has one, and laid out again when it has come.

use elg_core::ui_tasks::run_ui_tasks;
use elg_text::FontLibrary;
use elg_ui::{Font, Fonts};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const INTER_EXTENDED: &[u8] = include_bytes!("../assets/fonts/extended/Inter-Extended.ttf");
const MONO_EXTENDED: &[u8] = include_bytes!("../assets/fonts/extended/JetBrainsMono-Extended.ttf");

fn answer(mut stream: TcpStream, hits: Arc<AtomicUsize>) {
    let mut request = Vec::new();
    let mut byte = [0_u8; 1];

    while !request.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).unwrap_or(0) == 0 {
            return;
        }

        request.push(byte[0]);
    }

    hits.fetch_add(1, Ordering::SeqCst);

    let path = String::from_utf8_lossy(&request)
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_owned();
    let body = if path.ends_with("Inter-Extended.ttf") {
        INTER_EXTENDED
    } else {
        MONO_EXTENDED
    };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );

    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

#[test]
fn a_greek_letter_is_drawn_from_a_file_that_is_fetched_when_it_is_first_wanted() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let counted = counted.clone();

            std::thread::spawn(move || answer(stream, counted));
        }
    });

    let base = format!("http://127.0.0.1:{port}/");
    let fonts = Fonts::bundled_at(FontLibrary::new(), None, Some(&base));
    let library = fonts.library().clone();
    let inter = fonts.resolve(&Font::inter(15.0, 400_u16)).expect("Inter");
    let family_of_first_glyph = || {
        let run = library
            .shape_with_fallback(inter, "\u{3a9}", 15.0)
            .expect("a run");
        let glyph = run.glyphs.first().expect("a glyph");

        library
            .description(glyph.font)
            .map(|description| description.family.clone())
    };

    // Latin text asks for nothing.
    let _ = library.shape_with_fallback(inter, "Latin text", 15.0);

    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // The first Greek letter does not have a glyph yet, and asks for the file.
    assert_ne!(family_of_first_glyph().as_deref(), Some("Inter Extended"));

    let epoch = library.epoch();
    let started = Instant::now();

    while library.epoch() == epoch && started.elapsed() < Duration::from_secs(10) {
        run_ui_tasks();
        std::thread::sleep(Duration::from_millis(10));
    }

    assert!(library.epoch() > epoch, "the extended font did not come");
    assert_eq!(family_of_first_glyph().as_deref(), Some("Inter Extended"));
    assert_eq!(hits.load(Ordering::SeqCst), 1, "one file, once");
}
