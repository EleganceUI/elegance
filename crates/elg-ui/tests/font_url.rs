//! A font at an address: text uses the platform font until it has come, and is laid out again with
//! it when it has.

use elg_core::ui_tasks::run_ui_tasks;
use elg_text::FontLibrary;
use elg_ui::{Font, Fonts, register_font_url};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

const SLANTED: &[u8] = include_bytes!("../../elg-text/tests/data/Slanted.ttf");

fn answer(mut stream: TcpStream) {
    let mut request = Vec::new();
    let mut byte = [0_u8; 1];

    while !request.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).unwrap_or(0) == 0 {
            return;
        }

        request.push(byte[0]);
    }

    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        SLANTED.len()
    );

    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(SLANTED);
}

#[test]
fn a_font_at_an_address_is_the_platform_font_until_it_comes_and_then_its_own() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });

    register_font_url(format!("http://127.0.0.1:{port}/Slanted.ttf"));

    let fonts = Fonts::bundled(FontLibrary::new(), None);
    let library = fonts.library().clone();
    let slanted = Font::custom("Test Slanted", 15.0, 300_u16).italic(true);
    let family = |fonts: &Fonts| {
        let id = fonts.resolve(&slanted).expect("a face");

        library
            .description(id)
            .expect("a description")
            .family
            .clone()
    };

    // Not yet: its family is not known, and text is drawn with Inter.
    let epoch = library.epoch();

    assert_eq!(family(&fonts), "Inter");

    let started = Instant::now();

    while library.epoch() == epoch && started.elapsed() < Duration::from_secs(10) {
        run_ui_tasks();
        std::thread::sleep(Duration::from_millis(10));
    }

    assert!(library.epoch() > epoch, "the font did not come");
    assert_eq!(family(&fonts), "Test Slanted");
}
