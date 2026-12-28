//! Minimal zero-dependency RFC 8259 JSON encoding and decoding helpers for WebView storage
//! (`localStorage` / `sessionStorage`) JS evaluation bridges.

use super::{WebStorageKind, WebViewError};

/// Encodes `text` as a JSON string literal (including surrounding quotes) safe for embedding inside
/// JavaScript source code. Also escapes U+2028 and U+2029 so the literal is safe in any JS parser.
pub fn encode_json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn storage_object_name(kind: WebStorageKind) -> &'static str {
    match kind {
        WebStorageKind::Local => "localStorage",
        WebStorageKind::Session => "sessionStorage",
    }
}

/// Builds a JS snippet that reads one key from `localStorage` or `sessionStorage`, returning a
/// JSON string or `null`.
pub fn storage_get_script(kind: WebStorageKind, key: &str) -> String {
    let obj = storage_object_name(kind);
    let key_js = encode_json_string(key);
    format!("(function(){{ return window.{obj}.getItem({key_js}); }})()")
}

/// Builds a JS snippet that writes one key/value pair into `localStorage` or `sessionStorage`.
pub fn storage_set_script(kind: WebStorageKind, key: &str, value: &str) -> String {
    let obj = storage_object_name(kind);
    let key_js = encode_json_string(key);
    let val_js = encode_json_string(value);
    format!("(function(){{ window.{obj}.setItem({key_js}, {val_js}); }})()")
}

/// Builds a JS snippet that removes one key from `localStorage` or `sessionStorage`.
pub fn storage_remove_script(kind: WebStorageKind, key: &str) -> String {
    let obj = storage_object_name(kind);
    let key_js = encode_json_string(key);
    format!("(function(){{ window.{obj}.removeItem({key_js}); }})()")
}

/// Builds a JS snippet that returns all keys of `localStorage` or `sessionStorage` as a JSON
/// array of strings.
pub fn storage_keys_script(kind: WebStorageKind) -> String {
    let obj = storage_object_name(kind);
    format!(
        "(function(){{ const s = window.{obj}; const out = []; for (let i = 0; i < s.length; i++) {{ out.push(s.key(i)); }} return out; }})()"
    )
}

/// Builds a JS snippet that returns all `[key, value]` pairs of `localStorage` or
/// `sessionStorage` as a JSON array of 2-element string arrays.
pub fn storage_entries_script(kind: WebStorageKind) -> String {
    let obj = storage_object_name(kind);
    format!(
        "(function(){{ const s = window.{obj}; const out = []; for (let i = 0; i < s.length; i++) {{ const k = s.key(i); out.push([k, s.getItem(k) ?? '']); }} return out; }})()"
    )
}

/// Builds a JS snippet that clears all entries from `localStorage` or `sessionStorage`.
pub fn storage_clear_script(kind: WebStorageKind) -> String {
    let obj = storage_object_name(kind);
    format!("(function(){{ window.{obj}.clear(); }})()")
}

struct JsonCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonCursor<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), WebViewError> {
        self.skip_ws();
        if self.peek() == Some(expected) {
            self.pos += 1;
            Ok(())
        } else {
            Err(WebViewError::ScriptFailed(format!(
                "unexpected JSON token at offset {}",
                self.pos
            )))
        }
    }

    fn expect_eof(&mut self) -> Result<(), WebViewError> {
        self.skip_ws();
        if self.pos == self.bytes.len() {
            Ok(())
        } else {
            Err(WebViewError::ScriptFailed(format!(
                "trailing JSON data at offset {}",
                self.pos
            )))
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, WebViewError> {
        if self.pos + 4 > self.bytes.len() {
            return Err(WebViewError::ScriptFailed(
                "truncated \\u escape in JSON string".to_owned(),
            ));
        }
        let hex = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| WebViewError::ScriptFailed("invalid UTF-8 in \\u escape".to_owned()))?;
        let val = u16::from_str_radix(hex, 16)
            .map_err(|_| WebViewError::ScriptFailed(format!("invalid hex escape \\u{hex}")))?;
        self.pos += 4;
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<String, WebViewError> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let Some(esc) = self.peek() else {
                    return Err(WebViewError::ScriptFailed(
                        "unterminated JSON escape".to_owned(),
                    ));
                };
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let first = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&first) {
                            if self.pos + 2 > self.bytes.len()
                                || self.bytes[self.pos] != b'\\'
                                || self.bytes[self.pos + 1] != b'u'
                            {
                                return Err(WebViewError::ScriptFailed(
                                    "unpaired high surrogate in JSON string".to_owned(),
                                ));
                            }
                            self.pos += 2;
                            let second = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&second) {
                                return Err(WebViewError::ScriptFailed(
                                    "invalid low surrogate in JSON string".to_owned(),
                                ));
                            }
                            let code = 0x10000
                                + ((u32::from(first) - 0xD800) << 10)
                                + (u32::from(second) - 0xDC00);
                            let ch = char::from_u32(code).ok_or_else(|| {
                                WebViewError::ScriptFailed("invalid Unicode scalar".to_owned())
                            })?;
                            out.push(ch);
                        } else if let Some(ch) = char::from_u32(u32::from(first)) {
                            out.push(ch);
                        } else {
                            return Err(WebViewError::ScriptFailed(
                                "unpaired surrogate in JSON string".to_owned(),
                            ));
                        }
                    }
                    other => {
                        return Err(WebViewError::ScriptFailed(format!(
                            "unknown JSON escape \\{}",
                            other as char
                        )));
                    }
                }
            } else {
                // Consume a valid UTF-8 character directly from the underlying `&str`.
                let rest = std::str::from_utf8(&self.bytes[self.pos..])
                    .map_err(|_| WebViewError::ScriptFailed("invalid UTF-8 in JSON".to_owned()))?;
                let ch = rest.chars().next().ok_or_else(|| {
                    WebViewError::ScriptFailed("unexpected end of JSON string".to_owned())
                })?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err(WebViewError::ScriptFailed(
            "unterminated JSON string".to_owned(),
        ))
    }

    fn try_null(&mut self) -> bool {
        self.skip_ws();
        if self.bytes[self.pos..].starts_with(b"null") {
            self.pos += 4;
            true
        } else {
            false
        }
    }
}

