//! Tray icons, as `org.kde.StatusNotifierItem` and the menu of `com.canonical.dbusmenu`, through `ksni`.
//!
//! Each icon has a thread of its own: starting one waits for the watcher of the desktop to take it,
//! which is not for the UI thread to do, and it is that thread that owns the service until the icon
//! is removed.

use crate::desktop::{TrayConfig, TrayEntry, TrayEntryKind, TrayEvent, TrayEvents, TrayId};
use elg_core::log_warning;
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, SubMenu};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};

/// What the UI thread tells the thread of an icon.
enum Command {
    Tooltip(String),
    Menu(Vec<TrayEntry>),
    Remove,
}

/// The icons that are shown.
pub struct Trays {
    app_id: String,
    running: Mutex<HashMap<TrayId, Sender<Command>>>,
}

impl Trays {
    pub fn new(app_id: String) -> Self {
        Self {
            app_id,
            running: Mutex::new(HashMap::new()),
        }
    }

    pub fn create(&self, id: TrayId, config: TrayConfig, events: TrayEvents) {
        let (sender, commands) = channel();
        let model = Model {
            // Each icon is its own: the id says which, in the menus of the desktop that keep them.
            id: format!("{}-{id}", self.app_id),
            tooltip: config.tooltip,
            pixmap: argb_of(&config.picture),
            menu: config.menu,
            events,
        };
        let started = std::thread::Builder::new()
            .name("Elegance tray".to_owned())
            .spawn(move || run(model, commands));

        if started.is_err() {
            log_warning("tray icon: can't start the thread of the icon");

            return;
        }

        self.running
            .lock()
            .expect("the tray icons")
            .insert(id, sender);
    }

    pub fn set_tooltip(&self, id: TrayId, tooltip: String) {
        self.tell(id, Command::Tooltip(tooltip));
    }

    pub fn set_menu(&self, id: TrayId, menu: Vec<TrayEntry>) {
        self.tell(id, Command::Menu(menu));
    }

    pub fn remove(&self, id: TrayId) {
        let sender = self.running.lock().expect("the tray icons").remove(&id);

        if let Some(sender) = sender {
            let _ = sender.send(Command::Remove);
        }
    }

    pub fn remove_all(&self) {
        let all: Vec<_> = self
            .running
            .lock()
            .expect("the tray icons")
            .drain()
            .collect();

        for (_, sender) in all {
            let _ = sender.send(Command::Remove);
        }
    }

    fn tell(&self, id: TrayId, command: Command) {
        if let Some(sender) = self.running.lock().expect("the tray icons").get(&id) {
            let _ = sender.send(command);
        }
    }
}

/// Shows the icon and does what it is told until it is removed. Where there is no watcher on the
/// bus, as on a desktop with no tray, it says so and shows nothing.
fn run(model: Model, commands: std::sync::mpsc::Receiver<Command>) {
    let handle = match model.spawn() {
        Ok(handle) => handle,
        Err(error) => {
            log_warning(&format!(
                "tray icon: there is no tray to show it in: {error}"
            ));

            return;
        }
    };

    loop {
        match commands.recv() {
            Ok(Command::Tooltip(tooltip)) => {
                handle.update(|model| model.tooltip = tooltip);
            }
            Ok(Command::Menu(menu)) => {
                handle.update(|model| model.menu = menu);
            }
            Ok(Command::Remove) | Err(_) => {
                handle.shutdown().wait();

                return;
            }
        }
    }
}

/// What an icon is, for the service.
struct Model {
    id: String,
    tooltip: String,
    pixmap: ksni::Icon,
    menu: Vec<TrayEntry>,
    events: TrayEvents,
}

impl ksni::Tray for Model {
    // A click on the icon opens the menu.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        self.id.clone()
    }

    fn title(&self) -> String {
        self.tooltip.clone()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.pixmap.clone()]
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self.tooltip.clone(),
            ..ksni::ToolTip::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        items_of(&self.menu)
    }
}

