//! Loading a module: the file is copied and the copy is loaded, so that the file can be built again
//! while a module of it runs; what it says is checked before anything of it is used.
//!
//! A module is never unloaded. What a module made (a closure that something holds, a timer, a task
//! that was posted) has code in it that must stay mapped for as long as it can be called, and that is
//! not known: leaving every module mapped until the process ends makes a whole class of faults
//! impossible, and costs the memory of each module that was loaded.

use crate::abi::{ENTRY_SYMBOL, ModuleEntry, ModuleHeader};
use crate::refusal::{Refusal, check_header};
use elg_ui::View;
use libloading::Library;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Why a module was not loaded.
#[derive(Debug)]
pub enum LoadError {
    /// There is no such file.
    Missing(PathBuf),
    /// The file could not be copied.
    Copy(String),
    /// The system could not load the library: it is not one, or something it needs is not there.
    Open(String),
    /// It is a library, and has no entry of a module.
    NoEntry,
    /// It is a module, and not one that this app can use.
    Refused(Refusal),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(path) => write!(f, "{} is not there", path.display()),
            Self::Copy(why) => write!(f, "the module can't be copied: {why}"),
            Self::Open(why) => write!(
                f,
                "the module can't be loaded: {why}. If it needs a library of Elegance that the app does not have, build the app again and restart it"
            ),
            Self::NoEntry => {
                f.write_str("this library is not a module of Elegance: it has no entry")
            }
            Self::Refused(refusal) => refusal.fmt(f),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<Refusal> for LoadError {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

/// A preview that a module has, with what was copied of it.
#[derive(Clone)]
pub struct ModulePreview {
    pub name: String,
    pub file: String,
    pub line: u32,
    body: fn() -> View,
}

impl ModulePreview {
    /// Makes the view. It runs the module's code, and so is called where app code is.
    pub fn view(&self) -> View {
        (self.body)()
    }
}

/// A module that was loaded.
#[derive(Clone)]
pub struct Module {
    root: Option<fn() -> View>,
    previews: Vec<ModulePreview>,
    copy: PathBuf,
    library: &'static Library,
}

impl Module {
    /// Makes the view of the app, if the module has one.
    pub fn root(&self) -> Option<View> {
        self.root.map(|root| root())
    }

    pub fn has_root(&self) -> bool {
        self.root.is_some()
    }

    pub fn previews(&self) -> &[ModulePreview] {
        &self.previews
    }

    /// The copy that was loaded.
    pub fn copy(&self) -> &Path {
        &self.copy
    }

    /// The library, for what the tests ask of it.
    #[doc(hidden)]
    pub fn library(&self) -> &'static Library {
        self.library
    }
}

/// Loads modules from copies in a folder of its own.
pub struct Loader {
    folder: PathBuf,
    loaded: u32,
}

static LOADERS: AtomicU32 = AtomicU32::new(0);

impl Loader {
    /// A loader whose copies are in a folder of the temporary files, named for the process and for it.
    /// What an earlier process left under the same name is cleared.
    pub fn new() -> Self {
        let folder = std::env::temp_dir().join(format!(
            "elg-hot-reload-{}-{}",
            std::process::id(),
            LOADERS.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = std::fs::remove_dir_all(&folder);

        Self { folder, loaded: 0 }
    }

    /// The folder of the copies.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Copies the file and loads the copy as a module, if it is one that this app can use.
    /// `app_hash` is the hash of the layout of the types that the app shares with it, 0 for none.
    ///
    /// The code of the module runs as it is asked for its entry: a file that is not made by
    /// `module!` of a build of this app is not safe to load.
    pub fn load(&mut self, path: &Path, app_hash: u64) -> Result<Module, LoadError> {
        if !path.is_file() {
            return Err(LoadError::Missing(path.to_owned()));
        }

        std::fs::create_dir_all(&self.folder)
            .map_err(|error| LoadError::Copy(error.to_string()))?;

        self.loaded += 1;

        let name = path.file_name().map_or_else(
            || "module".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let copy = self.folder.join(format!("{}-{name}", self.loaded));

        std::fs::copy(path, &copy).map_err(|error| LoadError::Copy(error.to_string()))?;

        // SAFETY: loading a library runs its initialisers, which is what a module is; see above.
        let library =
            unsafe { Library::new(&copy) }.map_err(|error| LoadError::Open(error.to_string()))?;
        // Never closed: it lives as long as the process, so that nothing of it can be called after it
        // is gone.
        let library: &'static Library = Box::leak(Box::new(library));

        // SAFETY: the symbol is looked for by the name that `module!` exports, with the signature
        // that it has; a library that has one of that name and another signature is not one of ours.
        let entry =
            unsafe { library.get::<unsafe extern "C" fn() -> *const ModuleEntry>(ENTRY_SYMBOL) }
                .map_err(|_| LoadError::NoEntry)?;

        // SAFETY: as above; this is the call that makes the module's entry.
        let pointer = unsafe { entry() };

        if pointer.is_null() {
            return Err(Refusal::NotAModule.into());
        }

        // SAFETY: the header is at the start of the entry, and is read before anything else of it,
        // as plain numbers.
        let header = unsafe { std::ptr::read(pointer.cast::<ModuleHeader>()) };

        check_header(&header, app_hash)?;

        // SAFETY: the header says that the entry is of this interface and this build, and as big as
        // the one this app reads.
        let entry = unsafe { &*pointer };
        // A module with no previews may say so with no pointer at all, which is no slice.
        let previews = if entry.previews_len == 0 || entry.previews.is_null() {
            Vec::new()
        } else {
            // SAFETY: `previews` is `previews_len` entries, in memory of the module, which is not
            // unmapped.
            unsafe { std::slice::from_raw_parts(entry.previews, entry.previews_len) }
                .iter()
                .map(|preview| ModulePreview {
                    // SAFETY: the strings are in memory of the module, as the entry says.
                    name: unsafe { preview.name() },
                    // SAFETY: as above.
                    file: unsafe { preview.file() },
                    line: preview.line,
                    body: preview.body,
                })
                .collect()
        };

        Ok(Module {
            root: entry.root,
            previews,
            copy,
            library,
        })
    }
}

impl Default for Loader {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        // The copies are of no use to anyone else. Where a file that is loaded cannot be deleted, it is
        // left, and the next process of the same number clears it.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_not_there_is_missing_and_what_is_not_a_library_cannot_be_opened() {
        let mut loader = Loader::new();

        assert!(matches!(
            loader.load(Path::new("/no/such/module.so"), 0),
            Err(LoadError::Missing(_))
        ));

        let text = loader.folder().with_extension("txt");

        std::fs::write(&text, b"not a library").unwrap();

        assert!(matches!(loader.load(&text, 0), Err(LoadError::Open(_))));

        std::fs::remove_file(text).ok();
    }

    #[test]
    fn every_error_says_what_it_is() {
        for error in [
            LoadError::Missing("a".into()),
            LoadError::Copy("x".to_owned()),
            LoadError::Open("y".to_owned()),
            LoadError::NoEntry,
            LoadError::Refused(Refusal::OtherBuild),
        ] {
            assert!(!error.to_string().is_empty());
        }
    }

    #[test]
    fn two_loaders_have_folders_of_their_own_and_the_folder_goes_with_the_loader() {
        let (first, second) = (Loader::new(), Loader::new());

        assert_ne!(first.folder(), second.folder());

        let folder = first.folder().to_owned();

        std::fs::create_dir_all(&folder).unwrap();
        drop(first);

        assert!(!folder.exists());
    }
}
