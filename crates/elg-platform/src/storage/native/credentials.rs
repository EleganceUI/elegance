//! The Credential Manager of Windows: a generic credential for each secret, named `<id>/<key>`, that stays on this
//! machine.

use super::secrets::Keychain;
use crate::storage::{AppId, Secret, SecretError};
use elg_core::Error;
use std::fmt::Write;
use windows::Win32::Foundation::{ERROR_NO_SUCH_LOGON_SESSION, ERROR_NOT_FOUND, WIN32_ERROR};
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::core::{HRESULT, HSTRING, PWSTR};

#[derive(Default)]
pub(super) struct CredentialManager;

impl Keychain for CredentialManager {
    fn get(&self, app: &AppId, key: &str) -> Result<Option<Secret>, SecretError> {
        let name = name_of(app, key);
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();

        // SAFETY: the name ends in a zero, and `found` is there for the result.
        let read = unsafe { CredReadW(&name, CRED_TYPE_GENERIC, None, &mut found) };

        if found_or_error(read)?.is_none() || found.is_null() {
            return Ok(None);
        }

        // SAFETY: the call gave a credential, whose blob has as many bytes as it says and can be null with none. It is
        // copied before it is freed, once.
        let bytes = unsafe {
            let credential = &*found;
            let bytes = if credential.CredentialBlob.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(
                    credential.CredentialBlob,
                    credential.CredentialBlobSize as usize,
                )
                .to_vec()
            };

            CredFree(found.cast());

            bytes
        };

        String::from_utf8(bytes)
            .map(|text| Some(Secret::from(text)))
            .map_err(|_| {
                Error::resource("what the Credential Manager has under this key is no text").into()
            })
    }

    fn set(&self, app: &AppId, key: &str, secret: &Secret) -> Result<(), SecretError> {
        let name = name_of(app, key);
        // What the Credential Manager shows as the name of the person.
        let user = HSTRING::from(key);
        let bytes = secret.expose().as_bytes();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(name.as_ptr().cast_mut()),
            UserName: PWSTR(user.as_ptr().cast_mut()),
            // Checked to be at most `MAX_SECRET_BYTES`.
            CredentialBlobSize: bytes.len() as u32,
            CredentialBlob: bytes.as_ptr().cast_mut(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };

        // SAFETY: what the credential points to is there until the call returns, which only reads it.
        unsafe { CredWriteW(&credential, 0) }.map_err(error_of)
    }

    fn remove(&self, app: &AppId, key: &str) -> Result<(), SecretError> {
        // SAFETY: the name ends in a zero.
        let deleted = unsafe { CredDeleteW(&name_of(app, key), CRED_TYPE_GENERIC, None) };

        found_or_error(deleted).map(|_| ())
    }
}

/// The name of the credential. Windows takes letters for the same that have the same upper case, as `a` and `A` and also
/// `σ` and `ς`. So all but the lower case ones of ASCII are percent-encoded.
fn name_of(app: &AppId, key: &str) -> HSTRING {
    let mut name = format!("{}/", app.folded());

    for byte in key.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte) {
            name.push(char::from(byte));
        } else {
            let _ = write!(name, "%{byte:02X}");
        }
    }

    HSTRING::from(name)
}

/// None where there is no such credential.
fn found_or_error(result: windows::core::Result<()>) -> Result<Option<()>, SecretError> {
    match result {
        Err(error) if error.code() == code(ERROR_NOT_FOUND) => Ok(None),
        result => result.map(Some).map_err(error_of),
    }
}

fn error_of(error: windows::core::Error) -> SecretError {
    if error.code() == code(ERROR_NO_SUCH_LOGON_SESSION) {
        return SecretError::Unavailable(
            "this session of Windows has no Credential Manager".to_owned(),
        );
    }

    Error::platform(format!("the Credential Manager: {error}")).into()
}

fn code(error: WIN32_ERROR) -> HRESULT {
    HRESULT::from_win32(error.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn keys_that_windows_would_take_for_the_same_have_names_of_their_own() {
        let app = AppId::new("com.example.notes").unwrap();
        let keys = [
            "k", "K", "\u{212a}", "σ", "ς", "µ", "μ", "a/b", "a%2Fb", "a b",
        ];
        let names: HashSet<String> = keys
            .iter()
            .map(|key| name_of(&app, key).to_string().to_uppercase())
            .collect();

        assert_eq!(names.len(), keys.len());
    }
}
