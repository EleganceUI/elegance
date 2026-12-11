//! The dialogs for files reach the portal of the desktop over D-Bus as it expects them, and what it
//! answers is what the app gets. The portal is a made up one, on a bus of the test's own.
#![cfg(target_os = "linux")]

mod support;

use elg_platform::desktop::native::testing::LinuxDesktop;
use elg_platform::desktop::{DesktopBackend, DialogFilter, DialogKind, DialogRequest};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

/// What the portal was asked, and what it answers.
#[derive(Default)]
struct Asked {
    options: Vec<String>,
    /// The code of the answer: 0 is a choice, 1 is that it was cancelled.
    code: u32,
}

struct Portal {
    asked: Arc<Mutex<Asked>>,
    connection: Arc<OnceLock<Connection>>,
}

impl Portal {
    /// What every request does: the object of the request, and an answer from another thread.
    fn request(
        &self,
        sender: &str,
        options: &HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let token = options
            .get("handle_token")
            .and_then(|token| String::try_from(token.try_clone().ok()?).ok())
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("no handle_token".to_owned()))?;
        let unique = sender.trim_start_matches(':').replace('.', "_");
        let path = format!("/org/freedesktop/portal/desktop/request/{unique}/{token}");
        let mut asked = self.asked.lock().unwrap();
        let code = asked.code;

        asked.options.push(format!("{options:?}"));

        let connection = self.connection.clone();
        let answer = path.clone();

        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));

            let mut results: HashMap<&str, Value> = HashMap::new();

            if code == 0 {
                results.insert("uris", Value::new(vec!["file:///tmp/a%20b.png".to_owned()]));
            }

            connection
                .get()
                .unwrap()
                .emit_signal(
                    None::<&str>,
                    answer.as_str(),
                    "org.freedesktop.portal.Request",
                    "Response",
                    &(code, results),
                )
                .unwrap();
        });

        OwnedObjectPath::try_from(path).map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
    }
}

#[zbus::interface(name = "org.freedesktop.portal.FileChooser")]
impl Portal {
    fn open_file(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        _parent_window: String,
        _title: String,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let sender = header
            .sender()
            .map(|name| name.to_string())
            .unwrap_or_default();

        self.request(&sender, &options)
    }

    fn save_file(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        _parent_window: String,
        _title: String,
        options: HashMap<String, OwnedValue>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let sender = header
            .sender()
            .map(|name| name.to_string())
            .unwrap_or_default();

        self.request(&sender, &options)
    }
}

/// Whether the library that the dialogs speak D-Bus with is there.
fn has_libdbus() -> bool {
    Command::new("ldconfig")
        .arg("-p")
        .output()
        .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).contains("libdbus-1.so.3"))
}

fn ask(desktop: &LinuxDesktop, kind: DialogKind, filters: Vec<DialogFilter>) -> Vec<PathBuf> {
    let (sender, received) = channel();

    desktop.choose(
        DialogRequest {
            kind,
            filters,
            directory: Some("/tmp".into()),
        },
        Box::new(move |paths| sender.send(paths).unwrap()),
    );

    received
        .recv_timeout(Duration::from_secs(30))
        .expect("an answer within 30 seconds")
}

fn main() {
    if !has_libdbus() {
        if std::env::var_os("ELG_DESKTOP_REQUIRED").is_some() {
            panic!("ELG_DESKTOP_REQUIRED is set, and libdbus-1.so.3 is missing");
        }

        println!("bus_dialogs: libdbus is missing, skipping");

        return;
    }

    let Some(bus) = support::PrivateBus::start("dialogs") else {
        return;
    };

    bus.use_it();

    let desktop = LinuxDesktop::with_app_id("elg-test".to_owned());

    // With no portal on the bus, nothing is chosen, and nothing goes wrong.
    assert!(
        ask(
            &desktop,
            DialogKind::OpenFiles { multiple: false },
            Vec::new()
        )
        .is_empty()
    );

    let asked = Arc::new(Mutex::new(Asked::default()));
    let connection = Arc::new(OnceLock::new());
    let server = Builder::session()
        .expect("a session bus")
        .name("org.freedesktop.portal.Desktop")
        .expect("a name")
        .serve_at(
            "/org/freedesktop/portal/desktop",
            Portal {
                asked: asked.clone(),
                connection: connection.clone(),
            },
        )
        .expect("an object")
        .build()
        .expect("the portal");

    connection.set(server.clone()).ok();

    // Files chosen: the path has its escapes undone, and the filter is asked for in both cases.
    let images = DialogFilter {
        name: "Images".to_owned(),
        extensions: vec!["png".to_owned()],
    };
    let files = ask(
        &desktop,
        DialogKind::OpenFiles { multiple: true },
        vec![images.clone()],
    );

    assert_eq!(files, [PathBuf::from("/tmp/a b.png")]);

    let first = asked.lock().unwrap().options[0].clone();

    assert!(first.contains("Images"), "{first}");
    assert!(
        first.contains("*.png") && first.contains("*.PNG"),
        "{first}"
    );

    // A save dialog gives a path.
    let saved = ask(
        &desktop,
        DialogKind::SaveFile {
            name: "report.txt".to_owned(),
        },
        Vec::new(),
    );

    assert_eq!(saved, [PathBuf::from("/tmp/a b.png")]);
    assert!(asked.lock().unwrap().options[1].contains("report.txt"));

    // Cancelled: nothing.
    asked.lock().unwrap().code = 1;

    assert!(
        ask(
            &desktop,
            DialogKind::Folders { multiple: false },
            Vec::new()
        )
        .is_empty()
    );

    println!("bus_dialogs: ok");
}
