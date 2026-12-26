//! Opening external URLs, opening local paths, and revealing files in the system file manager.

use crate::desktop::session::try_ui_backend;
use elg_core::{Error, ErrorKind};
use std::path::Path;

/// Opens `url` in the system's default browser or handler (or a new browser tab on the web).
///
/// Rejects empty URLs, URLs containing whitespace or control characters, and schemes outside
/// `http`, `https`, `mailto`, and `tel` (use [`open_path`] for local files).
pub fn open_url(url: &str) -> Result<(), Error> {
    let url = validate_url(url)?;
    let backend = try_ui_backend()?;

    backend.open_url(url)
}

/// Opens `path` with the system's default application.
pub fn open_path(path: impl AsRef<Path>) -> Result<(), Error> {
    let path = validate_path(path.as_ref())?;
    let backend = try_ui_backend()?;

    backend.open_path(path)
}

/// Reveals `path` in the system file manager (Finder on macOS, Explorer on Windows, or the desktop
/// file manager on Linux).
pub fn reveal_in_file_manager(path: impl AsRef<Path>) -> Result<(), Error> {
    let path = validate_path(path.as_ref())?;
    let backend = try_ui_backend()?;

    backend.reveal_in_file_manager(path)
}

/// Validates an external URL before handing it to an OS launcher or browser.
pub(crate) fn validate_url(url: &str) -> Result<&str, Error> {
    if url.is_empty() {
        return Err(Error::new(ErrorKind::Usage, "URL must not be empty"));
    }

    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(Error::new(
            ErrorKind::Usage,
            "URL must not contain control characters or whitespace",
        ));
    }

    let Some((scheme, rest)) = url.split_once(':') else {
        return Err(Error::new(
            ErrorKind::Usage,
            "URL must include a valid scheme",
        ));
    };

    if !is_valid_scheme(scheme) {
        return Err(Error::new(ErrorKind::Usage, "URL scheme is invalid"));
    }

    let scheme_lower = scheme.to_ascii_lowercase();

    match scheme_lower.as_str() {
        "http" | "https" => {
            let Some(after_slashes) = rest.strip_prefix("//") else {
                return Err(Error::new(
                    ErrorKind::Usage,
                    "http and https URLs must include '://' and a host",
                ));
            };
            let host = after_slashes
                .split(['/', '?', '#'])
                .next()
                .unwrap_or_default();

            if host.is_empty() {
                return Err(Error::new(
                    ErrorKind::Usage,
                    "http and https URLs must include a non-empty host",
                ));
            }
        }
        "mailto" | "tel" => {
            if rest.is_empty() {
                return Err(Error::new(
                    ErrorKind::Usage,
                    format!("{scheme_lower} URL must not be empty after ':'"),
                ));
            }
        }
        _ => {
            return Err(Error::new(
                ErrorKind::Usage,
                format!("unsupported or unsafe URL scheme '{scheme_lower}'"),
            ));
        }
    }

    Ok(url)
}

fn is_valid_scheme(scheme: &str) -> bool {
    let mut bytes = scheme.bytes();

    let Some(first) = bytes.next() else {
        return false;
    };

    if !first.is_ascii_alphabetic() {
        return false;
    }

    bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

/// Validates a local path before passing it to an OS launcher.
pub(crate) fn validate_path(path: &Path) -> Result<&Path, Error> {
    if path.as_os_str().is_empty() {
        return Err(Error::new(ErrorKind::Usage, "path must not be empty"));
    }

    if path.to_string_lossy().contains('\0') {
        return Err(Error::new(
            ErrorKind::Usage,
            "path must not contain NUL characters",
        ));
    }

    Ok(path)
}

/// Encodes an absolute POSIX-style path as a `file://` URI for `org.freedesktop.FileManager1`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn encode_file_uri(path: &str) -> String {
    let mut uri = String::from("file://");

    for byte in path.bytes() {
        let keep =
            byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'.' | b'_' | b'~' | b':');

        if keep {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }

    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_http_https_mailto_and_tel_urls_pass_validation() {
        for url in [
            "https://example.com",
            "https://example.com/docs?page=1#top",
            "http://localhost:8080/health",
            "HTTPS://EXAMPLE.COM/path",
            "mailto:hello@example.com",
            "tel:+15551234567",
        ] {
            assert_eq!(validate_url(url).unwrap(), url);
        }
    }

    #[test]
    fn empty_unsafe_or_malformed_urls_are_rejected() {
        for bad in [
            "",
            "   ",
            "example.com",
            "https://",
            "https:///no-host",
            "http://example.com/has space",
            "https://example.com/\nnewline",
            "https://example.com/\0null",
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "data:text/html,<h1>hi</h1>",
            "vbscript:msgbox(1)",
            "file:///etc/passwd",
            "mailto:",
            "tel:",
            "-flag",
        ] {
            let err = validate_url(bad).expect_err(&format!("expected rejection for {bad:?}"));

            assert_eq!(err.kind(), ErrorKind::Usage, "for {bad:?}");
        }
    }

    #[test]
    fn empty_or_nul_paths_are_rejected() {
        assert_eq!(
            validate_path(Path::new("")).unwrap_err().kind(),
            ErrorKind::Usage
        );
        assert_eq!(
            validate_path(Path::new("foo\0bar")).unwrap_err().kind(),
            ErrorKind::Usage
        );
        assert!(validate_path(Path::new("/tmp/report.txt")).is_ok());
    }

    #[test]
    fn file_uri_percent_encodes_spaces_and_special_characters() {
        assert_eq!(
            encode_file_uri("/home/user/My Docs/a#1%2.txt"),
            "file:///home/user/My%20Docs/a%231%252.txt"
        );
    }
}
