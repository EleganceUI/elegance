//! What an app saves: `cargo run -p eleganceui-examples --example storage`, and in a browser
//! `cargo xtask web storage --serve`.
//!
//! The first counter is saved (`storage::kv`): it goes on where it was when the app runs again. The second is the
//! session's (`storage::session`): it is gone when the app was closed, and in a browser it is there after the page is
//! loaded again and not in another tab. How often the app was started is read and saved before it runs.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;
use eleganceui::storage::{self, KeyValueStore};

/// A number that is saved in `store` as it changes.
#[component]
fn SavedCounter(title: String, store: KeyValueStore, failure: State<String>) -> impl IntoView {
    let mut count = State::new(0_i64);

    match store.get("count") {
        Ok(saved) => count.set(saved.unwrap_or(0)),
        Err(error) => failure.set(error.to_string()),
    }

    let add = move || {
        count += 1;

        failure.set(match store.set("count", count.get()) {
            Ok(()) => String::new(),
            Err(error) => error.to_string(),
        });
    };

    elg! {
        HStack(spacing: 12) {
            Text("{title}: {count}").font(.title2)
            Button("Add one", add)
        }
    }
}

#[component]
fn Storage() -> impl IntoView {
    let failure = State::new(String::new());

    elg! {
        VStack(spacing: 16) {
            SavedCounter(title: "Saved".to_owned(), store: storage::kv(), failure: failure)
            SavedCounter(title: "This session".to_owned(), store: storage::session(), failure: failure)
            Text("{failure}").foreground_style(.secondary)
        }
        .padding(24)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.id("com.eleganceui.examples.storage");

    let kv = storage::kv();
    let runs = kv.get::<i64>("runs").ok().flatten().unwrap_or(0) + 1;

    // A storage that is full or blocked does not keep the app from running.
    if let Err(error) = kv.set("runs", runs) {
        eprintln!("{error}");
    }

    app.window(
        WindowDesc::new(format!("Storage, run {runs}")).size(420, 260),
        Storage,
    );
    app.run()
}
