//! What a record is found by, and its bytes.

use crate::storage::Value;
use elg_core::{Error, Result};

/// The bytes that a value begins with, by what it is. They decide the order of values of different kinds, and are all
/// less than [`AFTER_ALL`].
const BOOL: u8 = 0x10;
const NUMBER: u8 = 0x20;
const TEXT: u8 = 0x30;
const BYTES: u8 = 0x40;

/// A byte that no value begins with: a key with it at its end is after all that begin with the key.
const AFTER_ALL: u8 = 0xff;

/// The value that a record is found by, or the values, in their order, where an index has several fields.
///
/// It is made of a value, or of a tuple of them: `"inbox"`, `42`, `("inbox", 42)`.
///
/// Keys are in this order: `false`, `true`, numbers, text, bytes. Numbers are in the order of their size, whether they
/// were given as an integer or not, and `1` and `1.0` are the same key. Text is in the order of its characters (their
/// code points), as `str` is in Rust, and not in that of a language: `"Z"` is before `"a"`.
#[derive(Debug, Clone, PartialEq)]
pub struct Key(Vec<Value>);

impl Key {
    /// A key of any number of values. One of none is refused where it is used, as it would mean every record.
    pub fn of(values: impl IntoIterator<Item = Value>) -> Self {
        Self(values.into_iter().collect())
    }

    /// The key as bytes, whose order is that of the keys. The bytes of a key with fewer values are those that the ones
    /// of a longer key begin with.
    pub(super) fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.0.is_empty() {
            return Err(Error::usage("a key has a value or more"));
        }

        let mut bytes = Vec::new();

        for value in &self.0 {
            write(value, &mut bytes)?;
        }

        Ok(bytes)
    }

    /// The least bytes that are greater than those of every key that begins with this one.
    pub(super) fn end_to_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = self.to_bytes()?;

        bytes.push(AFTER_ALL);

        Ok(bytes)
    }
}

impl<T: Into<Value>> From<T> for Key {
    fn from(value: T) -> Self {
        Self(vec![value.into()])
    }
}

impl<A: Into<Value>, B: Into<Value>> From<(A, B)> for Key {
    fn from((a, b): (A, B)) -> Self {
        Self(vec![a.into(), b.into()])
    }
}

impl<A: Into<Value>, B: Into<Value>, C: Into<Value>> From<(A, B, C)> for Key {
    fn from((a, b, c): (A, B, C)) -> Self {
        Self(vec![a.into(), b.into(), c.into()])
    }
}

fn write(value: &Value, bytes: &mut Vec<u8>) -> Result<()> {
    match value {
        Value::Bool(value) => bytes.extend([BOOL, u8::from(*value)]),
        Value::Integer(integer) => {
            let nearest = *integer as f64;
            // At most 512, which is half of the distance between two of the largest.
            let rest = i128::from(*integer) - nearest as i128;

            write_number(nearest, rest as i16, bytes);
        }
        Value::Number(number) if number.is_nan() => {
            return Err(Error::usage("a key cannot be NaN, which has no order"));
        }
        // Zero has two signs, and is one key.
        Value::Number(number) => write_number(number + 0.0, 0, bytes),
        Value::Text(text) => write_bytes(TEXT, text.as_bytes(), bytes),
        Value::Bytes(value) => write_bytes(BYTES, value, bytes),
    }

    Ok(())
}

/// Writes the number that `nearest` and `rest` make together: an `f64` alone does not tell all integers apart.
fn write_number(nearest: f64, rest: i16, bytes: &mut Vec<u8>) {
    let bits = nearest.to_bits();
    // A number is a sign and a size. Those with a sign are in the reverse order of their bits, and before the others.
    let ordered = if bits >> 63 == 1 {
        !bits
    } else {
        bits | (1 << 63)
    };

    bytes.push(NUMBER);
    bytes.extend(ordered.to_be_bytes());
    bytes.extend((rest as u16 ^ 0x8000).to_be_bytes());
}

/// Writes `value` with a zero at its end, so that what is shorter is first. A zero in it is followed by a byte that no
/// value begins with, which tells it from the end.
fn write_bytes(kind: u8, value: &[u8], bytes: &mut Vec<u8>) {
    bytes.push(kind);

    for byte in value {
        bytes.push(*byte);

        if *byte == 0 {
            bytes.push(AFTER_ALL);
        }
    }

    bytes.push(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(key: impl Into<Key>) -> Vec<u8> {
        key.into().to_bytes().unwrap()
    }

    #[test]
    fn the_order_of_the_bytes_is_that_of_the_values() {
        let most: i64 = 1 << 53;
        let in_order: Vec<Key> = vec![
            false.into(),
            true.into(),
            f64::NEG_INFINITY.into(),
            i64::MIN.into(),
            (i64::MIN + 1).into(),
            (-1.5).into(),
            (-1).into(),
            (-f64::MIN_POSITIVE).into(),
            0.into(),
            0.5.into(),
            1.into(),
            1.5.into(),
            2.into(),
            most.into(),
            // As an `f64` it is the one before it.
            (most + 1).into(),
            (most + 2).into(),
            (i64::MAX - 1).into(),
            i64::MAX.into(),
            f64::INFINITY.into(),
            "".into(),
            "\0".into(),
            "\0a".into(),
            "Z".into(),
            "a".into(),
            "a\0".into(),
            "a\0b".into(),
            "ab".into(),
            "b".into(),
            "é".into(),
            // The order of UTF-16, which is that of a browser, has these two the other way round.
            "\u{ffff}".into(),
            "🙂".into(),
            Vec::<u8>::new().into(),
            vec![0_u8].into(),
            vec![0_u8, 1].into(),
            vec![1_u8].into(),
            vec![255_u8].into(),
        ];
        let written: Vec<Vec<u8>> = in_order.iter().map(|key| key.to_bytes().unwrap()).collect();

        for (at, pair) in written.windows(2).enumerate() {
            assert!(pair[0] < pair[1], "{:?}", &in_order[at..at + 2]);
        }
    }

    #[test]
    fn a_number_is_one_key_however_it_was_given() {
        assert_eq!(bytes(1), bytes(1.0));
        assert_eq!(bytes(0.0), bytes(-0.0));
        assert_eq!(bytes(0), bytes(-0.0));
        assert!(Key::from(f64::NAN).to_bytes().is_err());
    }

    #[test]
    fn a_key_of_no_values_is_an_error_and_not_the_beginning_of_every_key() {
        assert!(Key::of([]).to_bytes().is_err());
        assert!(Key::of([]).end_to_bytes().is_err());
    }

    #[test]
    fn a_shorter_key_is_before_all_that_begin_with_it_and_its_end_is_after_them() {
        let end = Key::from("a").end_to_bytes().unwrap();

        for longer in [("a", ""), ("a", "\u{10ffff}")] {
            assert!(bytes("a") < bytes(longer) && bytes(longer) < end);
        }

        assert!(bytes(("a", vec![255_u8; 9])) < end);
        // Those that begin with other text are not among them.
        assert!(end < bytes("a\0") && end < bytes(("aa", 1)));
    }
}
