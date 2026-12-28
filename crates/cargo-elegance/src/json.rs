//! A small JSON reader, so that `cargo-elegance` and `xtask` need no external JSON crate.

use std::collections::BTreeMap;

/// What a JSON file holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn skip_space(&mut self) {
        while self.text.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> Result<(), String> {
        self.skip_space();

        if self.text.get(self.at) == Some(&byte) {
            self.at += 1;

            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", byte as char, self.at))
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip_space();

        match self.text.get(self.at) {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::String(self.string()?)),
            Some(b't') => self.word("true", Json::Bool(true)),
            Some(b'f') => self.word("false", Json::Bool(false)),
            Some(b'n') => self.word("null", Json::Null),
            Some(_) => self.number(),
            None => Err("the file ends too soon".to_owned()),
        }
    }

    fn word(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.text[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();

            Ok(value)
        } else {
            Err(format!("unexpected word at byte {}", self.at))
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.at;

        while self
            .text
            .get(self.at)
            .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E'))
        {
            self.at += 1;
        }

        std::str::from_utf8(&self.text[start..self.at])
            .ok()
            .and_then(|text| text.parse().ok())
            .map(Json::Number)
            .ok_or_else(|| format!("a number is wrong at byte {start}"))
    }

    fn hex4(&mut self) -> Result<u16, String> {
        let Some(bytes) = self.text.get(self.at..self.at + 4) else {
            return Err(format!("incomplete \\u escape at byte {}", self.at));
        };
        let digits = std::str::from_utf8(bytes)
            .map_err(|_| format!("invalid \\u escape at byte {}", self.at))?;
        let value = u16::from_str_radix(digits, 16)
            .map_err(|_| format!("invalid hex in \\u escape at byte {}", self.at))?;

        self.at += 4;

        Ok(value)
    }

    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;

        let mut out = Vec::new();

        loop {
            let Some(&byte) = self.text.get(self.at) else {
                return Err("a string is not closed".to_owned());
            };

            self.at += 1;

            match byte {
                b'"' => break,
                b'\\' => {
                    let escaped = self.text.get(self.at).copied();

                    self.at += 1;

                    match escaped {
                        Some(b'"') => out.push(b'"'),
                        Some(b'\\') => out.push(b'\\'),
                        Some(b'/') => out.push(b'/'),
                        Some(b'b') => out.push(0x08),
                        Some(b'f') => out.push(0x0c),
                        Some(b'n') => out.push(b'\n'),
                        Some(b'r') => out.push(b'\r'),
                        Some(b't') => out.push(b'\t'),
                        Some(b'u') => {
                            let unit = self.hex4()?;
                            let ch = if (0xD800..=0xDBFF).contains(&unit) {
                                if self.text.get(self.at..self.at + 2) != Some(b"\\u") {
                                    return Err(format!(
                                        "unpaired high surrogate at byte {}",
                                        self.at
                                    ));
                                }
                                self.at += 2;
                                let low = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(format!(
                                        "invalid low surrogate at byte {}",
                                        self.at
                                    ));
                                }
                                let code = 0x10000
                                    + ((u32::from(unit) - 0xD800) << 10)
                                    + (u32::from(low) - 0xDC00);
                                char::from_u32(code).ok_or_else(|| {
                                    format!("invalid surrogate pair at byte {}", self.at)
                                })?
                            } else {
                                char::from_u32(u32::from(unit)).ok_or_else(|| {
                                    format!("invalid unicode scalar at byte {}", self.at)
                                })?
                            };
                            let mut buf = [0_u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        other => return Err(format!("an escape {other:?} is not handled")),
                    }
                }
                other => out.push(other),
            }
        }

        String::from_utf8(out).map_err(|e| e.to_string())
    }

    fn array(&mut self) -> Result<Json, String> {
        self.eat(b'[')?;

        let mut items = Vec::new();

        self.skip_space();

        if self.text.get(self.at) == Some(&b']') {
            self.at += 1;

            return Ok(Json::Array(items));
        }

        loop {
            items.push(self.value()?);
            self.skip_space();

            match self.text.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;

                    return Ok(Json::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.at)),
            }
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.eat(b'{')?;

        let mut members = BTreeMap::new();

        self.skip_space();

        if self.text.get(self.at) == Some(&b'}') {
            self.at += 1;

            return Ok(Json::Object(members));
        }

        loop {
            self.skip_space();

            let key = self.string()?;

            self.eat(b':')?;
            members.insert(key, self.value()?);
            self.skip_space();

            match self.text.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;

                    return Ok(Json::Object(members));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.at)),
            }
        }
    }
}

pub fn parse(text: &str) -> Result<Json, String> {
    let mut reader = Reader {
        text: text.as_bytes(),
        at: 0,
    };
    let value = reader.value()?;

    reader.skip_space();

    if reader.at == text.len() {
        Ok(value)
    } else {
        Err(format!("something follows the value at byte {}", reader.at))
    }
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members.get(key),
            _ => None,
        }
    }

    pub fn text(&self) -> Result<&str, String> {
        match self {
            Json::String(text) => Ok(text),
            other => Err(format!("{other:?} is not text")),
        }
    }

    pub fn number(&self) -> Result<f64, String> {
        match self {
            Json::Number(number) => Ok(*number),
            other => Err(format!("{other:?} is not a number")),
        }
    }

    pub fn array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn object(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Json::Object(members) => Some(members),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reader_reads_values_of_every_kind() {
        let value = parse(r#" {"a": [1, -2.5e1, true, false, null], "b": "x\"y\\z", "c": {}} "#)
            .expect("json");

        assert_eq!(
            value.get("a"),
            Some(&Json::Array(vec![
                Json::Number(1.0),
                Json::Number(-25.0),
                Json::Bool(true),
                Json::Bool(false),
                Json::Null
            ]))
        );
        assert_eq!(value.get("b").and_then(|b| b.text().ok()), Some("x\"y\\z"));
        assert_eq!(value.get("c"), Some(&Json::Object(BTreeMap::new())));
    }

    #[test]
    fn the_reader_refuses_what_is_not_json() {
        for bad in [
            "",
            "{",
            "[1,]",
            r#"{"a" 1}"#,
            r#""open"#,
            "1 2",
            "tru",
            r#""\q""#,
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}
