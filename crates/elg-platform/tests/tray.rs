//! The tray icon against a backend that is made up: what it is given, and that what happens to it
//! reaches the app on the UI thread.

use elg_core::ErrorKind;
use elg_core::ui_tasks::run_ui_tasks;
use elg_platform::desktop::{
    DesktopBackend, ImageSource, TrayConfig, TrayEntry, TrayEntryKind, TrayEvent, TrayEvents,
    TrayIcon, TrayIconOptions, TrayId, TrayMenuItem, begin_session, end_session,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

static TURN: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct Fake {
    created: Mutex<Vec<(TrayId, TrayConfig)>>,
    events: Mutex<Option<TrayEvents>>,
    tooltips: Mutex<Vec<String>>,
    menus: Mutex<Vec<Vec<TrayEntry>>>,
    removed: Mutex<Vec<TrayId>>,
}

impl DesktopBackend for Fake {
    fn create_tray(&self, id: TrayId, config: TrayConfig, events: TrayEvents) {
        self.created.lock().unwrap().push((id, config));
        *self.events.lock().unwrap() = Some(events);
    }

    fn set_tray_tooltip(&self, _: TrayId, tooltip: String) {
        self.tooltips.lock().unwrap().push(tooltip);
    }

    fn set_tray_menu(&self, _: TrayId, menu: Vec<TrayEntry>) {
        self.menus.lock().unwrap().push(menu);
    }

    fn remove_tray(&self, id: TrayId) {
        self.removed.lock().unwrap().push(id);
    }
}

impl Fake {
    /// The system says an entry was chosen, from another thread.
    fn choose(&self, entry: u32, checked: Option<bool>) {
        let events = self.events.lock().unwrap().clone().expect("a tray");

        std::thread::spawn(move || events(TrayEvent { entry, checked }))
            .join()
            .unwrap();
    }
}

struct Session {
    fake: Arc<Fake>,
    ended: bool,
    _turn: std::sync::MutexGuard<'static, ()>,
}

impl Session {
    fn begin() -> Self {
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let fake = Arc::new(Fake::default());

        run_ui_tasks();
        begin_session(fake.clone());

        Self {
            fake,
            ended: false,
            _turn: turn,
        }
    }

    fn end(&mut self) {
        end_session();
        self.ended = true;
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.ended {
            end_session();
        }

        run_ui_tasks();
    }
}

fn png(side: u32) -> Vec<u8> {
    use image::{ExtendedColorType, ImageEncoder};

    let mut file = Vec::new();

    image::codecs::png::PngEncoder::new(&mut file)
        .write_image(
            &vec![255; (side * side * 4) as usize],
            side,
            side,
            ExtendedColorType::Rgba8,
        )
        .unwrap();

    file
}

#[test]
fn an_icon_is_not_made_while_no_app_runs_or_off_the_ui_thread() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let refused = TrayIcon::new(TrayIconOptions::default())
        .err()
        .expect("an error");

    assert_eq!(refused.kind(), ErrorKind::Usage);
}

#[test]
fn an_icon_is_made_with_the_picture_the_tooltip_and_the_menu_as_entries() {
    let session = Session::begin();
    let icon = TrayIcon::new(TrayIconOptions {
        icon: Some(ImageSource::data(png(64))),
        tooltip: "Sync".to_owned(),
        menu: vec![TrayMenuItem::new("Pause", || {}), TrayMenuItem::separator()],
    })
    .unwrap();
    let created = session.fake.created.lock().unwrap();
    let (_, config) = &created[0];

    assert_eq!((config.picture.width, config.picture.height), (64, 64));
    assert_eq!(config.tooltip, "Sync");
    assert_eq!(config.menu.len(), 2);
    assert_eq!(config.menu[1].kind, TrayEntryKind::Separator);

    drop(created);
    icon.set_tooltip("Paused");
    icon.set_menu(vec![TrayMenuItem::new("Resume", || {})]);

    assert_eq!(*session.fake.tooltips.lock().unwrap(), ["Paused"]);
    assert_eq!(session.fake.menus.lock().unwrap()[0][0].title, "Resume");
}

