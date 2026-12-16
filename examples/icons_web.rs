//! A page with icons, for the browser: `cargo xtask web icons_web --serve`. The fonts of the icons
//! are not in the program; the page fetches them when the first icon is made, and they appear when
//! they have come. On other targets this file is empty.
#![cfg(target_arch = "wasm32")]

use elegance::prelude::*;
use elg_text::{FontDescription, FontLibrary, Weight};
use wasm_bindgen::prelude::*;

const REGULAR: &[u8] = include_bytes!("../crates/elg-text/tests/data/NotoSans-Regular-golden.ttf");
const BOLD: &[u8] = include_bytes!("../crates/elg-text/tests/data/NotoSans-Bold-golden.ttf");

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

fn fonts() -> Result<Fonts, JsValue> {
    let mut library = FontLibrary::new();

    for (bytes, weight) in [(REGULAR, 400), (BOLD, 700)] {
        let description = FontDescription {
            family: "System".into(),
            weight: Weight(weight),
            italic: false,
        };

        library
            .register(bytes, 0, description)
            .map_err(|error| JsValue::from_str(&error.to_string()))?;
    }

    Ok(Fonts::with_icons(library, "System"))
}

/// Runs the page in the element of the page with the id `mount`.
#[wasm_bindgen]
pub async fn start(mount: String) -> Result<(), JsValue> {
    let app = App::new();

    app.set_fonts(fonts()?);
    app.window(WindowDesc::new("Icons").size(360, 280), Icons);

    app.into_inner()
        .run_web(&mount)
        .await
        .map_err(|error| JsValue::from_str(&error.to_string()))
}
