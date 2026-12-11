//! A tray icon is registered with the watcher of the desktop as a StatusNotifierItem with the menu
//! of `dbusmenu`, what is chosen in the menu reaches the app, and the tooltip and the menu can be
//! changed. The watcher is a made up one, on a bus of the test's own.
#![cfg(target_os = "linux")]

mod support;

use elg_platform::desktop::native::testing::LinuxDesktop;
use elg_platform::desktop::{
    DesktopBackend, TrayConfig, TrayEntry, TrayEntryKind, TrayEvent, TrayEvents,
};
use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

struct Watcher {
    registered: Mutex<Sender<String>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: String) {
        let _ = self.registered.lock().unwrap().send(service);
    }

    fn register_status_notifier_host(&self, _service: String) {}

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        Vec::new()
    }
}

/// The root of a menu as `dbusmenu` gives it: its number, its properties and its children.
type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

fn entry(id: u32, title: &str, kind: TrayEntryKind) -> TrayEntry {
    TrayEntry {
        id,
        title: title.to_owned(),
        enabled: true,
        kind,
    }
}

fn config(tooltip: &str, menu: Vec<TrayEntry>) -> TrayConfig {
    TrayConfig {
        // Two pixels: red, and half clear green.
        picture: elg_render::display::Image::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128]),
        tooltip: tooltip.to_owned(),
        menu,
    }
}

/// The ids and labels of the items of a menu, in the order it shows them, those of a submenu after
/// theirs.
fn labels(layout: &Value, out: &mut Vec<(i32, String)>) {
    match layout {
        Value::Value(inner) => labels(inner, out),
        Value::Structure(structure) => {
            let fields = structure.fields();

            if let (Value::I32(id), Value::Dict(properties), Value::Array(children)) =
                (&fields[0], &fields[1], &fields[2])
            {
                let label: Option<String> = properties.get(&"label").ok().flatten();

                if let Some(label) = label {
                    out.push((*id, label));
                }

                for child in children.iter() {
                    labels(child, out);
                }
            }
        }
        _ => {}
    }
}

fn menu_of(client: &Connection, name: &str) -> Vec<(i32, String)> {
    let menu = Proxy::new(client, name, "/MenuBar", "com.canonical.dbusmenu").unwrap();
    let reply = menu
        .call_method("GetLayout", &(0_i32, -1_i32, Vec::<String>::new()))
        .unwrap();
    let (_revision, root): (u32, Layout) = reply.body().deserialize().unwrap();
    let mut found = Vec::new();

    for child in &root.2 {
        labels(child, &mut found);
    }

    found
}

fn click(client: &Connection, name: &str, id: i32) {
    Proxy::new(client, name, "/MenuBar", "com.canonical.dbusmenu")
        .unwrap()
        .call_method("Event", &(id, "clicked", Value::from(0_i32), 0_u32))
        .unwrap();
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);

    while Instant::now() < deadline {
        if done() {
            return;
        }

        std::thread::sleep(Duration::from_millis(20));
    }

    panic!("{what}");
}

fn main() {
    let Some(bus) = support::PrivateBus::start("tray") else {
        return;
    };

    bus.use_it();

    let desktop = LinuxDesktop::with_app_id("elg-test".to_owned());
    let (told, received) = channel::<TrayEvent>();
    let events: TrayEvents = {
        let told = Mutex::new(told);

        Arc::new(move |event| {
            let _ = told.lock().unwrap().send(event);
        })
    };

    // With no watcher on the bus there is no tray: nothing shows, and nothing goes wrong.
    desktop.create_tray(1, config("Lost", Vec::new()), events.clone());
    desktop.set_tray_tooltip(1, "Still lost".to_owned());
    desktop.remove_tray(1);
    std::thread::sleep(Duration::from_millis(300));

    let (registered, names) = channel();
    let _watcher = Builder::session()
        .expect("a session bus")
        .name("org.kde.StatusNotifierWatcher")
        .expect("a name")
        .serve_at(
            "/StatusNotifierWatcher",
            Watcher {
                registered: Mutex::new(registered),
            },
        )
        .expect("an object")
        .build()
        .expect("the watcher");

    desktop.create_tray(
        2,
        config(
            "Sync",
            vec![
                entry(1, "Pause", TrayEntryKind::Action),
                entry(2, "Auto", TrayEntryKind::Check { checked: true }),
                entry(
                    3,
                    "More",
                    TrayEntryKind::Submenu(vec![entry(4, "One", TrayEntryKind::Action)]),
                ),
            ],
        ),
        events,
    );

    // The icon that was made with no watcher may have been slow to try, and reach this one late: the
    // one that is looked for is the one that says "Sync".
    let client = Connection::session().expect("a client");
    let (name, item) = loop {
        let name = names
            .recv_timeout(Duration::from_secs(10))
            .expect("the icon is registered with the watcher");

        // Not cached: what the test reads is what the icon says now.
        let item = zbus::blocking::proxy::Builder::<Proxy>::new(&client)
            .destination(name.clone())
            .unwrap()
            .path("/StatusNotifierItem")
            .unwrap()
            .interface("org.kde.StatusNotifierItem")
            .unwrap()
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .unwrap();

        if item
            .get_property::<String>("Title")
            .is_ok_and(|title| title == "Sync")
        {
            break (name, item);
        }
    };

    // What it is: the tooltip as its title, and the picture as ARGB with the alpha first.
    let title: String = item.get_property("Title").unwrap();
    let pixmap: Vec<(i32, i32, Vec<u8>)> = item.get_property("IconPixmap").unwrap();

    assert_eq!(title, "Sync");
    assert_eq!(pixmap, [(2, 1, vec![255, 255, 0, 0, 128, 0, 255, 0])]);

    // The menu, with the submenu after the entry that opens it.
    let menu = menu_of(&client, &name);
    let shown: Vec<&str> = menu.iter().map(|(_, label)| label.as_str()).collect();

    assert_eq!(shown, ["Pause", "Auto", "More", "One"]);

    // An action is chosen, and a check box says what it became.
    click(&client, &name, menu[0].0);

    let first = received.recv_timeout(Duration::from_secs(10)).unwrap();

    assert_eq!(
        first,
        TrayEvent {
            entry: 1,
            checked: None
        }
    );

    click(&client, &name, menu[1].0);

    let second = received.recv_timeout(Duration::from_secs(10)).unwrap();

    assert_eq!(
        second,
        TrayEvent {
            entry: 2,
            checked: Some(false)
        }
    );

    click(&client, &name, menu[3].0);

    let third = received.recv_timeout(Duration::from_secs(10)).unwrap();

    assert_eq!(
        third,
        TrayEvent {
            entry: 4,
            checked: None
        }
    );

    // The tooltip and the menu change.
    desktop.set_tray_tooltip(2, "Paused".to_owned());
    wait_until("the tooltip changes", || {
        item.get_property::<String>("Title")
            .is_ok_and(|title| title == "Paused")
    });

    desktop.set_tray_menu(2, vec![entry(7, "Resume", TrayEntryKind::Action)]);
    wait_until("the menu changes", || {
        let menu = menu_of(&client, &name);

        menu.len() == 1 && menu[0].1 == "Resume"
    });

    // Removed, it is gone from the bus.
    desktop.remove_tray(2);

    let bus_proxy = zbus::blocking::fdo::DBusProxy::new(&client).unwrap();

    wait_until("the icon goes", || {
        !bus_proxy
            .name_has_owner(name.as_str().try_into().unwrap())
            .unwrap_or(true)
    });

    println!("bus_tray: ok");
}
