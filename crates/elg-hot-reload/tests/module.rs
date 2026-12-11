//! What `module!` makes: the entry a module exports, as an app reads it.

use elg_hot_reload::abi::{ABI_VERSION, ModuleEntry};
use elg_hot_reload::{BUILD_ID, Refusal, check_header, layout_hash};
use elg_ui::{IntoView, Text};

fn root() -> impl IntoView {
    Text::new("root")
}

fn first() -> impl IntoView {
    Text::new("first")
}

fn second() -> impl IntoView {
    Text::new("second")
}

elg_hot_reload::module!(
    root,
    app_hash = layout_hash!(u32, u64),
    previews: ["First" => first, "Second one" => second]
);

fn entry() -> &'static ModuleEntry {
    // SAFETY: the entry was made by `module!` above, in this program, and is never freed.
    unsafe { &*elg_module_entry() }
}

#[test]
fn the_entry_has_a_header_that_an_app_of_this_build_accepts() {
    let header = entry().header;

    assert_eq!(header.abi, ABI_VERSION);
    assert_eq!(header.build_id, BUILD_ID);
    assert_eq!(header.token, elg_core::process_token());
    assert_eq!(header.app_hash, layout_hash!(u32, u64));
    assert_eq!(header.size as usize, size_of::<ModuleEntry>());
    assert_eq!(check_header(&header, layout_hash!(u32, u64)), Ok(()));
    assert_eq!(
        check_header(&header, layout_hash!(u64)),
        Err(Refusal::OtherTypes)
    );
}

#[test]
fn the_same_entry_is_given_each_time() {
    assert!(std::ptr::eq(elg_module_entry(), elg_module_entry()));
}

#[test]
fn the_root_and_the_previews_are_there_with_their_names_and_places() {
    let entry = entry();

    assert!(entry.root.is_some());
    assert_eq!(entry.previews_len, 2);

    // SAFETY: the previews are `previews_len` entries of a static of this program.
    let previews = unsafe { std::slice::from_raw_parts(entry.previews, entry.previews_len) };

    // SAFETY: made by `module!` here.
    let names: Vec<String> = previews.iter().map(|p| unsafe { p.name() }).collect();

    assert_eq!(names, ["First", "Second one"]);
    // SAFETY: as above.
    assert!(unsafe { previews[0].file() }.ends_with("module.rs"));
    assert!(previews[0].line > 0);

    // The views are made when they are asked for.
    let _ = (previews[0].body)();
    let _ = (entry.root.expect("a root"))();
}
