#[path = "../support/mod.rs"]
mod support;

use elg_paint::Color;
use elg_platform::request_system_accent_color;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::blocking::connection::Builder;
use zbus::zvariant::Value;

/// What the made up portal answers, and how often it was asked.
struct Settings {
    answer: Arc<Mutex<Option<(f64, f64, f64)>>>,
    asked: Arc<Mutex<Vec<(String, String)>>>,
}

#[zbus::interface(name = "org.freedesktop.portal.Settings")]
impl Settings {
    fn read_one(&self, namespace: String, key: String) -> zbus::fdo::Result<Value<'static>> {
        self.asked.lock().unwrap().push((namespace, key));

        match *self.answer.lock().unwrap() {
            Some(colour) => Ok(Value::new(colour)),
            None => Err(zbus::fdo::Error::Failed("no such setting".to_owned())),
        }
    }
}

fn ask() -> Option<Color> {
    let (sender, received) = channel();

    request_system_accent_color(Box::new(move |colour| sender.send(colour).unwrap()));

    received
        .recv_timeout(Duration::from_secs(30))
        .expect("an answer within 30 seconds")
}

pub fn main() {
    let Some(bus) = support::PrivateBus::start("accent") else {
        return;
    };

    bus.use_it();

    // With no portal on the bus, the system has none to give.
    assert_eq!(ask(), None);

    let answer = Arc::new(Mutex::new(Some((0.25, 0.5, 1.0))));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let _server = Builder::session()
        .expect("a session bus")
        .name("org.freedesktop.portal.Desktop")
        .expect("a name")
        .serve_at(
            "/org/freedesktop/portal/desktop",
            Settings {
                answer: answer.clone(),
                asked: asked.clone(),
            },
        )
        .expect("an object")
        .build()
        .expect("the portal");

    // The colour the portal has, asked for as the appearance setting of that name.
    assert_eq!(ask(), Some(Color::rgb(0.25, 0.5, 1.0)));
    assert_eq!(
        *asked.lock().unwrap(),
        [(
            "org.freedesktop.appearance".to_owned(),
            "accent-color".to_owned()
        )]
    );

    // The user changes it: the next ask has the new one.
    *answer.lock().unwrap() = Some((1.0, 0.0, 0.0));

    assert_eq!(ask(), Some(Color::rgb(1.0, 0.0, 0.0)));

    // A portal that has no accent says so, and so does the answer.
    *answer.lock().unwrap() = None;

    assert_eq!(ask(), None);

    println!("bus_accent: ok");
}
