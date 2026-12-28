//! The Keychain of macOS: a generic password for each secret, with the id of the app as its service and the key as its
//! account.
//!
//! macOS lets the program that made an item read it, and asks the person before another one may. Which program it is
//! it knows by the signature, so an unsigned one that was built again is another program.

use super::secrets::Keychain;
use crate::storage::{AppId, Secret, SecretError};
use elg_core::Error;
use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType};
use objc2_security::{
    SecCopyErrorMessageString, SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate,
    SecKeychain, kSecAttrAccount, kSecAttrService, kSecClass, kSecClassGenericPassword,
    kSecReturnData, kSecValueData,
};
use std::ptr::{NonNull, null, null_mut};

/// What the calls answer (`SecBase.h`).
const SUCCESS: i32 = 0;
const NOT_FOUND: i32 = -25300;
const DUPLICATE: i32 = -25299;
const USER_CANCELED: i32 = -128;
const AUTH_FAILED: i32 = -25293;
const INTERACTION_NOT_ALLOWED: i32 = -25308;
const INTERACTION_REQUIRED: i32 = -25315;
const NOT_AVAILABLE: i32 = -25291;
const NO_SUCH_KEYCHAIN: i32 = -25294;
const NO_DEFAULT_KEYCHAIN: i32 = -25307;
/// The bit of a keychain's state that says that it is unlocked (`kSecUnlockStateStatus`).
const UNLOCKED: u32 = 1;

type Attributes = CFRetained<CFDictionary<CFString, CFType>>;

#[derive(Default)]
pub(super) struct MacKeychain;

impl Keychain for MacKeychain {
    fn get(&self, app: &AppId, key: &str) -> Result<Option<Secret>, SecretError> {
        // SAFETY: a constant of the framework, which is there from when it is loaded and never changes.
        let return_data = unsafe { kSecReturnData };
        let query = item(app, key, &[(return_data, CFBoolean::new(true))]);
        let mut found: *const CFType = null();

        // SAFETY: the query has the types that its keys ask for, and `found` is there for the result.
        let status = unsafe { SecItemCopyMatching(query.as_opaque(), &mut found) };
        let Some(()) = found_or_error(status)? else {
            return Ok(None);
        };
        let found = NonNull::new(found.cast_mut())
            // SAFETY: the call gives an object that is ours to release.
            .map(|found| unsafe { CFRetained::from_raw(found) });

        found
            .as_deref()
            .and_then(|found| found.downcast_ref::<CFData>())
            .and_then(|data| String::from_utf8(data.to_vec()).ok())
            .map(|text| Some(Secret::from(text)))
            .ok_or_else(|| {
                Error::resource("what the Keychain has under this key is no text").into()
            })
    }

    fn set(&self, app: &AppId, key: &str, secret: &Secret) -> Result<(), SecretError> {
        let data = CFData::from_bytes(secret.expose().as_bytes());
        // SAFETY: as in `get`.
        let value = unsafe { kSecValueData };
        let new: Attributes = CFDictionary::from_slices(&[value], &[&data]);
        let update = || {
            // SAFETY: both have the types that their keys ask for.
            unsafe { SecItemUpdate(item(app, key, &[]).as_opaque(), new.as_opaque()) }
        };

        if found_or_error(update())?.is_some() {
            return Ok(());
        }

        // SAFETY: as above, and no result is asked for.
        let status =
            unsafe { SecItemAdd(item(app, key, &[(value, &data)]).as_opaque(), null_mut()) };

        // Another copy of the app was faster.
        let status = if status == DUPLICATE {
            update()
        } else {
            status
        };

        done(status)
    }

    fn remove(&self, app: &AppId, key: &str) -> Result<(), SecretError> {
        // SAFETY: the query has the types that its keys ask for.
        let status = unsafe { SecItemDelete(item(app, key, &[]).as_opaque()) };

        found_or_error(status).map(|_| ())
    }
}

/// The attributes that name the item of `key`, and `more`.
fn item(app: &AppId, key: &str, more: &[(&CFString, &CFType)]) -> Attributes {
    let (service, account) = (CFString::from_str(app.folded()), CFString::from_str(key));
    // SAFETY: constants of the framework, as in `get`.
    let (class, password, service_key, account_key) = unsafe {
        (
            kSecClass,
            kSecClassGenericPassword,
            kSecAttrService,
            kSecAttrAccount,
        )
    };
    let mut keys = vec![class, service_key, account_key];
    let mut values: Vec<&CFType> = vec![password, &service, &account];

    for (key, value) in more {
        keys.push(key);
        values.push(value);
    }

    CFDictionary::from_slices(&keys, &values)
}

/// None where there is no such item.
fn found_or_error(status: i32) -> Result<Option<()>, SecretError> {
    match status {
        NOT_FOUND => Ok(None),
        status => done(status).map(Some),
    }
}

/// Whether the keychain that new items go to is there and locked.
fn is_locked() -> bool {
    let mut state = 0;
    // The calls that name a keychain are deprecated, and no other tells whether one is locked.
    #[allow(deprecated)]
    // SAFETY: none stands for the default keychain, and `state` is there for the result.
    let status = unsafe { SecKeychain::status(None, NonNull::from(&mut state)) };

    status == SUCCESS && state & UNLOCKED == 0
}

fn done(status: i32) -> Result<(), SecretError> {
    Err(match status {
        SUCCESS => return Ok(()),
        // The answer as well where the keychain is locked and no question could be shown.
        AUTH_FAILED if is_locked() => SecretError::Locked,
        USER_CANCELED | AUTH_FAILED => SecretError::Refused,
        INTERACTION_NOT_ALLOWED | INTERACTION_REQUIRED => SecretError::Locked,
        NOT_AVAILABLE | NO_SUCH_KEYCHAIN | NO_DEFAULT_KEYCHAIN => {
            SecretError::Unavailable("this person has no keychain on this Mac".to_owned())
        }
        status => {
            // SAFETY: the second argument is reserved, and is null.
            let text = unsafe { SecCopyErrorMessageString(status, null_mut()) }
                .map_or_else(String::new, |text| text.to_string());

            Error::platform(format!("the Keychain answered {status}: {text}")).into()
        }
    })
}
