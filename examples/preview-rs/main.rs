// Preview: a component shown on its own, with sample data, and the whole app. The previews of the bindings were
// found by a host (`cargo elegance preview`); here they are a window of their own, and what reloads it
// as you edit is hot patching:
//
//   cargo run --example preview-rs                       the app
//   cargo run --example preview-rs -- previews           the previews of components/profile_card.rs
//   dx serve --hot-patch --example preview-rs [-- previews]   either one, patched as you edit

mod components;
mod root;

use std::process::ExitCode;

use elegance::prelude::*;

fn main() -> Result<ExitCode, Error> {
    let previews = std::env::args().nth(1).as_deref() == Some("previews");
    let window = WindowDesc::new("Preview").size(760, 560);

    if previews {
        App::new().window(window, components::Previews).run()
    } else {
        App::new().window(window, root::Root).run()
    }
}
