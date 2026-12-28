//! The checks that every backend of a database passes, in a window: `cargo xtask web database-checks --serve` runs them
//! on the IndexedDB of a browser, which no test of the workspace reaches, and
//! `cargo run -p eleganceui-examples --features database-checks --example database-checks` on SQLite.
//!
//! It says that they passed, or stops where one did not, with the reason in the console. They want databases that are
//! not there yet, so what an earlier run left has to be removed first: the data of the page in a browser.

use eleganceui::prelude::*;
use elg_platform::storage::database::checks;

#[component]
fn Checks() -> impl IntoView {
    let said = State::new("The checks are running".to_owned());

    elg! {
        Text("{said}").padding(24).task(move |task| {
            task.spawn_future(async move {
                checks::run().await;

                said.set("The checks passed".to_owned());
            });
        })
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.id("com.eleganceui.examples.database-checks");
    app.window(
        WindowDesc::new("Checks of the databases").size(420, 160),
        Checks,
    );
    app.run()
}
