//! What a module gives an app, in memory that both read.
//!
//! The module exports one symbol, `elg_module_entry`, which gives a pointer to a [`ModuleEntry`]. Its
//! first part is only numbers of a fixed width, so that an app can read it, and refuse the module,
//! before it trusts anything that is a Rust type: those come after, and only from a module that has
//! passed [`check_header`](crate::check_header).

use elg_ui::View;

/// What a header starts with: "ELGRMOD" and a zero.
pub const MAGIC: u64 = u64::from_be_bytes(*b"ELGRMOD\0");

/// The version of the interface of this module, which changes with what is in this file.
pub const ABI_VERSION: u32 = 1;

/// The name of the symbol that a module exports.
pub const ENTRY_SYMBOL: &[u8] = b"elg_module_entry";

/// The numbers at the start of a module's entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct ModuleHeader {
    pub magic: u64,
    pub abi: u32,
    /// How many bytes the whole entry is, this header and what follows it.
    pub size: u32,
    /// [`BUILD_ID`](crate::BUILD_ID) of the module.
    pub build_id: u64,
    /// The token of the process, as the module's copy of `elg-core` says it: not the app's when
    /// the module has a copy of its own.
    pub token: u64,
    /// The hash of the layout of the types that the module shares with the app, 0 for none.
    pub app_hash: u64,
}

impl ModuleHeader {
    /// The header that code built here makes.
    pub fn current(app_hash: u64) -> Self {
        Self {
            magic: MAGIC,
            abi: ABI_VERSION,
            size: size_of::<ModuleEntry>() as u32,
            build_id: crate::BUILD_ID,
            token: elg_core::process_token(),
            app_hash,
        }
    }
}

/// A preview that a module has: a name and a view.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct PreviewEntry {
    pub name: *const u8,
    pub name_len: usize,
    /// The file the preview is in, and its line, for the person who looks for it.
    pub file: *const u8,
    pub file_len: usize,
    pub line: u32,
    pub body: fn() -> View,
}

/// What a module is.
#[repr(C)]
pub struct ModuleEntry {
    pub header: ModuleHeader,
    /// The view of the whole app, if the module has one.
    pub root: Option<fn() -> View>,
    pub previews: *const PreviewEntry,
    pub previews_len: usize,
}

/// A value that is only read, for a `static`.
pub struct Shared<T>(pub T);

// SAFETY: what is kept in one is made once, and only read: the pointers in an entry are to statics
// of the module, and the functions are code of the module.
unsafe impl<T> Sync for Shared<T> {}

// SAFETY: as above; nothing in an entry is tied to the thread that made it.
unsafe impl<T> Send for Shared<T> {}

impl PreviewEntry {
    /// The name of the preview, copied: the module's memory is not the app's to keep.
    ///
    /// # Safety
    /// The entry must be one that a module made and that is still mapped.
    pub unsafe fn name(&self) -> String {
        // SAFETY: `name` is `name_len` bytes of a static of the module, which is UTF-8.
        let bytes = unsafe { std::slice::from_raw_parts(self.name, self.name_len) };

        String::from_utf8_lossy(bytes).into_owned()
    }

    /// The file of the preview, copied.
    ///
    /// # Safety
    /// As [`name`](Self::name).
    pub unsafe fn file(&self) -> String {
        // SAFETY: as in `name`.
        let bytes = unsafe { std::slice::from_raw_parts(self.file, self.file_len) };

        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Defines what a module of views is: the one symbol that it exports.
///
/// ```ignore
/// // The root view of an app, and previews with names.
/// elg_hot_reload::module!(root_view, previews: ["Empty" => empty, "Full" => full]);
///
/// // With the hash of the types that it shares with the app.
/// elg_hot_reload::module!(root_view, app_hash = elg_hot_reload::layout_hash!(Store));
///
/// // Previews only.
/// elg_hot_reload::module!(previews: ["Empty" => empty]);
/// ```
///
/// A function given takes nothing and returns something that is a view. It must be used in the crate
/// of the module: a symbol that was defined in a library that the module links would be found on
/// that library, and not on the module.
#[macro_export]
macro_rules! module {
    (previews: [$($name:literal => $preview:path),* $(,)?] $(,)?) => {
        $crate::__module_entry!(None, 0, [$($name => $preview),*]);
    };
    ($root:path $(, app_hash = $hash:expr)? $(, previews: [$($name:literal => $preview:path),* $(,)?])? $(,)?) => {
        $crate::__module_entry!(
            Some(|| $crate::__private::IntoView::into_view($root())),
            0 $(+ $hash)?,
            [$($($name => $preview),*)?]
        );
    };
}

/// What [`module!`] expands to, which is not for use.
#[doc(hidden)]
#[macro_export]
macro_rules! __module_entry {
    ($root:expr, $hash:expr, [$($name:literal => $preview:path),*]) => {
        #[unsafe(no_mangle)]
        #[allow(improper_ctypes_definitions)]
        pub extern "C" fn elg_module_entry() -> *const $crate::abi::ModuleEntry {
            static PREVIEWS: $crate::abi::Shared<
                [$crate::abi::PreviewEntry; { [$($name),*].len() }],
            > = $crate::abi::Shared([$($crate::abi::PreviewEntry {
                name: $name.as_ptr(),
                name_len: $name.len(),
                file: file!().as_ptr(),
                file_len: file!().len(),
                line: line!(),
                body: || $crate::__private::IntoView::into_view($preview()),
            }),*]);
            // Made when it is first asked for, as the token is the process's, and is not known before.
            static ENTRY: ::std::sync::OnceLock<$crate::abi::Shared<$crate::abi::ModuleEntry>> =
                ::std::sync::OnceLock::new();

            &ENTRY
                .get_or_init(|| {
                    $crate::abi::Shared($crate::abi::ModuleEntry {
                        header: $crate::abi::ModuleHeader::current($hash),
                        root: $root,
                        previews: PREVIEWS.0.as_ptr(),
                        previews_len: PREVIEWS.0.len(),
                    })
                })
                .0
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn the_header_is_numbers_of_a_fixed_width_in_a_fixed_place() {
        assert_eq!(offset_of!(ModuleHeader, magic), 0);
        assert_eq!(offset_of!(ModuleHeader, abi), 8);
        assert_eq!(offset_of!(ModuleHeader, size), 12);
        assert_eq!(offset_of!(ModuleHeader, build_id), 16);
        assert_eq!(offset_of!(ModuleHeader, token), 24);
        assert_eq!(offset_of!(ModuleHeader, app_hash), 32);
        assert_eq!(size_of::<ModuleHeader>(), 40);

        // What follows the header is read only after it was checked, and starts where it ends.
        assert_eq!(offset_of!(ModuleEntry, header), 0);
        assert!(offset_of!(ModuleEntry, root) >= 40);
    }

    #[test]
    fn the_magic_is_a_word_that_can_be_read_in_a_dump() {
        assert_eq!(&MAGIC.to_be_bytes(), b"ELGRMOD\0");
    }
}
