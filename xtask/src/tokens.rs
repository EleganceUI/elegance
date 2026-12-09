//! `cargo xtask design-tokens [--check]`: writes the table of the design tokens that the view layer
//! ships, from the two token files of the specification, or checks that it is what they say.
//!
//! Only names and values go into the table. The files are read with a small JSON reader here, so
//! that nothing but this task depends on one.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

const DESIGN: &str = "spec/assets/views/design-tokens.json";
const CLASSIC: &str = "spec/assets/views/classic-tokens-2.json";
const TABLE: &str = "crates/elg-ui/src/tokens/default_tokens.rs";

/// What a JSON file holds.
#[derive(Debug, Clone, PartialEq)]
enum Json {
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
                        Some(b'n') => out.push(b'\n'),
                        Some(b't') => out.push(b'\t'),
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

fn parse(text: &str) -> Result<Json, String> {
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
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members.get(key),
            _ => None,
        }
    }

    fn text(&self) -> Result<&str, String> {
        match self {
            Json::String(text) => Ok(text),
            other => Err(format!("{other:?} is not text")),
        }
    }

    fn number(&self) -> Result<f64, String> {
        match self {
            Json::Number(number) => Ok(*number),
            other => Err(format!("{other:?} is not a number")),
        }
    }
}

/// A colour as red, green, blue and alpha bytes in one number.
fn colour(text: &str) -> Result<String, String> {
    let digits = text.strip_prefix('#').ok_or("a colour starts with #")?;
    let value = u32::from_str_radix(digits, 16).map_err(|e| format!("{text}: {e}"))?;

    match digits.len() {
        6 => Ok(format!("0x{:08X}", (value << 8) | 0xFF)),
        8 => Ok(format!("0x{value:08X}")),
        _ => Err(format!("{text} has the wrong length")),
    }
}

fn float(number: f64) -> String {
    format!("{number:?}")
}

/// One value of a token for one color scheme, as Rust.
fn scheme_value(kind: &str, value: &Json) -> Result<String, String> {
    match kind {
        "colour" => Ok(format!("Value::Colour({})", colour(value.text()?)?)),
        "opacity" => Ok(format!("Value::Opacity({})", float(value.number()?))),
        "fill" => {
            let Json::Array(layers) = value else {
                return Err("a fill is a list of layers".to_owned());
            };
            let mut out = String::from("Value::Fill(&[");

            for layer in layers {
                let base = colour(layer.get("base").ok_or("a layer has a base")?.text()?)?;
                let opacity = layer
                    .get("opacity")
                    .ok_or("a layer has an opacity")?
                    .number()?;

                write!(out, "({base}, {}), ", float(opacity)).map_err(|e| e.to_string())?;
            }

            out.push_str("])");

            Ok(out)
        }
        other => Err(format!("{other} has no value for a color scheme")),
    }
}

/// The two values of one token, for the light scheme and the dark one.
fn token_line(token: &Json) -> Result<String, String> {
    let name = token.get("name").ok_or("a token has a name")?.text()?;
    let kind = token.get("kind").ok_or("a token has a kind")?.text()?;
    let number = |key: &str| -> Result<f64, String> {
        token
            .get(key)
            .ok_or_else(|| format!("{name} has no {key}"))?
            .number()
    };

    let value = match kind {
        "colour" | "fill" | "opacity" => {
            let (light, dark) = match (token.get("light"), token.get("dark"), token.get("value")) {
                (Some(light), Some(dark), _) => (light.clone(), dark.clone()),
                (None, None, Some(both)) => (both.clone(), both.clone()),
                _ => return Err(format!("{name} has no value for both schemes")),
            };

            format!(
                "Def::Schemes({}, {})",
                scheme_value(kind, &light).map_err(|e| format!("{name}: {e}"))?,
                scheme_value(kind, &dark).map_err(|e| format!("{name}: {e}"))?
            )
        }
        "length" => format!("Def::Both(Value::Length({}))", float(number("value")?)),
        "font_size" => format!("Def::Both(Value::FontSize({}))", float(number("value")?)),
        "font_weight" => format!("Def::Both(Value::FontWeight({}))", number("value")? as u16),
        "shadow" => {
            let color = colour(token.get("color").ok_or("a shadow has a color")?.text()?)?;

            format!(
                "Def::Both(Value::Shadow {{ x: {}, y: {}, blur: {}, color: {color}, opacity: {} }})",
                float(number("x")?),
                float(number("y")?),
                float(number("blur")?),
                float(number("opacity")?)
            )
        }
        other => return Err(format!("{name} has the unknown kind {other}")),
    };

    Ok(format!("    ({name:?}, {value}),\n"))
}

