//! A module that is a real library, built against the framework library and loaded into a program that
//! links the same one: what it makes is shown by the host, and a load makes it again.

// The framework is the library that the module links too, and not a copy of it.
extern crate elegance_dylib;

use elegance::{EnvironmentValues, Mount, TreeRef};
use elg_hot_reload::{Change, HotReload, HotReloadOptions, HotReloadShow, HotReloadStatus, Loader};
use std::path::PathBuf;
use std::process::Command;

/// Builds the module of the examples, and says where its library is.
fn example_module() -> PathBuf {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "-p", "elegance-examples", "--example", "views"])
        .status()
        .expect("cargo runs");

    assert!(status.success(), "the example module did not build");

    // The test is in `target/<profile>/deps`, and the library of an example is in
    // `target/<profile>/examples`.
    let profile = std::env::current_exe()
        .expect("the test's own path")
        .parent()
        .and_then(|deps| deps.parent())
        .expect("the folder of the profile")
        .to_owned();

    profile.join("examples").join(format!(
        "{}views{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    ))
}

#[test]
fn a_module_that_is_a_library_has_its_root_and_its_previews_and_makes_views_of_the_framework() {
    let mut loader = Loader::new();
    let module = loader
        .load(&example_module(), 0)
        .expect("the module is accepted by a program of the same build");

    assert!(module.has_root());

    let names: Vec<&str> = module
        .previews()
        .iter()
        .map(|preview| preview.name.as_str())
        .collect();

    assert_eq!(names, ["Hello", "A longer text"]);

    // The view is made by the module's code and is mounted by this program's: one copy of the
    // framework, which is what makes that sound.
    let tree = TreeRef::new();
    let view = module.root().expect("a root");
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());

    assert_eq!(tree.children(mount.root()).len(), 1);

    // The action that the module's view queued is in the queue that this program runs: the
    // reactive runtime is one, and not a copy in each.
    assert_eq!(appeared(&module), 0);

    elg_reactive::run_lifecycle_actions();

    assert_eq!(appeared(&module), 1);
}

/// How many times the module says that its root appeared.
fn appeared(module: &elg_hot_reload::Module) -> u32 {
    // SAFETY: the symbol is the one that the example module exports, with this signature.
    unsafe {
        let appeared = module
            .library()
            .get::<unsafe extern "C" fn() -> u32>(b"example_appeared")
            .expect("the counter of the module");

        appeared()
    }
}

#[test]
fn a_host_that_loads_the_library_shows_the_module_and_loads_it_again_as_a_new_load() {
    let options = HotReloadOptions {
        show: HotReloadShow::Previews,
        ..HotReloadOptions::new(example_module())
    };
    let host = HotReload::with(options, elg_hot_reload::load_from_files(), false);

    // Loaded when the host is made, as the file is there.
    assert!(matches!(host.status(), HotReloadStatus::Reloaded(_)));

    let tree = TreeRef::new();
    let _mount = Mount::new(&tree, &host.view(), EnvironmentValues::new());

    host.found(Change::Module);
    host.tick();

    assert!(matches!(host.status(), HotReloadStatus::Reloaded(_)));
}
