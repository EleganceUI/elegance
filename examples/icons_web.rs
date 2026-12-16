//! A page with icons, for the browser: `cargo xtask web icons_web --serve`. The fonts of the icons
//! are not in the program; the page fetches them when the first icon is made, and they appear when
//! they have come. On other targets this file is empty.
#![cfg(target_arch = "wasm32")]

use elegance::prelude::*;
use wasm_bindgen::prelude::*;

#[component]
fn Icons() -> impl IntoView {
    elg! {
        VStack(spacing: 16) {
            Text("Icons").font(.large_title)
            HStack(spacing: 12) {
                Image("star")
                Image("heart")
                Image("house")
            }
            .font(.large_title)
            Label("Star", Image::system("star"))
        }
        .padding(24)
    }
}

/// Runs the page in the element of the page with the id `mount`.
#[wasm_bindgen]
pub async fn start(mount: String) -> Result<(), JsValue> {
    let app = App::new();

    app.window(WindowDesc::new("Icons").size(360, 280), Icons);

    app.into_inner()
        .run_web(&mount)
        .await
        .map_err(|error| JsValue::from_str(&error.to_string()))
}
