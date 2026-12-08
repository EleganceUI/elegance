//! Lenient UTF-8 decoding.
//!
//! Invalid input never fails: each maximal invalid subpart decodes to one U+FFFD, which is what
//! [`String::from_utf8_lossy`] does too.

use std::borrow::Cow;

/// The replacement character that stands for each invalid subpart.
pub const REPLACEMENT: u32 = 0xFFFD;

/// Decodes the character that starts at `bytes[*at]` and moves `*at` past it.
///
/// An invalid or truncated sequence decodes to [`REPLACEMENT`] and consumes its maximal valid
/// prefix, at least one byte. Never reads outside `bytes`. Does nothing and returns
/// [`REPLACEMENT`] when `*at` is already at the end.
pub fn decode_utf8(bytes: &[u8], at: &mut usize) -> u32 {
    let Some(&lead) = bytes.get(*at) else {
        return REPLACEMENT;
    };
    *at += 1;
    // (continuation byte count, first continuation byte range, code point bits in the lead)
    let (count, first, bits) = match lead {
        0x00..=0x7F => return u32::from(lead),
        0xC2..=0xDF => (1, 0x80..=0xBF, lead & 0x1F),
        0xE0 => (2, 0xA0..=0xBF, lead & 0x0F),
        0xED => (2, 0x80..=0x9F, lead & 0x0F),
        0xE1..=0xEC | 0xEE..=0xEF => (2, 0x80..=0xBF, lead & 0x0F),
        0xF0 => (3, 0x90..=0xBF, lead & 0x07),
        0xF4 => (3, 0x80..=0x8F, lead & 0x07),
        0xF1..=0xF3 => (3, 0x80..=0xBF, lead & 0x07),
        _ => return REPLACEMENT,
    };
    let mut code = u32::from(bits);
    for index in 0..count {
        let range = if index == 0 {
            first.clone()
        } else {
            0x80..=0xBF
        };
        match bytes.get(*at) {
            Some(byte) if range.contains(byte) => {
                code = (code << 6) | u32::from(byte & 0x3F);
                *at += 1;
            }
            _ => return REPLACEMENT,
        }
    }
    code
}

/// Whether `bytes` is well-formed UTF-8.
pub fn is_valid_utf8(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok()
}

/// `bytes` as text, with every invalid subpart replaced. Borrows when nothing needs replacing.
pub fn valid_utf8(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_all(bytes: &[u8]) -> Vec<u32> {
        let mut at = 0;
        let mut out = Vec::new();
        while at < bytes.len() {
            out.push(decode_utf8(bytes, &mut at));
        }
        out
    }

    #[test]
    fn decodes_well_formed_text() {
        let text = "aé€😀";
        let expected: Vec<u32> = text.chars().map(u32::from).collect();
        assert_eq!(decode_all(text.as_bytes()), expected);
    }

    #[test]
    fn each_maximal_subpart_is_one_replacement() {
        assert_eq!(decode_all(&[0xE2, 0x82]), [REPLACEMENT]);
        assert_eq!(decode_all(&[0xC0, 0xAF]), [REPLACEMENT, REPLACEMENT]);
        assert_eq!(decode_all(&[0xED, 0xA0, 0x80]), [REPLACEMENT; 3]);
        assert_eq!(decode_all(&[0xF0, 0x9F, 0x41]), [REPLACEMENT, 0x41]);
    }

    #[test]
    fn decoding_at_the_end_reads_nothing() {
        let mut at = 2;
        assert_eq!(decode_utf8(b"ab", &mut at), REPLACEMENT);
        assert_eq!(at, 2);
    }

    #[test]
    fn matches_lossy_conversion_for_every_short_byte_string() {
        let interesting = [
            0x00, 0x41, 0x7F, 0x80, 0x9F, 0xA0, 0xBF, 0xC0, 0xC2, 0xDF, 0xE0, 0xE1, 0xED, 0xEE,
            0xF0, 0xF1, 0xF4, 0xF5, 0xFF,
        ];
        let mut cases: Vec<Vec<u8>> = vec![vec![]];
        for _ in 0..4 {
            let longer: Vec<Vec<u8>> = cases
                .iter()
                .flat_map(|prefix| {
                    interesting
                        .iter()
                        .map(move |&b| [prefix.as_slice(), &[b]].concat())
                })
                .collect();
            for case in &longer {
                let lossy: Vec<u32> = String::from_utf8_lossy(case)
                    .chars()
                    .map(u32::from)
                    .collect();
                assert_eq!(decode_all(case), lossy, "{case:02X?}");
            }
            cases = longer;
        }
    }

    #[test]
    fn valid_text_is_borrowed() {
        assert!(matches!(valid_utf8(b"abc"), Cow::Borrowed("abc")));
        assert_eq!(valid_utf8(&[b'a', 0xFF]), "a\u{FFFD}");
        assert!(is_valid_utf8("é".as_bytes()));
        assert!(!is_valid_utf8(&[0xC0, 0xAF]));
    }
}
