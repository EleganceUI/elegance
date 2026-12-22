//! The menu of a tray icon, as the app writes it and as a backend gets it.

use crate::desktop::backend::{DesktopBackend, TrayConfig, TrayEvent, TrayEvents, TrayId};
use elg_core::{Error, is_ui_thread, log_warning};
use elg_media::{ImageLimits, ImageSource};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// One entry of the menu of a tray icon. An empty title is a separator.
pub struct TrayMenuItem {
    pub title: String,
    /// What it does when it is chosen.
    pub action: Option<Box<dyn FnMut()>>,
    /// A check box, initially checked or not.
    pub checked: Option<bool>,
    /// Told the new state when a check box is chosen.
    pub toggled: Option<Box<dyn FnMut(bool)>>,
    /// Whether it can be chosen: otherwise it is shown dimmed.
    pub enabled: bool,
    /// Not empty: the entry opens this menu instead.
    pub submenu: Vec<TrayMenuItem>,
}

impl Default for TrayMenuItem {
    /// A separator, which can be chosen once it has a title and an action.
    fn default() -> Self {
        Self::blank("")
    }
}

impl TrayMenuItem {
    /// An entry that does `action` when it is chosen.
    pub fn new(title: impl Into<String>, action: impl FnMut() + 'static) -> Self {
        Self {
            action: Some(Box::new(action)),
            ..Self::blank(title)
        }
    }

    pub fn separator() -> Self {
        Self::blank("")
    }

    /// A check box, which `toggled` is told the new state of when it is chosen.
    pub fn check_box(
        title: impl Into<String>,
        checked: bool,
        toggled: impl FnMut(bool) + 'static,
    ) -> Self {
        Self {
            checked: Some(checked),
            toggled: Some(Box::new(toggled)),
            ..Self::blank(title)
        }
    }

    /// An entry that opens a menu.
    pub fn submenu(title: impl Into<String>, items: Vec<TrayMenuItem>) -> Self {
        Self {
            submenu: items,
            ..Self::blank(title)
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;

        self
    }

    fn blank(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            action: None,
            checked: None,
            toggled: None,
            enabled: true,
            submenu: Vec::new(),
        }
    }
}

/// An entry of a menu as a backend gets it: a number to say what was chosen by, and no callbacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayEntry {
    /// From 1, in the order the entries are in, those of a submenu after the entry that opens it.
    pub id: u32,
    pub title: String,
    pub enabled: bool,
    pub kind: TrayEntryKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEntryKind {
    Separator,
    Action,
    /// The state it starts in; a backend flips it when it is chosen.
    Check {
        checked: bool,
    },
    Submenu(Vec<TrayEntry>),
}

/// What an entry does when it is chosen.
#[derive(Default)]
pub struct Handler {
    pub action: Option<Box<dyn FnMut()>>,
    pub toggled: Option<Box<dyn FnMut(bool)>>,
}

/// The entries that a backend is given for a menu, and the callbacks of each, by the number of its
/// entry. An entry with no title is a separator; one with a submenu opens it, whatever else it was
/// made as.
pub fn menu_entries(items: Vec<TrayMenuItem>) -> (Vec<TrayEntry>, HashMap<u32, Handler>) {
    let mut handlers = HashMap::new();
    let mut next = 1;
    let entries = convert(items, &mut next, &mut handlers);

    (entries, handlers)
}

fn convert(
    items: Vec<TrayMenuItem>,
    next: &mut u32,
    handlers: &mut HashMap<u32, Handler>,
) -> Vec<TrayEntry> {
    items
        .into_iter()
        .map(|item| {
            let id = *next;

            *next = next.saturating_add(1);

            let enabled = item.enabled;
            let title = item.title;
            let kind = if title.is_empty() {
                TrayEntryKind::Separator
            } else if !item.submenu.is_empty() {
                TrayEntryKind::Submenu(convert(item.submenu, next, handlers))
            } else if let Some(checked) = item.checked {
                handlers.insert(
                    id,
                    Handler {
                        action: item.action,
                        toggled: item.toggled,
                    },
                );

                TrayEntryKind::Check { checked }
            } else {
                handlers.insert(
                    id,
                    Handler {
                        action: item.action,
                        toggled: None,
                    },
                );

                TrayEntryKind::Action
            };

            TrayEntry {
                id,
                title,
                enabled,
                kind,
            }
        })
        .collect()
}

// --- The icon ---

/// The longest side that the picture of a tray icon is given: a larger one is scaled down.
const MAX_PICTURE_SIDE: u32 = 256;

