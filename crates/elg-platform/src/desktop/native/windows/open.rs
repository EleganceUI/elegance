//! Opening URLs, opening local paths, and revealing items in Windows Explorer.

use elg_core::Error;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::Win32::UI::Shell::{
    ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

fn to_wide(value: &std::ffi::OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn shell_open_wide(wide: &[u16], label: &str) -> Result<(), Error> {
    // SAFETY: `wide` is NUL-terminated for the duration of `ShellExecuteW`.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    // Per Win32 documentation, values > 32 indicate success.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(Error::platform(format!(
            "ShellExecuteW failed to open {label} (code {})",
            result.0 as isize
        )))
    }
}

pub(super) fn open_url(url: &str) -> Result<(), Error> {
    let wide = to_wide(std::ffi::OsStr::new(url));

    shell_open_wide(&wide, "URL")
}

pub(super) fn open_path(path: &Path) -> Result<(), Error> {
    if !path.exists() {
        return Err(Error::platform(format!(
            "path does not exist: {}",
            path.display()
        )));
    }

    let wide = to_wide(path.as_os_str());

    shell_open_wide(&wide, "path")
}

pub(super) fn reveal_in_file_manager(path: &Path) -> Result<(), Error> {
    if !path.exists() {
        return Err(Error::platform(format!(
            "path does not exist: {}",
            path.display()
        )));
    }

    let resolved = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let wide = to_wide(resolved.as_os_str());

    // SAFETY: `wide` is NUL-terminated; `pidl` is freed with `ILFree` if non-null.
    unsafe {
        let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));

        if pidl.is_null() {
            return Err(Error::platform(format!(
                "could not resolve shell item for {}",
                resolved.display()
            )));
        }

        let result = SHOpenFolderAndSelectItems(pidl, None, 0);

        ILFree(Some(pidl.cast()));

        result
            .map_err(|error| Error::platform(format!("could not reveal path in Explorer: {error}")))
    }
}