#[test]
fn no_icon_and_one_that_cannot_be_read_are_a_blue_dot() {
    let session = Session::begin();
    let _plain = TrayIcon::new(TrayIconOptions::default()).unwrap();
    let _broken = TrayIcon::new(TrayIconOptions {
        icon: Some(ImageSource::data(vec![1, 2, 3])),
        ..TrayIconOptions::default()
    })
    .unwrap();
    let created = session.fake.created.lock().unwrap();

    for (_, config) in created.iter() {
        assert_eq!((config.picture.width, config.picture.height), (32, 32));

        // Clear in the corner, blue and opaque at the middle.
        assert_eq!(config.picture.rgba[3], 0);

        let middle = (16 * 32 + 16) * 4;

        assert_eq!(
            &config.picture.rgba[middle..middle + 4],
            [0x8A, 0xAD, 0xF4, 255]
        );
    }
}

#[test]
fn a_chosen_entry_runs_its_action_on_the_ui_thread_and_a_check_box_is_told_its_new_state() {
    let session = Session::begin();
    let log = Rc::new(RefCell::new(Vec::new()));
    let (action, toggled) = (log.clone(), log.clone());
    let _icon = TrayIcon::new(TrayIconOptions {
        menu: vec![
            TrayMenuItem::new("Pause", move || {
                action.borrow_mut().push("pause".to_owned())
            }),
            TrayMenuItem::check_box("Sync", true, move |on| {
                toggled.borrow_mut().push(format!("sync {on}"))
            }),
        ],
        ..TrayIconOptions::default()
    })
    .unwrap();

    session.fake.choose(1, None);
    session.fake.choose(2, Some(false));

    // Chosen from another thread, and not run until the UI thread runs its tasks.
    assert!(log.borrow().is_empty());

    run_ui_tasks();

    assert_eq!(*log.borrow(), ["pause", "sync false"]);

    // And again: an entry can be chosen more than once.
    session.fake.choose(1, None);
    run_ui_tasks();

    assert_eq!(log.borrow().len(), 3);

    // One that is not an entry is nothing.
    session.fake.choose(99, None);
    run_ui_tasks();

    assert_eq!(log.borrow().len(), 3);
}

#[test]
fn an_action_can_change_the_menu_it_is_in_and_the_new_menu_is_what_is_chosen_from() {
    let session = Session::begin();
    let icon = Rc::new(RefCell::new(None::<TrayIcon>));
    let runs = Rc::new(Cell::new(0));
    let (held, counted) = (icon.clone(), runs.clone());
    let made = TrayIcon::new(TrayIconOptions {
        menu: vec![TrayMenuItem::new("Replace", move || {
            counted.set(counted.get() + 1);

            let again = counted.clone();

            held.borrow()
                .as_ref()
                .unwrap()
                .set_menu(vec![TrayMenuItem::new("Replaced", move || {
                    again.set(again.get() + 10)
                })]);
        })],
        ..TrayIconOptions::default()
    })
    .unwrap();

    *icon.borrow_mut() = Some(made);

    session.fake.choose(1, None);
    run_ui_tasks();

    assert_eq!(runs.get(), 1);

    // Entry 1 is now what the new menu says, and not what it was.
    session.fake.choose(1, None);
    run_ui_tasks();

    assert_eq!(runs.get(), 11);

    // The icon holds a closure that holds the icon: break it before the end.
    icon.borrow_mut().take();
}

#[test]
fn the_last_copy_of_an_icon_removes_it_and_the_end_of_the_run_removes_those_that_are_kept() {
    let mut session = Session::begin();
    let first = TrayIcon::new(TrayIconOptions::default()).unwrap();
    let copy = first.clone();
    let kept = TrayIcon::new(TrayIconOptions::default()).unwrap();
    let ids: Vec<TrayId> = session
        .fake
        .created
        .lock()
        .unwrap()
        .iter()
        .map(|c| c.0)
        .collect();

    drop(first);

    assert!(
        session.fake.removed.lock().unwrap().is_empty(),
        "a copy is left"
    );

    drop(copy);

    assert_eq!(*session.fake.removed.lock().unwrap(), [ids[0]]);

    session.end();

    // The one that was kept was removed by the end of the run, once, and is inert.
    assert_eq!(*session.fake.removed.lock().unwrap(), [ids[0], ids[1]]);

    kept.set_tooltip("late");
    kept.set_menu(vec![TrayMenuItem::separator()]);
    drop(kept);

    assert!(session.fake.tooltips.lock().unwrap().is_empty());
    assert!(session.fake.menus.lock().unwrap().is_empty());
    assert_eq!(session.fake.removed.lock().unwrap().len(), 2);
}