/// Parses a JSON value representing `Option<String>` (`null` or `"..."`).
pub fn parse_json_optional_string(input: &str) -> Result<Option<String>, WebViewError> {
    let mut cursor = JsonCursor::new(input);
    let value = if cursor.try_null() {
        None
    } else {
        Some(cursor.parse_string()?)
    };
    cursor.expect_eof()?;
    Ok(value)
}

/// Parses a JSON array of strings (`["a", "b"]`).
pub fn parse_json_string_array(input: &str) -> Result<Vec<String>, WebViewError> {
    let mut cursor = JsonCursor::new(input);
    cursor.expect_byte(b'[')?;
    cursor.skip_ws();
    let mut out = Vec::new();
    if cursor.peek() == Some(b']') {
        cursor.pos += 1;
        cursor.expect_eof()?;
        return Ok(out);
    }
    loop {
        out.push(cursor.parse_string()?);
        cursor.skip_ws();
        match cursor.peek() {
            Some(b',') => cursor.pos += 1,
            Some(b']') => {
                cursor.pos += 1;
                break;
            }
            _ => {
                return Err(WebViewError::ScriptFailed(format!(
                    "expected ',' or ']' in JSON array at offset {}",
                    cursor.pos
                )));
            }
        }
    }
    cursor.expect_eof()?;
    Ok(out)
}

/// Parses a JSON array of `[key, value]` string pairs (`[["k", "v"]]`).
pub fn parse_json_string_pairs(input: &str) -> Result<Vec<(String, String)>, WebViewError> {
    let mut cursor = JsonCursor::new(input);
    cursor.expect_byte(b'[')?;
    cursor.skip_ws();
    let mut out = Vec::new();
    if cursor.peek() == Some(b']') {
        cursor.pos += 1;
        cursor.expect_eof()?;
        return Ok(out);
    }
    loop {
        cursor.expect_byte(b'[')?;
        let key = cursor.parse_string()?;
        cursor.expect_byte(b',')?;
        let value = cursor.parse_string()?;
        cursor.expect_byte(b']')?;
        out.push((key, value));

        cursor.skip_ws();
        match cursor.peek() {
            Some(b',') => cursor.pos += 1,
            Some(b']') => {
                cursor.pos += 1;
                break;
            }
            _ => {
                return Err(WebViewError::ScriptFailed(format!(
                    "expected ',' or ']' in JSON pairs array at offset {}",
                    cursor.pos
                )));
            }
        }
    }
    cursor.expect_eof()?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_string_round_trip_handles_escapes_unicode_and_surrogate_pairs() {
        let original = "hello \"world\" \\ line1\nline2\t\x01\u{2028}rocket: \u{1F680}";
        let encoded = encode_json_string(original);
        assert!(!encoded.contains('\n'));
        assert!(!encoded.contains('\u{2028}'));
        assert_eq!(
            parse_json_optional_string(&encoded).unwrap(),
            Some(original.to_owned())
        );

        // Surrogate pair directly in JSON (`\uD83D\uDE80` = U+1F680).
        assert_eq!(
            parse_json_optional_string(r#""\uD83D\uDE80""#).unwrap(),
            Some("\u{1F680}".to_owned())
        );
        assert_eq!(parse_json_optional_string(" null ").unwrap(), None);
        assert!(parse_json_optional_string("123").is_err());
        assert!(parse_json_optional_string(r#""unterminated"#).is_err());
    }

    #[test]
    fn json_array_and_pair_parsers_handle_empty_and_nested_values() {
        assert_eq!(parse_json_string_array("[]").unwrap(), Vec::<String>::new());
        assert_eq!(
            parse_json_string_array(r#"["theme", "a\"b"]"#).unwrap(),
            vec!["theme".to_owned(), "a\"b".to_owned()]
        );

        assert_eq!(
            parse_json_string_pairs("[]").unwrap(),
            Vec::<(String, String)>::new()
        );
        assert_eq!(
            parse_json_string_pairs(r#"[["k1", "v1"], ["k\n2", "v\\2"]]"#).unwrap(),
            vec![
                ("k1".to_owned(), "v1".to_owned()),
                ("k\n2".to_owned(), "v\\2".to_owned()),
            ]
        );
        assert!(parse_json_string_pairs(r#"[["only-one"]]"#).is_err());
    }
}
