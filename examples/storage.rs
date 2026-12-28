//! What an app saves: `cargo run -p eleganceui-examples --example storage`, and in a browser
//! `cargo xtask web storage --serve`.
//!
//! The first counter is saved (`storage::kv`): it goes on where it was when the app runs again. The second is the
//! session's (`storage::session`): it is gone when the app was closed, and in a browser it is there after the page is
//! loaded again and not in another tab. The secret is in the keychain of the system (`storage::secure`), and in a
//! cookie in a browser. The number of the run in the title is read before the app runs.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;
use eleganceui::storage::{self, KeyValueStore, SecretError};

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

/// A secret, and whether there is one. The storage of secrets answers later: a keychain can ask the person first.
#[component]
fn SavedSecret() -> impl IntoView {
    let shown = State::new("Looking for a secret".to_owned());
    // What the person asked for: to keep one or to have none.
    let kept = State::new(None);

    elg! {
        HStack(spacing: 12) {
            Text("{shown}")
            Button("Keep one", move || kept.set(Some(true)))
            Button("Forget it", move || kept.set(Some(false)))
        }
        .task_id(kept, move |task| {
            let kept = kept.get();

            task.spawn_future(async move {
                let found = keep_secret(kept).await;

                shown.set(match found {
                    Ok(true) => "There is a secret".to_owned(),
                    Ok(false) => "There is no secret".to_owned(),
                    Err(error) => error.to_string(),
                });
            });
        })
    }
}

/// Saves or removes the secret where that was asked for, and says whether there is one.
async fn keep_secret(kept: Option<bool>) -> Result<bool, SecretError> {
    let secure = storage::secure();

    match kept {
        Some(true) => secure.set("token", "a token of a server").await?,
        Some(false) => secure.remove("token").await?,
        None => {}
    }

    Ok(secure.get("token").await?.is_some())
}

#[component]
fn Storage() -> impl IntoView {
    let failure = State::new(String::new());

    elg! {
        VStack(spacing: 16) {
            SavedCounter(title: "Saved".to_owned(), store: storage::kv(), failure: failure)
            SavedCounter(title: "This session".to_owned(), store: storage::session(), failure: failure)
            SavedSecret()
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
        WindowDesc::new(format!("Storage, run {runs}")).size(520, 300),
        Storage,
    );
    app.run()
}
