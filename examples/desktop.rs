//! The services of the desktop, to try on each system: `cargo run -p eleganceui-examples --example desktop`. Dialogs
//! for files, a notification, the badge and the bar of progress on the app's icon, and an icon in the tray.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::files::{OpenFilesOptions, SaveFileOptions, choose_files, choose_save_file};
use eleganceui::platform::{
    Notification, ProgressState, TrayIcon, TrayIconOptions, TrayMenuItem, notify, set_badge,
    set_progress,
};
use eleganceui::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

#[component]
fn Desktop() -> impl IntoView {
    let said = State::new(String::from("Nothing yet"));
    let mut count = State::new(0);
    let tray: Rc<RefCell<Option<TrayIcon>>> = Rc::default();

    let open = move || {
        choose_files(
            OpenFilesOptions {
                multiple: true,
                ..Default::default()
            },
            move |files| said.set(format!("Chose {files:?}")),
        )
    };
    let save = move || {
        choose_save_file(
            SaveFileOptions {
                name: "Untitled.txt".to_owned(),
                ..Default::default()
            },
            move |file| said.set(format!("Save to {file:?}")),
        )
    };
    let tell = move || {
        notify(
            Notification::new("Elegance", "A notification from the desktop example")
                .on_click(move || said.set("The notification was clicked".to_owned())),
        )
    };
    let badge = move || {
        count += 1;
        set_badge(Some(&count.get().to_string()));
    };
    let toggle_tray = move || {
        let mut tray = tray.borrow_mut();

        if tray.take().is_none() {
            let icon = TrayIcon::new(TrayIconOptions {
                tooltip: "Elegance".to_owned(),
                menu: vec![
                    TrayMenuItem::new("Say hello", move || {
                        said.set("Hello from the tray".to_owned())
                    }),
                    TrayMenuItem::check_box("Checked", true, move |on| {
                        said.set(format!("Checked: {on}"))
                    }),
                    TrayMenuItem::separator(),
                    TrayMenuItem::submenu(
                        "More",
                        vec![TrayMenuItem::new("Inside", move || {
                            said.set("Inside".to_owned())
                        })],
                    ),
                ],
                ..Default::default()
            });

            *tray = icon.ok();
        }
    };

    elg! {
        VStack(spacing: 12) {
            Text("{said}")
            HStack(spacing: 8) {
                Button("Open files…", open)
                Button("Save…", save)
                Button("Notify", tell)
            }
            HStack(spacing: 8) {
                Button("Badge +1", badge)
                Button("No badge", move || set_badge(None))
                Button("Tray icon", toggle_tray)
            }
            HStack(spacing: 8) {
                Button("30 %", || set_progress(Some(0.3), ProgressState::Normal))
                Button("70 % paused", || set_progress(Some(0.7), ProgressState::Paused))
                Button("Error", || set_progress(Some(0.5), ProgressState::Error))
                Button("Busy", || set_progress(None, ProgressState::Indeterminate))
                Button("No bar", || set_progress(None, ProgressState::Normal))
            }
        }
        .padding(24)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(WindowDesc::new("Desktop").size(560, 240), Desktop);
    app.run()
}
