//! Loading modules: what the loader refuses, that each load is a copy of its own, and that nothing
//! that was loaded goes away. The modules are built here with the compiler, from a few lines each:
//! they make an entry with the numbers that a test chooses, and have nothing of Elegance in them.

use elg_hot_reload::abi::{ABI_VERSION, MAGIC, ModuleEntry};
use elg_hot_reload::{BUILD_ID, LoadError, Loader, Refusal};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The numbers a module says of itself.
#[derive(Clone, Copy)]
struct Numbers {
    magic: u64,
    abi: u32,
    size: u32,
    build_id: u64,
    token: u64,
    app_hash: u64,
}

impl Numbers {
    /// What a module built for this program says.
    fn good() -> Self {
        Self {
            magic: MAGIC,
            abi: ABI_VERSION,
            size: size_of::<ModuleEntry>() as u32,
            build_id: BUILD_ID,
            token: elg_core::process_token(),
            app_hash: 0,
        }
    }
}

fn folder() -> PathBuf {
    let folder = std::env::temp_dir().join(format!("elg-loader-test-{}", std::process::id()));

    std::fs::create_dir_all(&folder).unwrap();

    folder
}

/// Builds a module that says `numbers` of itself, in a file called `name`.
fn build(name: &str, numbers: Numbers, with_entry: bool) -> PathBuf {
    let directory = folder();
    let source = directory.join(format!("{name}.rs"));
    let library = directory.join(format!(
        "{}{name}{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    ));
    let entry = if with_entry {
        format!(
            r#"
            #[repr(C)] pub struct Header {{ magic: u64, abi: u32, size: u32, build_id: u64, token: u64, app_hash: u64 }}
            #[repr(C)] pub struct Entry {{ header: Header, root: usize, previews: usize, previews_len: usize }}
            static ENTRY: Entry = Entry {{
                header: Header {{ magic: {}, abi: {}, size: {}, build_id: {}, token: {}, app_hash: {} }},
                root: 0, previews: 0, previews_len: 0,
            }};
            #[unsafe(no_mangle)] pub extern "C" fn elg_module_entry() -> *const Entry {{ &ENTRY }}
            "#,
            numbers.magic,
            numbers.abi,
            numbers.size,
            numbers.build_id,
            numbers.token,
            numbers.app_hash
        )
    } else {
        String::new()
    };

    std::fs::write(
        &source,
        format!(
            r#"{entry}
            static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            #[unsafe(no_mangle)] pub extern "C" fn elg_test_bump() -> u32 {{
                COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
            }}
            "#
        ),
    )
    .unwrap();

    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let status = Command::new(compiler)
        .args(["--edition", "2024", "--crate-type", "cdylib", "-o"])
        .arg(&library)
        .arg(&source)
        .status()
        .expect("the compiler runs");

    assert!(status.success(), "the module {name} did not build");

    library
}

fn bump(module: &elg_hot_reload::Module) -> u32 {
    // SAFETY: the symbol is the one that `build` makes, with the signature it has.
    unsafe {
        let bump = module
            .library()
            .get::<unsafe extern "C" fn() -> u32>(b"elg_test_bump")
            .expect("the counter");

        bump()
    }
}

fn load(path: &Path, app_hash: u64) -> Result<elg_hot_reload::Module, LoadError> {
    Loader::new().load(path, app_hash)
}

#[test]
fn a_module_that_says_what_this_program_says_is_loaded_and_has_nothing_in_it() {
    let path = build("good", Numbers::good(), true);
    let module = load(&path, 0).expect("a module");

    assert!(!module.has_root());
    assert!(module.previews().is_empty());
    assert!(module.root().is_none());
}

#[test]
fn what_is_wrong_with_the_numbers_of_a_module_is_said_before_anything_else_of_it_is_read() {
    let wrong = |change: fn(&mut Numbers)| {
        let mut numbers = Numbers::good();

        change(&mut numbers);

        numbers
    };
    let refusal = |name: &str, numbers: Numbers| match load(&build(name, numbers, true), 0) {
        Err(LoadError::Refused(refusal)) => refusal,
        other => panic!("{name}: {:?}", other.err()),
    };

    assert_eq!(
        refusal("magic", wrong(|n| n.magic = 1)),
        Refusal::NotAModule
    );
    assert_eq!(
        refusal("abi", wrong(|n| n.abi = ABI_VERSION + 1)),
        Refusal::OtherInterface {
            module: ABI_VERSION + 1,
            app: ABI_VERSION
        }
    );
    assert!(matches!(
        refusal("size", wrong(|n| n.size = 16)),
        Refusal::EntryTooSmall { module: 16, .. }
    ));
    assert_eq!(
        refusal("build", wrong(|n| n.build_id ^= 1)),
        Refusal::OtherBuild
    );
    assert_eq!(
        refusal("token", wrong(|n| n.token ^= 1)),
        Refusal::OtherCopy
    );
}

#[test]
fn the_types_must_agree_when_both_sides_have_a_hash() {
    let mut numbers = Numbers::good();

    numbers.app_hash = 7;

    let path = build("hash", numbers, true);

    assert!(load(&path, 7).is_ok());
    assert!(load(&path, 0).is_ok());
    assert!(matches!(
        load(&path, 8),
        Err(LoadError::Refused(Refusal::OtherTypes))
    ));
}

#[test]
fn a_library_that_is_not_a_module_has_no_entry_and_a_file_that_is_not_a_library_does_not_open() {
    let path = build("plain", Numbers::good(), false);

    assert!(matches!(load(&path, 0), Err(LoadError::NoEntry)));

    let text = folder().join("not-a-library.so");

    std::fs::write(&text, b"hello").unwrap();

    assert!(matches!(load(&text, 0), Err(LoadError::Open(_))));
    assert!(matches!(
        load(&folder().join("missing.so"), 0),
        Err(LoadError::Missing(_))
    ));
}

#[test]
fn each_load_is_a_copy_of_its_own_with_its_own_statics_and_the_old_one_still_works() {
    let path = build("twice", Numbers::good(), true);
    let mut loader = Loader::new();
    let first = loader.load(&path, 0).expect("the first");

    assert_eq!(bump(&first), 1);
    assert_eq!(bump(&first), 2);

    // The file is built again: the next load is another copy, in which the counter starts again.
    let second = loader.load(&path, 0).expect("the second");

    assert_ne!(first.copy(), second.copy());
    assert!(first.copy().starts_with(loader.folder()));
    assert_eq!(bump(&second), 1);

    // What the first made is still there to be called, and has its own count.
    assert_eq!(bump(&first), 3);
}

#[test]
fn a_module_stays_loaded_when_its_loader_and_its_copy_are_gone() {
    let path = build("stays", Numbers::good(), true);
    let mut loader = Loader::new();
    let module = loader.load(&path, 0).expect("a module");
    let copy = module.copy().to_owned();

    assert_eq!(bump(&module), 1);

    drop(loader);

    assert!(
        !copy.exists(),
        "the folder of the copies goes with the loader"
    );
    assert_eq!(bump(&module), 2, "what was mapped is still mapped");
}