static NEXT_TRAY: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// The icons that are alive, for the events that the system sends them.
    static TRAYS: RefCell<HashMap<TrayId, Weak<TrayShared>>> = RefCell::default();
}

/// How a tray icon is made.
#[derive(Default)]
pub struct TrayIconOptions {
    /// The picture, a file or data; none, or one that can't be read (with a warning in the log), is a
    /// plain blue dot.
    pub icon: Option<ImageSource>,
    /// Shown when the pointer rests on the icon.
    pub tooltip: String,
    /// The menu that the icon opens.
    pub menu: Vec<TrayMenuItem>,
}

/// What the icon and the events of the system share.
struct TrayShared {
    id: TrayId,
    backend: Arc<dyn DesktopBackend>,
    /// What each entry of the menu does. Taken out while it runs, so that it may change the menu.
    handlers: RefCell<HashMap<u32, Handler>>,
    /// Counts the menus, to tell whether the menu was replaced while a handler ran.
    generation: Cell<u64>,
    removed: Cell<bool>,
}

impl TrayShared {
    fn remove(&self) {
        if !self.removed.replace(true) {
            self.backend.remove_tray(self.id);
        }

        self.handlers.borrow_mut().clear();
    }

    /// The system says an entry was chosen: its handler runs, unless it is already running.
    fn dispatch(&self, event: TrayEvent) {
        let Some(mut handler) = self.handlers.borrow_mut().remove(&event.entry) else {
            return;
        };
        let generation = self.generation.get();

        match event.checked {
            Some(checked) => {
                if let Some(toggled) = handler.toggled.as_mut() {
                    toggled(checked);
                }
            }
            None => {
                if let Some(action) = handler.action.as_mut() {
                    action();
                }
            }
        }

        // The menu it was in is still the menu: it can be chosen again.
        if self.generation.get() == generation && !self.removed.get() {
            self.handlers.borrow_mut().insert(event.entry, handler);
        }
    }
}

/// An icon in the tray of the system (the notification area of Windows), with a menu. It is shown
/// while any copy of it lives. Where the system has no tray there is a warning in the log, and
/// nothing shows. Make it on the UI thread of a running app.
#[derive(Clone)]
pub struct TrayIcon {
    shared: Rc<TrayShared>,
}

impl TrayIcon {
    /// Shows the icon. A usage error when no app runs or off the UI thread.
    pub fn new(options: TrayIconOptions) -> Result<Self, Error> {
        if !is_ui_thread() {
            return Err(Error::usage("TrayIcon::new() is called on the UI thread"));
        }

        let backend = crate::desktop::session::try_backend()
            .ok_or_else(|| Error::usage("TrayIcon::new() is called while an App runs"))?;
        let id = NEXT_TRAY.fetch_add(1, Ordering::Relaxed);
        let (menu, handlers) = menu_entries(options.menu);
        let shared = Rc::new(TrayShared {
            id,
            backend: backend.clone(),
            handlers: RefCell::new(handlers),
            generation: Cell::new(0),
            removed: Cell::new(false),
        });

        TRAYS.with(|trays| trays.borrow_mut().insert(id, Rc::downgrade(&shared)));

        // The system says what happens from any thread; it is the UI thread that runs the handlers.
        let events: TrayEvents = Arc::new(move |event| {
            elg_core::ui_tasks::post_ui_task(move || {
                let shared = TRAYS.with(|trays| trays.borrow().get(&id).and_then(Weak::upgrade));

                if let Some(shared) = shared {
                    shared.dispatch(event);
                }
            });
        });

        backend.create_tray(
            id,
            TrayConfig {
                picture: picture_of(options.icon),
                tooltip: options.tooltip,
                menu,
            },
            events,
        );

        Ok(Self { shared })
    }

    pub fn set_tooltip(&self, tooltip: &str) {
        if self.shared.removed.get() {
            return;
        }

        self.shared
            .backend
            .set_tray_tooltip(self.shared.id, tooltip.to_owned());
    }

    /// Replaces the menu.
    pub fn set_menu(&self, menu: Vec<TrayMenuItem>) {
        if self.shared.removed.get() {
            return;
        }

        let (entries, handlers) = menu_entries(menu);

        self.shared.generation.set(self.shared.generation.get() + 1);
        *self.shared.handlers.borrow_mut() = handlers;
        self.shared.backend.set_tray_menu(self.shared.id, entries);
    }
}

impl Drop for TrayShared {
    fn drop(&mut self) {
        // The last copy of the icon is gone.
        self.remove();
        TRAYS.with(|trays| trays.borrow_mut().remove(&self.id));
    }
}