fn tokens_of(path: &str) -> Result<Vec<Json>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let file = parse(&text).map_err(|e| format!("{path}: {e}"))?;

    match file.get("tokens") {
        Some(Json::Array(tokens)) => Ok(tokens.clone()),
        _ => Err(format!("{path} has no list of tokens")),
    }
}

/// What the table file says.
fn table() -> Result<String, String> {
    let mut out = String::from(
        "//! The tokens of the default token set, from the token files of the specification.\n\
         //!\n\
         //! Written by `cargo xtask design-tokens`; do not edit it. It holds names and values only.\n\n\
         use super::{Def, Value};\n\n",
    );

    for (name, path) in [("DESIGN", DESIGN), ("CLASSIC", CLASSIC)] {
        writeln!(out, "pub(super) static {name}: &[(&str, Def)] = &[")
            .map_err(|e| e.to_string())?;

        for token in tokens_of(path)? {
            out.push_str(&token_line(&token)?);
        }

        out.push_str("];\n\n");
    }

    Ok(out.trim_end().to_owned() + "\n")
}

/// Writes the table, or with `check` says whether it is what the files give.
pub fn design_tokens(check: bool) -> bool {
    if !Path::new(DESIGN).exists() || !Path::new(CLASSIC).exists() {
        eprintln!("xtask: the specification is not here, so the design tokens are not checked");

        return true;
    }

    let wanted = match table() {
        Ok(wanted) => wanted,
        Err(error) => {
            eprintln!("xtask: {error}");

            return false;
        }
    };

    if check {
        if std::fs::read_to_string(TABLE).is_ok_and(|have| have == wanted) {
            return true;
        }

        eprintln!(
            "xtask: {TABLE} is not what the token files say; run `cargo xtask design-tokens`"
        );

        return false;
    }

    match std::fs::write(TABLE, wanted) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("xtask: {TABLE}: {error}");

            false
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

    #[test]
    fn colours_are_red_green_blue_and_alpha_in_one_number() {
        assert_eq!(colour("#0A84FF").as_deref(), Ok("0x0A84FFFF"));
        assert_eq!(colour("#F7F7FA33").as_deref(), Ok("0xF7F7FA33"));
        assert!(colour("0A84FF").is_err());
        assert!(colour("#0A84F").is_err());
        assert!(colour("#GGGGGG").is_err());
    }

    #[test]
    fn a_token_becomes_a_line_with_its_values_for_both_schemes() {
        let token = |text: &str| token_line(&parse(text).expect("json"));

        assert_eq!(
            token(r##"{"name": "a.b", "kind": "length", "value": 8}"##).as_deref(),
            Ok("    (\"a.b\", Def::Both(Value::Length(8.0))),\n")
        );
        assert_eq!(
            token(r##"{"name": "a.c", "kind": "colour", "light": "#000000", "dark": "#FFFFFF"}"##)
                .as_deref(),
            Ok(
                "    (\"a.c\", Def::Schemes(Value::Colour(0x000000FF), Value::Colour(0xFFFFFFFF))),\n"
            )
        );
        assert_eq!(
            token(r##"{"name": "a.d", "kind": "opacity", "value": 0.4}"##).as_deref(),
            Ok("    (\"a.d\", Def::Schemes(Value::Opacity(0.4), Value::Opacity(0.4))),\n")
        );
        assert!(token(r##"{"name": "a.e", "kind": "weird", "value": 1}"##).is_err());
        assert!(token(r##"{"name": "a.f", "kind": "colour", "light": "#000000"}"##).is_err());
    }
}
