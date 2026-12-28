//! A value as text, for a store that holds nothing else: a file, and the storage of a browser.

use super::Value;

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Writes `value` as one letter for what it is, a colon, and the value: `n:240`.
pub fn value_to_text(value: &Value) -> String {
    match value {
        Value::Text(text) => format!("t:{text}"),
        Value::Integer(integer) => format!("i:{integer}"),
        // The shortest text that is read as the same number.
        Value::Number(number) => format!("n:{number}"),
        Value::Bool(value) => format!("b:{value}"),
        Value::Bytes(bytes) => format!("x:{}", to_base64(bytes)),
    }
}

/// Reads what [`value_to_text`] wrote, or nothing where `text` is anything else.
pub fn value_from_text(text: &str) -> Option<Value> {
    let (kind, rest) = text.split_once(':')?;

    match kind {
        "t" => Some(Value::Text(rest.to_owned())),
        "i" => rest.parse().ok().map(Value::Integer),
        "n" => rest.parse().ok().map(Value::Number),
        "b" => rest.parse().ok().map(Value::Bool),
        "x" => from_base64(rest).map(Value::Bytes),
        _ => None,
    }
}

/// Base64 without padding (RFC 4648).
pub(super) fn to_base64(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);

    for chunk in bytes.chunks(3) {
        let byte = |at: usize| u32::from(chunk.get(at).copied().unwrap_or(0));
        let bits = (byte(0) << 16) | (byte(1) << 8) | byte(2);

        for digit in 0..=chunk.len() {
            text.push(char::from(DIGITS[(bits >> (18 - 6 * digit)) as usize & 63]));
        }
    }

    text
}

pub(super) fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3 + 2);

    for chunk in text.as_bytes().chunks(4) {
        // A digit has six bits, so one alone makes no byte.
        if chunk.len() == 1 {
            return None;
        }

        let mut bits = 0;

        for (at, digit) in chunk.iter().enumerate() {
            let value = DIGITS.iter().position(|known| known == digit)?;

            bits |= (value as u32) << (18 - 6 * at);
        }

        bytes.extend_from_slice(&bits.to_be_bytes()[1..chunk.len()]);
    }

    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_is_read_back_as_it_was() {
        for value in [
            Value::Text(String::new()),
            Value::Text("a:b\n\"ü\" 🙂\0".to_owned()),
            Value::Integer(i64::MIN),
            Value::Integer(i64::MAX),
            Value::Number(0.1),
            Value::Number(-0.0),
            Value::Number(f64::MAX),
            Value::Number(f64::MIN_POSITIVE),
            Value::Number(f64::INFINITY),
            Value::Bool(true),
            Value::Bool(false),
            Value::Bytes(Vec::new()),
            Value::Bytes((0..=255).collect()),
            Value::Bytes(vec![255]),
            Value::Bytes(vec![255, 254]),
        ] {
            assert_eq!(value_from_text(&value_to_text(&value)), Some(value));
        }
    }

    #[test]
    fn bytes_are_the_base64_that_others_read() {
        assert_eq!(
            value_to_text(&Value::Bytes(b"foobar".to_vec())),
            "x:Zm9vYmFy"
        );
        assert_eq!(value_to_text(&Value::Bytes(b"foob".to_vec())), "x:Zm9vYg");
    }

    #[test]
    fn text_that_nobody_here_wrote_is_no_value() {
        for text in [
            "", "240", "z:1", "i:", "i:1.5", "n:many", "b:yes", "x:A", "x:Zm9v!", "x:ü",
        ] {
            assert_eq!(value_from_text(text), None, "{text:?}");
        }
    }
}