fn items_of(entries: &[TrayEntry]) -> Vec<MenuItem<Model>> {
    entries
        .iter()
        .map(|entry| {
            let id = entry.id;

            match &entry.kind {
                TrayEntryKind::Separator => MenuItem::Separator,
                TrayEntryKind::Action => StandardItem {
                    label: entry.title.clone(),
                    enabled: entry.enabled,
                    activate: Box::new(move |model: &mut Model| {
                        (model.events)(TrayEvent {
                            entry: id,
                            checked: None,
                        });
                    }),
                    ..Default::default()
                }
                .into(),
                TrayEntryKind::Check { checked } => CheckmarkItem {
                    label: entry.title.clone(),
                    enabled: entry.enabled,
                    checked: *checked,
                    activate: Box::new(move |model: &mut Model| {
                        // The box is flipped here, and the app is told what it became.
                        let now = flip(&mut model.menu, id);

                        (model.events)(TrayEvent {
                            entry: id,
                            checked: now,
                        });
                    }),
                    ..Default::default()
                }
                .into(),
                TrayEntryKind::Submenu(inner) => SubMenu {
                    label: entry.title.clone(),
                    enabled: entry.enabled,
                    submenu: items_of(inner),
                    ..Default::default()
                }
                .into(),
            }
        })
        .collect()
}

/// Flips the check box with this number, wherever it is in the menu, and says what it became.
pub fn flip(entries: &mut [TrayEntry], id: u32) -> Option<bool> {
    for entry in entries {
        match &mut entry.kind {
            TrayEntryKind::Check { checked } if entry.id == id => {
                *checked = !*checked;

                return Some(*checked);
            }
            TrayEntryKind::Submenu(inner) => {
                if let Some(now) = flip(inner, id) {
                    return Some(now);
                }
            }
            _ => {}
        }
    }

    None
}

/// The picture as the service takes it: ARGB32, in network byte order, so alpha first.
pub fn argb_of(picture: &elg_render::display::Image) -> ksni::Icon {
    let mut data = Vec::with_capacity(picture.rgba.len());

    for pixel in picture.rgba.chunks_exact(4) {
        data.extend_from_slice(&[pixel[3], pixel[0], pixel[1], pixel[2]]);
    }

    ksni::Icon {
        width: picture.width as i32,
        height: picture.height as i32,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u32, title: &str, kind: TrayEntryKind) -> TrayEntry {
        TrayEntry {
            id,
            title: title.to_owned(),
            enabled: true,
            kind,
        }
    }

    #[test]
    fn a_picture_is_argb_with_alpha_first() {
        let picture = elg_render::display::Image::new(2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]);
        let icon = argb_of(&picture);

        assert_eq!((icon.width, icon.height), (2, 1));
        assert_eq!(icon.data, [4, 1, 2, 3, 8, 5, 6, 7]);
    }

    #[test]
    fn a_check_box_is_flipped_where_it_is_and_says_what_it_became() {
        let mut menu = vec![
            entry(1, "Pause", TrayEntryKind::Action),
            entry(
                2,
                "More",
                TrayEntryKind::Submenu(vec![entry(
                    3,
                    "Sync",
                    TrayEntryKind::Check { checked: true },
                )]),
            ),
        ];

        assert_eq!(flip(&mut menu, 3), Some(false));
        assert_eq!(flip(&mut menu, 3), Some(true));
        assert_eq!(flip(&mut menu, 1), None);
        assert_eq!(flip(&mut menu, 99), None);
    }

    #[test]
    fn the_menu_has_an_item_for_each_entry_of_each_kind() {
        let menu = vec![
            entry(1, "Pause", TrayEntryKind::Action),
            entry(2, "", TrayEntryKind::Separator),
            entry(3, "Sync", TrayEntryKind::Check { checked: false }),
            entry(
                4,
                "More",
                TrayEntryKind::Submenu(vec![entry(5, "One", TrayEntryKind::Action)]),
            ),
        ];
        let items = items_of(&menu);

        assert_eq!(items.len(), 4);
        assert!(matches!(items[1], MenuItem::Separator));
        assert!(matches!(items[2], MenuItem::Checkmark(_)));
        assert!(matches!(items[3], MenuItem::SubMenu(_)));
    }
}