/// The icons go when the run ends, and are not shown again by the copies that are kept.
pub(crate) fn remove_all() {
    let all: Vec<Rc<TrayShared>> = TRAYS.with(|trays| {
        std::mem::take(&mut *trays.borrow_mut())
            .into_values()
            .filter_map(|shared| shared.upgrade())
            .collect()
    });

    for shared in all {
        shared.remove();
    }
}

/// The picture of an icon: the one that was given, within limits, and the blue dot where there is
/// none or it can't be read.
fn picture_of(icon: Option<ImageSource>) -> Arc<elg_render::display::Image> {
    if let Some(source) = icon {
        match source.decode(&ImageLimits::new(0, MAX_PICTURE_SIDE)) {
            Ok(picture) => return picture,
            Err(error) => log_warning(&format!("tray icon: {error}; a plain dot is shown")),
        }
    }

    default_picture()
}

/// A blue dot, 32 pixels across, with a soft edge.
pub fn default_picture() -> Arc<elg_render::display::Image> {
    const SIDE: u32 = 32;
    const RADIUS: f32 = 13.0;
    // 0x8AADF4.
    const COLOUR: [u8; 3] = [0x8A, 0xAD, 0xF4];

    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);

    for y in 0..SIDE {
        for x in 0..SIDE {
            let (dx, dy) = (x as f32 + 0.5 - 16.0, y as f32 + 0.5 - 16.0);
            let coverage = (RADIUS + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);

            rgba.extend_from_slice(&[
                COLOUR[0],
                COLOUR[1],
                COLOUR[2],
                (coverage * 255.0).round() as u8,
            ]);
        }
    }

    elg_render::display::Image::new(SIDE, SIDE, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn entries_are_numbered_from_1_in_order_with_a_submenu_after_the_entry_that_opens_it() {
        let (entries, handlers) = menu_entries(vec![
            TrayMenuItem::new("Pause", || {}),
            TrayMenuItem::separator(),
            TrayMenuItem::submenu(
                "More",
                vec![
                    TrayMenuItem::new("One", || {}),
                    TrayMenuItem::new("Two", || {}),
                ],
            ),
            TrayMenuItem::new("Quit", || {}),
        ]);

        assert_eq!(
            entries.iter().map(|e| e.id).collect::<Vec<_>>(),
            [1, 2, 3, 6]
        );

        let TrayEntryKind::Submenu(inner) = &entries[2].kind else {
            panic!("{:?}", entries[2]);
        };

        assert_eq!(inner.iter().map(|e| e.id).collect::<Vec<_>>(), [4, 5]);
        assert_eq!(entries[1].kind, TrayEntryKind::Separator);

        // A separator and a submenu have nothing to do.
        let mut with_handlers: Vec<u32> = handlers.keys().copied().collect();

        with_handlers.sort();

        assert_eq!(with_handlers, [1, 4, 5, 6]);
    }

    #[test]
    fn a_check_box_starts_as_it_was_made_and_its_handlers_are_those_of_its_id() {
        let state = Rc::new(Cell::new(None));
        let seen = state.clone();
        let (entries, mut handlers) = menu_entries(vec![
            TrayMenuItem::check_box("Sync", true, move |on| seen.set(Some(on))),
            TrayMenuItem::new("Off", || {}).enabled(false),
        ]);

        assert_eq!(entries[0].kind, TrayEntryKind::Check { checked: true });
        assert!(entries[0].enabled);
        assert!(!entries[1].enabled);

        (handlers.get_mut(&1).unwrap().toggled.as_mut().unwrap())(false);

        assert_eq!(state.get(), Some(false));
    }

    #[test]
    fn a_submenu_wins_over_a_check_and_a_missing_title_over_both() {
        let mut item = TrayMenuItem::submenu("More", vec![TrayMenuItem::new("One", || {})]);

        item.checked = Some(true);

        let mut nameless = TrayMenuItem::check_box("", true, |_| {});

        nameless.submenu = vec![TrayMenuItem::new("Inner", || {})];

        let (entries, handlers) = menu_entries(vec![item, nameless]);

        assert!(matches!(entries[0].kind, TrayEntryKind::Submenu(_)));
        assert_eq!(entries[1].kind, TrayEntryKind::Separator);
        assert!(!handlers.contains_key(&1));
        assert!(!handlers.contains_key(&3));
    }

    #[test]
    fn an_empty_menu_is_empty() {
        let (entries, handlers) = menu_entries(Vec::new());

        assert!(entries.is_empty() && handlers.is_empty());
    }
}
