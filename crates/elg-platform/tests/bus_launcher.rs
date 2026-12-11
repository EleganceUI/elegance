//! The badge and the progress bar reach a launcher over D-Bus as the signals it listens for, on a bus
//! of the test's own. A program of its own, as it sets the bus of the process.
#![cfg(target_os = "linux")]

mod support;

use elg_platform::desktop::native::testing::LinuxDesktop;
use elg_platform::desktop::{DesktopBackend, ProgressState};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::OwnedValue;
use zbus::{MatchRule, message::Type};

type Update = (String, HashMap<String, OwnedValue>);

/// The updates that a launcher would get, as they come.
fn listen() -> (Connection, Receiver<(String, Update)>) {
    let client = Connection::session().expect("the private bus");
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("com.canonical.Unity.LauncherEntry")
        .unwrap()
        .member("Update")
        .unwrap()
        .build();
    let messages = MessageIterator::for_match_rule(rule, &client, None).expect("a match rule");
    let (sender, received) = channel();

    std::thread::spawn(move || {
        for message in messages.flatten() {
            let path = message
                .header()
                .path()
                .map(|path| path.to_string())
                .unwrap_or_default();
            let body: Update = message.body().deserialize().expect("the body of an update");

            if sender.send((path, body)).is_err() {
                return;
            }
        }
    });

    (client, received)
}

fn next(received: &Receiver<(String, Update)>) -> (String, Update) {
    received
        .recv_timeout(Duration::from_secs(10))
        .expect("an update within 10 seconds")
}

fn number(properties: &HashMap<String, OwnedValue>, name: &str) -> i64 {
    i64::try_from(properties[name].try_clone().unwrap()).unwrap()
}

fn fraction(properties: &HashMap<String, OwnedValue>, name: &str) -> f64 {
    f64::try_from(properties[name].try_clone().unwrap()).unwrap()
}

fn flag(properties: &HashMap<String, OwnedValue>, name: &str) -> bool {
    bool::try_from(properties[name].try_clone().unwrap()).unwrap()
}

fn main() {
    let Some(bus) = support::PrivateBus::start("launcher") else {
        return;
    };

    bus.use_it();

    let (_client, received) = listen();
    let desktop = LinuxDesktop::with_app_id("elg-test".to_owned());

    // A badge that is a number.
    desktop.set_badge(Some("7".to_owned()));

    let (path, (uri, properties)) = next(&received);

    assert!(
        path.starts_with("/com/canonical/unity/launcherentry/"),
        "{path}"
    );
    assert_eq!(uri, "application://elg-test.desktop");
    assert_eq!(number(&properties, "count"), 7);
    assert!(flag(&properties, "count-visible"));
    assert!(!flag(&properties, "progress-visible"));

    // Text that is not one takes it away.
    desktop.set_badge(Some("abc".to_owned()));

    let (_, (_, properties)) = next(&received);

    assert!(!flag(&properties, "count-visible"));

    // A bar, which the badge that was last told does not disturb.
    desktop.set_badge(Some("2".to_owned()));
    next(&received);
    desktop.set_progress(Some(0.5), ProgressState::Normal);

    let (_, (_, properties)) = next(&received);

    assert_eq!(fraction(&properties, "progress"), 0.5);
    assert!(flag(&properties, "progress-visible"));
    assert_eq!(number(&properties, "count"), 2);
    assert!(flag(&properties, "count-visible"));

    // Busy, with nothing to say of how far: full.
    desktop.set_progress(None, ProgressState::Indeterminate);

    let (_, (_, properties)) = next(&received);

    assert_eq!(fraction(&properties, "progress"), 1.0);
    assert!(flag(&properties, "progress-visible"));

    // Removed.
    desktop.set_progress(None, ProgressState::Normal);

    let (_, (_, properties)) = next(&received);

    assert!(!flag(&properties, "progress-visible"));

    // The same app is the same object, and another app another.
    let other = LinuxDesktop::with_app_id("elg-other".to_owned());

    other.set_badge(Some("1".to_owned()));

    let (other_path, (other_uri, _)) = next(&received);

    assert_eq!(other_uri, "application://elg-other.desktop");
    assert_ne!(other_path, path);

    println!("bus_launcher: ok");
}
