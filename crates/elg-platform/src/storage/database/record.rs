//! A record: values by the names of their fields.

use super::DatabaseError;
use crate::storage::{FromValue, Value};
use elg_core::{Error, Result};
use std::collections::BTreeMap;

/// The largest record, with the names of its fields (64 MiB). A file that is larger belongs in the file system.
pub const MAX_RECORD_BYTES: usize = 64 * 1024 * 1024;

/// What the bytes of a record begin with, which says how the rest is written.
const FORMAT: u8 = 1;
const TEXT: u8 = b't';
const INTEGER: u8 = b'i';
const NUMBER: u8 = b'n';
const BOOL: u8 = b'b';
const BYTES: u8 = b'x';

/// A record of a table: a value for each of its fields. Records of a table need not have the same fields.
///
/// ```
/// # use elg_platform::storage::database::Record;
/// # fn main() -> Result<(), elg_core::Error> {
/// let note = Record::new().with("id", 1).with("title", "Milk").with("done", false);
///
/// assert_eq!(note.require::<String>("title")?, "Milk");
/// assert_eq!(note.get::<String>("folder")?, None);
/// # Ok(())
/// # }
/// ```
///
/// For a type of your own, write `From<Note> for Record`, which is what [`Database::put`](super::Database::put) takes,
/// and `TryFrom<Record> for Note`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Record {
    fields: BTreeMap<String, Value>,
}

impl Record {
    /// A record without fields.
    pub fn new() -> Self {
        Self::default()
    }

    /// The record with `value` in the field `name`.
    pub fn with(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.set(name, value);

        self
    }

    /// Puts `value` in the field `name`, in place of the one it had.
    pub fn set(&mut self, name: &str, value: impl Into<Value>) {
        self.fields.insert(name.to_owned(), value.into());
    }

    /// Takes the field `name` out.
    pub fn remove(&mut self, name: &str) -> Option<Value> {
        self.fields.remove(name)
    }

    /// The value of the field `name`, and none where the record has no such field. A value that cannot be read as a `T`
    /// is an error.
    pub fn get<T: FromValue>(&self, name: &str) -> Result<Option<T>> {
        let Some(value) = self.fields.get(name) else {
            return Ok(None);
        };

        T::from_value(value.clone()).map(Some).ok_or_else(|| {
            Error::usage(format!(
                "the field {name:?} is {} and cannot be read as {}",
                value.describe(),
                std::any::type_name::<T>()
            ))
        })
    }

    /// The value of a field that every record has: one without it is an error.
    pub fn require<T: FromValue>(&self, name: &str) -> Result<T> {
        self.get(name)?
            .ok_or_else(|| Error::resource(format!("the record has no field {name:?}")))
    }

    /// The names of the fields and their values, in the order of the names.
    pub fn fields(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.fields
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }

    pub(super) fn value(&self, name: &str) -> Option<&Value> {
        self.fields.get(name)
    }

    /// The record as a backend keeps it.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = vec![FORMAT];

        for (name, value) in &self.fields {
            write_long(name.as_bytes(), &mut bytes)?;

            match value {
                Value::Text(text) => {
                    bytes.push(TEXT);
                    write_long(text.as_bytes(), &mut bytes)?;
                }
                Value::Integer(integer) => {
                    bytes.push(INTEGER);
                    bytes.extend(integer.to_le_bytes());
                }
                Value::Number(number) => {
                    bytes.push(NUMBER);
                    bytes.extend(number.to_le_bytes());
                }
                Value::Bool(value) => bytes.extend([BOOL, u8::from(*value)]),
                Value::Bytes(value) => {
                    bytes.push(BYTES);
                    write_long(value, &mut bytes)?;
                }
            }

            if bytes.len() > MAX_RECORD_BYTES {
                return Err(too_large());
            }
        }

