//! Dynamic multi-window example: `cargo run -p eleganceui-examples --example multi-window`.
//!
//! Demonstrates opening secondary windows after `App::run()`, singleton open-or-focus via
//! `WindowHandle::is_open()` and `WindowHandle::focus()`, staggered window placement with
//! `WindowDesc::position()`, shared reactive state across windows, `AppKey` / `WindowKey`
//! environment access, `WindowHandle::on_close()` cleanup, and native/in-window menu bars.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone)]
struct SharedApp {
    count: State<i32>,
    note: State<String>,
    status: State<String>,
    open_notes: State<usize>,
    settings: State<Option<WindowHandle>>,
    next_note_id: Rc<Cell<u32>>,
    main_window: Rc<RefCell<Option<WindowRef>>>,
}

impl SharedApp {
    fn new() -> Self {
        Self {
            count: State::new(0),
            note: State::new(String::from("Shared across every open window")),
            status: State::new(String::from(
                "Ready. Open Settings or spawn Note windows below.",
            )),
            open_notes: State::new(0),
            settings: State::new(None),
            next_note_id: Rc::new(Cell::new(0)),
            main_window: Rc::new(RefCell::new(None)),
        }
    }

    fn open_or_focus_settings(&self, app: &AppHandle) {
        if let Some(existing) = self.settings.peek()
            && existing.is_open()
        {
            existing.focus();
            self.status
                .set("Focused existing Settings window".to_owned());

            return;
        }

        let desc = WindowDesc::new("Settings")
            .size(360, 260)
            .position(580, 120);

        match app.open_view(
            desc,
            SettingsWindow {
                shared: self.clone(),
            },
        ) {
            Ok(handle) => {
                let settings_slot = self.settings;
                let status = self.status;

                handle.on_close(move || {
                    settings_slot.set(None);
                    status.set("Closed Settings window".to_owned());
                });

                self.settings.set(Some(handle));
                self.status.set("Opened Settings window".to_owned());
            }
            Err(error) => {
                self.status.set(format!("Could not open Settings: {error}"));
            }
        }
    }

    fn open_note_window(&self, app: &AppHandle) {
        let id = self.next_note_id.get() + 1;

        self.next_note_id.set(id);

        let step = ((id - 1) % 6) as i32 * 36;
        let desc = WindowDesc::new(format!("Note #{id}"))
            .size(340, 250)
            .position(160 + step, 140 + step);

        match app.open_view(
            desc,
            NoteWindow {
                id,
                shared: self.clone(),
            },
        ) {
            Ok(handle) => {
                let mut open_notes = self.open_notes;
                let status = self.status;

                open_notes += 1;
                handle.on_close(move || {
                    open_notes.update(|n| *n = n.saturating_sub(1));
                    status.set(format!("Closed Note #{id}"));
                });

                self.status.set(format!("Opened Note #{id}"));
            }
            Err(error) => {
                self.status
                    .set(format!("Could not open Note #{id}: {error}"));
            }
        }
    }

    fn focus_main(&self) {
        if let Some(window) = self.main_window.borrow().as_ref() {
            window.focus();
            self.status.set("Focused Main window".to_owned());
        }
    }
}

struct MainWindow {
    shared: SharedApp,
}

