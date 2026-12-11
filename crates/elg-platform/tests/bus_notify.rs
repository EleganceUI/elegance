//! Notifications reach a server of the notification service over D-Bus as it expects them, and a
//! click or a closing is told to the app. The server is a made up one, on a bus of the test's own.
#![cfg(target_os = "linux")]

mod support;

use elg_platform::desktop::native::testing::LinuxDesktop;
use elg_platform::desktop::{DesktopBackend, NotificationOutcome, NotificationRequest};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::blocking::connection::Builder;
use zbus::zvariant::OwnedValue;

/// What the server was asked to show.
#[derive(Debug, Clone)]
struct Call {
    app_name: String,
    summary: String,
    body: String,
    actions: Vec<String>,
    desktop_entry: String,
}

struct Server {
    calls: Arc<Mutex<Vec<Call>>>,
    markup: bool,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        _replaces_id: u32,
        _app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        _expire_timeout: i32,
    ) -> u32 {
        let desktop_entry = hints
            .get("desktop-entry")
            .and_then(|value| String::try_from(value.try_clone().ok()?).ok())
            .unwrap_or_default();
        let mut calls = self.calls.lock().unwrap();

        calls.push(Call {
            app_name,
            summary,
            body,
            actions,
            desktop_entry,
        });

        calls.len() as u32 + 100
    }

    fn get_capabilities(&self) -> Vec<String> {
        if self.markup {
            vec!["body".into(), "body-markup".into(), "actions".into()]
        } else {
            vec!["body".into(), "actions".into()]
        }
    }
}

fn request(title: &str, body: &str, clickable: bool) -> NotificationRequest {
    NotificationRequest {
        title: title.to_owned(),
        body: body.to_owned(),
        clickable,
    }
}

fn outcomes() -> (
    Box<dyn FnOnce(NotificationOutcome) + Send>,
    Receiver<NotificationOutcome>,
) {
    let (sender, receiver) = channel();

    (
        Box::new(move |outcome| sender.send(outcome).unwrap()),
        receiver,
    )
}

fn wait_for_calls(calls: &Arc<Mutex<Vec<Call>>>, count: usize) -> Vec<Call> {
    for _ in 0..2000 {
        if calls.lock().unwrap().len() >= count {
            return calls.lock().unwrap().clone();
        }

        std::thread::sleep(Duration::from_millis(5));
    }

    panic!(
        "the server was not asked {count} times: {:?}",
        calls.lock().unwrap()
    );
}

fn main() {
    let Some(bus) = support::PrivateBus::start("notify") else {
        return;
    };

    bus.use_it();

    let desktop = LinuxDesktop::with_app_id("elg-test".to_owned());

    // With no server on the bus yet, a notification is lost and nothing goes wrong. The thread of
    // the desktop does its jobs in order, and so when it has told the launcher of a badge that was
    // asked for after the notification, the notification has been tried.
    let client = zbus::blocking::Connection::session().expect("a client");
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("com.canonical.Unity.LauncherEntry")
        .unwrap()
        .build();
    let updates =
        zbus::blocking::MessageIterator::for_match_rule(rule, &client, None).expect("a match rule");
    let (heard, badge) = std::sync::mpsc::channel();

    std::thread::spawn(move || {
        for _ in updates.flatten() {
            if heard.send(()).is_err() {
                return;
            }
        }
    });
    let (done, _lost) = outcomes();

    desktop.notify(request("Lost", "", true), Some(done));
    desktop.set_badge(Some("1".to_owned()));

    badge
        .recv_timeout(Duration::from_secs(10))
        .expect("the badge reaches the launcher");

    // A server that shows markup.
    let calls = Arc::new(Mutex::new(Vec::new()));
    let server = Builder::session()
        .expect("a session bus")
        .name("org.freedesktop.Notifications")
        .expect("a name")
        .serve_at(
            "/org/freedesktop/Notifications",
            Server {
                calls: calls.clone(),
                markup: true,
            },
        )
        .expect("an object")
        .build()
        .expect("the server");

    // A clickable one: asked for with an action, the name of the app, the entry of the desktop and a
    // body that is escaped, as the server shows markup.
    let (done, outcome) = outcomes();

    desktop.notify(
        request("Export finished", "Tom & Jerry <3", true),
        Some(done),
    );

    let first = wait_for_calls(&calls, 1).remove(0);

    assert_eq!(first.app_name, "elg-test");
    assert_eq!(first.summary, "Export finished");
    assert_eq!(first.body, "Tom &amp; Jerry &lt;3");
    assert_eq!(first.actions, ["default", ""]);
    assert_eq!(first.desktop_entry, "elg-test");

    // Clicking it, and then the closing that follows a click: said once.
    let path = "/org/freedesktop/Notifications";
    let interface = "org.freedesktop.Notifications";

    server
        .emit_signal(
            None::<&str>,
            path,
            interface,
            "ActionInvoked",
            &(101_u32, "default"),
        )
        .unwrap();
    server
        .emit_signal(
            None::<&str>,
            path,
            interface,
            "NotificationClosed",
            &(101_u32, 2_u32),
        )
        .unwrap();

    assert_eq!(
        outcome.recv_timeout(Duration::from_secs(10)).unwrap(),
        NotificationOutcome::Clicked
    );
    assert!(
        outcome.recv_timeout(Duration::from_millis(300)).is_err(),
        "told once"
    );

    // One that is closed without a click.
    let (done, outcome) = outcomes();

    desktop.notify(request("Second", "", true), Some(done));
    wait_for_calls(&calls, 2);
    server
        .emit_signal(
            None::<&str>,
            path,
            interface,
            "NotificationClosed",
            &(102_u32, 1_u32),
        )
        .unwrap();

    assert_eq!(
        outcome.recv_timeout(Duration::from_secs(10)).unwrap(),
        NotificationOutcome::Dismissed
    );

    // One that is not followed is asked for with no actions.
    desktop.notify(request("Quiet", "no one answers", false), None);

    let third = wait_for_calls(&calls, 3).remove(2);

    assert_eq!(third.summary, "Quiet");
    assert!(third.actions.is_empty());

    println!("bus_notify: ok");
}
