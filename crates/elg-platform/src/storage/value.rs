//! What can be saved under a key.

/// A value of the key-value store: text, a number, a yes or no, or bytes.
///
/// An app gives and gets its own types. For one that is not here, such as an enum of themes, write
/// `From<Theme> for Value` and [`FromValue`] for it.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    /// A number that was given as an integer.
    Integer(i64),
    /// A number that was given as a floating-point one.
    Number(f64),
    Bool(bool),
    Bytes(Vec<u8>),
}

impl Value {
    /// What the value is, for a message.
    pub(super) fn describe(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Integer(_) | Self::Number(_) => "a number",
            Self::Bool(_) => "a boolean",
            Self::Bytes(_) => "bytes",
        }
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<&String> for Value {
    fn from(text: &String) -> Self {
        Self::Text(text.clone())
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<Vec<u8>> for Value {
    fn from(bytes: Vec<u8>) -> Self {
        Self::Bytes(bytes)
    }
}

impl From<&[u8]> for Value {
    fn from(bytes: &[u8]) -> Self {
        Self::Bytes(bytes.to_vec())
    }
}

/// A type that a saved value can be read as.
pub trait FromValue: Sized {
    /// Reads `value`, or gives nothing where it is not of this type or does not fit it.
    fn from_value(value: Value) -> Option<Self>;
}

impl FromValue for Value {
    fn from_value(value: Value) -> Option<Self> {
        Some(value)
    }
}

impl FromValue for String {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }
}

impl FromValue for bool {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Bool(value) => Some(value),
            _ => None,
        }
    }
}

impl FromValue for Vec<u8> {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }
}

/// The largest integer that every smaller one can be told apart from in an `f64`, and in an `f32`.
const EXACT: i64 = 1 << f64::MANTISSA_DIGITS;
const EXACT_IN_F32: i64 = 1 << f32::MANTISSA_DIGITS;

impl FromValue for f64 {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Number(number) => Some(number),
            Value::Integer(integer) if (-EXACT..=EXACT).contains(&integer) => Some(integer as f64),
            _ => None,
        }
    }
}

/// A number that was saved as an `f64` is rounded, and one that is too large for an `f32` is not read as one.
impl FromValue for f32 {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Number(number) => {
                let rounded = number as f32;

                (rounded.is_finite() || !number.is_finite()).then_some(rounded)
            }
            Value::Integer(integer) if (-EXACT_IN_F32..=EXACT_IN_F32).contains(&integer) => {
                Some(integer as f32)
            }
            _ => None,
        }
    }
}

impl From<f64> for Value {
    fn from(number: f64) -> Self {
        Self::Number(number)
    }
}

impl From<f32> for Value {
    fn from(number: f32) -> Self {
        Self::Number(f64::from(number))
    }
}

/// The integer that `value` is: one that was saved as a floating-point number too, where it is whole.
fn integer(value: Value) -> Option<i64> {
    match value {
        Value::Integer(integer) => Some(integer),
        Value::Number(number) if number.fract() == 0.0 && number.abs() <= EXACT as f64 => {
            Some(number as i64)
        }
        _ => None,
    }
}

// Not `u64`, `usize` and wider ones: they hold numbers that an `i64` does not.
macro_rules! integers {
    ($($kind:ty),*) => {$(
        impl From<$kind> for Value {
            fn from(integer: $kind) -> Self {
                Self::Integer(i64::from(integer))
            }
        }

        impl FromValue for $kind {
            fn from_value(value: Value) -> Option<Self> {
                integer(value).and_then(|integer| Self::try_from(integer).ok())
            }
        }
    )*};
}

integers!(i8, i16, i32, i64, u8, u16, u32);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_read_as_the_type_it_was_saved_as() {
        assert_eq!(String::from_value("Hello".into()), Some("Hello".to_owned()));
        assert_eq!(f64::from_value(0.1_f64.into()), Some(0.1));
        assert_eq!(f32::from_value(0.1_f32.into()), Some(0.1));
        assert_eq!(i64::from_value(i64::MIN.into()), Some(i64::MIN));
        assert_eq!(bool::from_value(true.into()), Some(true));
        assert_eq!(
            Vec::<u8>::from_value(vec![0_u8, 255].into()),
            Some(vec![0, 255])
        );
    }

    #[test]
    fn a_number_is_read_as_the_other_kind_only_where_nothing_is_lost() {
        assert_eq!(f64::from_value(240.into()), Some(240.0));
        assert_eq!(i32::from_value(240.0.into()), Some(240));

        assert_eq!(i32::from_value(240.5.into()), None);
        assert_eq!(u8::from_value(256.into()), None);
        assert_eq!(u32::from_value((-1).into()), None);
        assert_eq!(f64::from_value(i64::MAX.into()), None);
        assert_eq!(f32::from_value(EXACT_IN_F32.into()), Some(16_777_216.0));
        assert_eq!(f32::from_value((EXACT_IN_F32 + 1).into()), None);
        assert_eq!(f32::from_value(1e300.into()), None);
        assert_eq!(f32::from_value(f64::INFINITY.into()), Some(f32::INFINITY));
        assert_eq!(i64::from_value(f64::NAN.into()), None);
        assert_eq!(i64::from_value(f64::INFINITY.into()), None);
    }

    #[test]
    fn a_value_is_not_read_as_what_it_is_not() {
        assert_eq!(f64::from_value("240".into()), None);
        assert_eq!(String::from_value(240.into()), None);
        assert_eq!(bool::from_value(1.into()), None);
        assert_eq!(Vec::<u8>::from_value("bytes".into()), None);
    }
}