impl Component for MainWindow {
    fn body(&self) -> impl IntoView {
        let app_env = Environment::<AppKey>::new();
        let window_env = Environment::<WindowKey>::new();

        *self.shared.main_window.borrow_mut() = Some(window_env.get());

        let mut count = self.shared.count;
        let note = self.shared.note;
        let status = self.shared.status;
        let open_notes = self.shared.open_notes;
        let settings = self.shared.settings;

        let open_note = {
            let shared = self.shared.clone();
            let app_env = app_env.clone();

            move || {
                if let Some(app) = app_env.get() {
                    shared.open_note_window(&app);
                }
            }
        };
        let open_settings = {
            let shared = self.shared.clone();
            let app_env = app_env.clone();

            move || {
                if let Some(app) = app_env.get() {
                    shared.open_or_focus_settings(&app);
                }
            }
        };

        let settings_button_label = move || {
            let is_open = settings.get().is_some_and(|handle| handle.is_open());

            if is_open {
                "Focus Settings".to_owned()
            } else {
                "Open Settings".to_owned()
            }
        };
        let summary = move || {
            let multi = app_env
                .get()
                .is_some_and(|app| app.supports_multiple_windows());
            let settings_state = if settings.get().is_some_and(|handle| handle.is_open()) {
                "open"
            } else {
                "closed"
            };
            let notes = open_notes.get();

            if multi {
                format!("Settings: {settings_state} | Open notes: {notes}")
            } else {
                "Single-window platform: secondary windows are unavailable".to_owned()
            }
        };

        elg! {
            VStack(spacing: 16, alignment: .leading) {
                Text("Multi-Window Demo").font(.title)
                Text(summary).foreground_style(.secondary)

                Separator()

                HStack(spacing: 12) {
                    Text("Shared counter:")
                    Button("−", move || count -= 1)
                    Text("{count}").font(.title2)
                    Button("+", move || count += 1)
                }

                VStack(spacing: 6, alignment: .leading) {
                    Text("Shared note:").foreground_style(.secondary)
                    TextField("Type something…", note)
                }

                HStack(spacing: 10) {
                    Button("New Note Window", open_note)
                    Button(Text(settings_button_label), open_settings)
                }

                Spacer()

                Text("{status}")
                    .font(.caption)
                    .foreground_style(.secondary)
            }
            .padding(24)
        }
    }
}

struct SettingsWindow {
    shared: SharedApp,
}

impl Component for SettingsWindow {
    fn body(&self) -> impl IntoView {
        let window_env = Environment::<WindowKey>::new();
        let mut count = self.shared.count;
        let note = self.shared.note;

        let focus_main = {
            let shared = self.shared.clone();

            move || shared.focus_main()
        };
        let close_self = move || window_env.get().close();

        elg! {
            VStack(spacing: 14, alignment: .leading) {
                Text("Settings").font(.title2)
                Text("Singleton window: clicking Open/Focus Settings in Main brings this window to the front.")
                    .foreground_style(.secondary)

                HStack(spacing: 10) {
                    Text("Shared counter: {count}")
                    Button("+10", move || count += 10)
                    Button("Reset", move || count.set(0))
                }

                Text("Shared note: {note}")
                    .foreground_style(.secondary)

                Spacer()

                HStack(spacing: 10) {
                    Button("Focus Main", focus_main)
                    Spacer()
                    Button("Close", close_self)
                }
            }
            .padding(20)
        }
    }
}

struct NoteWindow {
    id: u32,
    shared: SharedApp,
}

impl Component for NoteWindow {
    fn body(&self) -> impl IntoView {
        let window_env = Environment::<WindowKey>::new();
        let local_draft = State::new(format!("Local state owned by Note #{}", self.id));
        let mut count = self.shared.count;
        let note = self.shared.note;
        let heading = format!("Note #{}", self.id);

        let focus_main = {
            let shared = self.shared.clone();

            move || shared.focus_main()
        };
        let close_self = move || window_env.get().close();

        elg! {
            VStack(spacing: 12, alignment: .leading) {
                Text(heading).font(.title2)
                Text("Shared counter: {count} | Shared note: {note}")
                    .foreground_style(.secondary)

                TextField("Window-local text…", local_draft)

                HStack(spacing: 8) {
                    Button("Shared +1", move || count += 1)
                    Button("Focus Main", focus_main)
                    Spacer()
                    Button("Close", close_self)
                }
            }
            .padding(20)
        }
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();
    let shared = SharedApp::new();
    let app_handle = app.handle();

    let new_note_menu = {
        let shared = shared.clone();
        let app_handle = app_handle.clone();

        move || shared.open_note_window(&app_handle)
    };
    let settings_menu = {
        let shared = shared.clone();

        move || shared.open_or_focus_settings(&app_handle)
    };

    app.menu_bar(vec![
        MenuBarItem::new("File").submenu([
            MenuBarItem::new("New Note Window")
                .shortcut(KeyboardShortcut::primary(Key::Letter('N')))
                .action(new_note_menu),
            MenuBarItem::new("Settings…")
                .shortcut(KeyboardShortcut::primary(Key::Symbol(',')))
                .action(settings_menu),
            MenuBarItem::separator(),
            MenuBarItem::of_role(MenuRole::CloseWindow),
            MenuBarItem::of_role(MenuRole::Quit),
        ]),
    ]);

    app.window(
        WindowDesc::new("Multi-Window Demo")
            .size(460, 320)
            .position(80, 100),
        MainWindow { shared },
    );

    app.run()
}
