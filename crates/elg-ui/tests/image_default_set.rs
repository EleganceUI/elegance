//! The default icon set: it changes what names without a set mean for the whole process, so this is
//! the only test that does it.

use elg_core::{Error, ErrorKind};
use elg_ui::{IconFont, IconNames, IconSetOptions, Image, register_icon_set, set_default_icon_set};
use std::panic::{AssertUnwindSafe, catch_unwind};

#[test]
fn the_default_set_is_where_names_without_a_set_are_looked_up() {
    register_icon_set("test-default", options("only-here e900\n")).expect("registered");

    let error = error_of(|| {
        Image::system("only-here");
    });

    assert_eq!(error.kind(), ErrorKind::Usage);

    set_default_icon_set("test-default");

    let _ = Image::system("only-here");

    set_default_icon_set("phosphor");
}

fn error_of(f: impl FnOnce()) -> Error {
    let payload = catch_unwind(AssertUnwindSafe(f)).expect_err("it panics");

    payload
        .downcast_ref::<Error>()
        .cloned()
        .expect("with an error")
}

fn options(names: &str) -> IconSetOptions {
    IconSetOptions {
        font: Some(IconFont::Data(std::sync::Arc::from(&[0u8, 1, 0, 0][..]))),
        names: IconNames::Text(names.to_owned()),
        ..IconSetOptions::default()
    }
}
