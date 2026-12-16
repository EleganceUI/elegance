//! The counter, in a page: `cargo xtask web counter_web --serve` builds it for the browser and
//! serves it. The page, `web/index.html`, loads the module this makes and calls `start`.
//!
//! The program is only for the browser; on any other target this file is empty.
#![cfg(target_arch = "wasm32")]

use elegance::prelude::*;
use wasm_bindgen::prelude::*;

#[component]
fn Counter() -> impl IntoView {
    let mut count = State::new(0);

    elg! {
        VStack(spacing: 16) {
            Text("{count}").font(.large_title)
            HStack(spacing: 8) {
                Button("−", move || count -= 1)
                Button("+", move || count += 1)
            }
        }
        .padding(24)
    }
}

/// Runs the counter in the element of the page with the id `mount`.
#[wasm_bindgen]
pub async fn start(mount: String) -> Result<(), JsValue> {
    let app = App::new();

    app.window(WindowDesc::new("Counter").size(360, 280), Counter);

    app.into_inner()
        .run_web(&mount)
        .await
        .map_err(|error| JsValue::from_str(&error.to_string()))
}
