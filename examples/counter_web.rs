//! The counter, in a page: `cargo xtask web counter_web --serve` builds it for the browser and
//! serves it. The page, `web/index.html`, loads the module this makes and calls `start`.
//!
//! The program is only for the browser; on any other target this file is empty.
#![cfg(target_arch = "wasm32")]

use elegance::prelude::*;
use elg_text::{FontDescription, FontLibrary, Weight};
use wasm_bindgen::prelude::*;

// Subsets of Noto Sans (SIL Open Font License 1.1) that cover the printable ASCII and a few
// punctuation marks. A page has no system fonts to read, so an app brings its own.
const REGULAR: &[u8] = include_bytes!("../crates/elg-text/tests/data/NotoSans-Regular-golden.ttf");
const BOLD: &[u8] = include_bytes!("../crates/elg-text/tests/data/NotoSans-Bold-golden.ttf");

#[component]
fn Counter() -> impl IntoView {
    let mut count = State::new(0);

    // A hyphen, not a minus sign: the font has no glyph for that.
    elg! {
        VStack(spacing: 16) {
            Text("{count}").font(.large_title)
            HStack(spacing: 8) {
                Button("-", move || count -= 1)
                Button("+", move || count += 1)
            }
        }
        .padding(24)
    }
}

/// The fonts of the page: the regular and the bold face of one family, which text is drawn with.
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

/// Runs the counter in the element of the page with the id `mount`.
#[wasm_bindgen]
pub async fn start(mount: String) -> Result<(), JsValue> {
    let app = App::new();

    app.set_fonts(fonts()?);
    app.window(WindowDesc::new("Counter").size(360, 280), Counter);

    app.into_inner()
        .run_web(&mount)
        .await
        .map_err(|error| JsValue::from_str(&error.to_string()))
}
