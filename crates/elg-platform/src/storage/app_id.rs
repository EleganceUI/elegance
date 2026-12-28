//! The name that an app saves under.

use elg_core::{Error, ErrorKind, Result};
use std::fmt;
use std::hash::{Hash, Hasher};

/// The longest id, in bytes: it is the name of a folder, with room for what is added to it.
const MAX_BYTES: usize = 155;

/// The name an app has for as long as there are people who use it, in reverse-DNS form (`com.example.notes`): what it
/// saves is found under it. It is not the name of its executable, which can change, and which two apps can share.
///
/// Whether a letter is upper or lower case makes no other id, as it makes no other folder on macOS and Windows.
#[derive(Debug, Clone)]
pub struct AppId {
    written: String,
    folded: String,
}

impl AppId {
    /// Checks `id`: two parts or more with dots between them, each made of ASCII letters, digits, `-` and `_`. Anything
    /// else is a usage error, as what has other characters is not the name of a folder on every system.
    pub fn new(id: &str) -> Result<Self> {
        let parts: Vec<&str> = id.split('.').collect();
        let named = parts.iter().all(|part| is_part(part));

        if parts.len() < 2 || !named || id.len() > MAX_BYTES || is_device(parts[0]) {
            return Err(Error::new(
                ErrorKind::Usage,
                format!(
                    "App::id(): {id:?} is not the id of an app, which is like \"com.example.notes\": two parts or \
                     more with dots between them, of letters, digits, '-' and '_', {MAX_BYTES} characters at most"
                ),
            ));
        }

        Ok(Self {
            written: id.to_owned(),
            folded: id.to_ascii_lowercase(),
        })
    }

    /// The id as the app wrote it.
    pub fn as_str(&self) -> &str {
        &self.written
    }

    /// The id in lower case, which is the same for all ways to write it: what names folders and keys.
    pub fn folded(&self) -> &str {
        &self.folded
    }
}

impl PartialEq for AppId {
    fn eq(&self, other: &Self) -> bool {
        self.folded == other.folded
    }
}

impl Eq for AppId {}

impl Hash for AppId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.folded.hash(state);
    }
}

impl fmt::Display for AppId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.written)
    }
}

fn is_part(part: &str) -> bool {
    !part.is_empty()
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Whether Windows takes a file whose name begins with `part` and a dot for one of its devices.
fn is_device(part: &str) -> bool {
    let part = part.to_ascii_lowercase();
    let numbered = |name: &str| {
        part.strip_prefix(name)
            .is_some_and(|rest| rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit())
    };

    matches!(part.as_str(), "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reverse_dns_name_is_an_id_and_is_kept_as_it_was_written() {
        for id in [
            "com.example.notes",
            "dev.Example.My-App_2",
            "a.b",
            "com.1password",
        ] {
            assert_eq!(AppId::new(id).unwrap().as_str(), id);
        }
    }

    #[test]
    fn what_cannot_name_a_folder_everywhere_is_a_usage_error() {
        let long = format!("com.{}", "a".repeat(MAX_BYTES));

        for id in [
            "",
            "notes",
            "com.",
            ".com",
            "com..notes",
            "com.example.my notes",
            "../../etc",
            "com.example/notes",
            "com.example\\notes",
            "com.exämple",
            "com.example.notes\0",
            "con.example",
            "COM1.example",
            &long,
        ] {
            let error = AppId::new(id).unwrap_err();

            assert_eq!(error.kind(), ErrorKind::Usage, "{id:?}");
        }
    }

    #[test]
    fn the_case_of_a_letter_makes_no_other_id() {
        let one = AppId::new("com.Example.Notes").unwrap();
        let other = AppId::new("com.example.notes").unwrap();

        assert_eq!(one, other);
        assert_eq!(one.folded(), other.folded());
        assert_ne!(one, AppId::new("com.example.notes2").unwrap());
    }
}