        Ok(bytes)
    }

    /// Reads what [`to_bytes`](Self::to_bytes) wrote.
    pub fn from_bytes(bytes: &[u8]) -> std::result::Result<Self, DatabaseError> {
        let mut rest = bytes;

        read_record(&mut rest)
            .filter(|_| rest.is_empty())
            .ok_or_else(|| DatabaseError::Damaged("a record cannot be read".to_owned()))
    }
}

fn too_large() -> Error {
    Error::usage(format!("a record has at most {MAX_RECORD_BYTES} bytes"))
}

/// Writes the length of `value` and `value`. One that makes the record too large is not copied first.
fn write_long(value: &[u8], bytes: &mut Vec<u8>) -> Result<()> {
    let room = MAX_RECORD_BYTES.saturating_sub(bytes.len());
    let length = u32::try_from(value.len())
        .ok()
        .filter(|_| value.len() <= room)
        .ok_or_else(too_large)?;

    bytes.extend(length.to_le_bytes());
    bytes.extend(value);

    Ok(())
}

fn read_record(rest: &mut &[u8]) -> Option<Record> {
    let mut fields = BTreeMap::new();

    if read::<1>(rest)? != [FORMAT] {
        return None;
    }

    while !rest.is_empty() {
        let name = String::from_utf8(read_long(rest)?).ok()?;
        let value = match read::<1>(rest)? {
            [TEXT] => Value::Text(String::from_utf8(read_long(rest)?).ok()?),
            [INTEGER] => Value::Integer(i64::from_le_bytes(read(rest)?)),
            [NUMBER] => Value::Number(f64::from_le_bytes(read(rest)?)),
            [BOOL] => Value::Bool(match read::<1>(rest)? {
                [0] => false,
                [1] => true,
                _ => return None,
            }),
            [BYTES] => Value::Bytes(read_long(rest)?),
            _ => return None,
        };

        fields.insert(name, value);
    }

    Some(Record { fields })
}

fn read<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
    let (value, after) = rest.split_first_chunk()?;

    *rest = after;

    Some(*value)
}

fn read_long(rest: &mut &[u8]) -> Option<Vec<u8>> {
    let length = u32::from_le_bytes(read(rest)?) as usize;
    let (value, after) = rest.split_at_checked(length)?;

    *rest = after;

    Some(value.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_kind() -> Record {
        Record::new()
            .with("text", "ü🙂\0")
            .with("integer", i64::MIN)
            .with("number", -0.1)
            .with("bool", true)
            .with("bytes", vec![0_u8, 255])
            .with("", "")
    }

    #[test]
    fn a_record_is_read_back_as_it_was() {
        for record in [Record::new(), every_kind()] {
            let bytes = record.to_bytes().unwrap();

            assert_eq!(Record::from_bytes(&bytes), Ok(record));
        }
    }

    #[test]
    fn what_is_cut_off_or_is_no_record_is_damaged_and_never_a_panic() {
        let bytes = every_kind().to_bytes().unwrap();

        for end in 0..bytes.len() {
            // A cut between two fields leaves a record with fewer of them.
            if let Ok(record) = Record::from_bytes(&bytes[..end]) {
                assert!(record.fields().count() < 6);
            }
        }

        for junk in [
            &[] as &[u8],
            &[2],
            &[1, 255, 255, 255, 255],
            &[1, 0, 0, 0, 0, b'?'],
            // A boolean that is neither.
            &[1, 0, 0, 0, 0, BOOL, 2],
        ] {
            assert!(matches!(
                Record::from_bytes(junk),
                Err(DatabaseError::Damaged(_))
            ));
        }
    }

    #[test]
    fn a_record_that_is_too_large_is_an_error() {
        let record = Record::new().with("bytes", vec![0_u8; MAX_RECORD_BYTES]);

        assert!(record.to_bytes().is_err());
    }

    #[test]
    fn a_field_of_another_type_is_an_error_and_a_missing_one_is_none() {
        let record = every_kind();

        assert!(record.get::<bool>("text").is_err());
        assert_eq!(record.get::<bool>("missing"), Ok(None));
        assert!(record.require::<bool>("missing").is_err());
        assert_eq!(record.require("bool"), Ok(true));
    }
}
