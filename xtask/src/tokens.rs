//! `cargo xtask design-tokens [--check]`: writes the table of the design tokens that the view layer
//! ships, from the two token files in `assets/tokens`, or checks that it is what they say.
//!
//! Only names and values go into the table. The files are read with a small JSON reader here, so
//! that nothing but this task depends on one.

use crate::json::{Json, parse};
use std::fmt::Write as _;
use std::path::Path;

const DESIGN: &str = "assets/tokens/design-tokens.json";
const CLASSIC: &str = "assets/tokens/classic-tokens-2.json";
const TABLE: &str = "crates/elg-ui/src/styles/tokens/default_tokens.rs";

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

/// The background of the app in the light and in the dark scheme, as the token file says them
/// (`classic.color.background`): what a page paints before the app has drawn anything.
pub fn background_colours() -> Result<(String, String), String> {
    background_colours_in(Path::new("."))
}

/// [`background_colours`] for the repository at `root`.
fn background_colours_in(root: &Path) -> Result<(String, String), String> {
    let tokens = tokens_of(&root.join(CLASSIC).to_string_lossy())?;
    let token = tokens
        .iter()
        .find(|token| {
            token.get("name").and_then(|name| name.text().ok()) == Some("classic.color.background")
        })
        .ok_or_else(|| format!("{CLASSIC} has no classic.color.background"))?;
    let scheme = |name: &str| {
        token
            .get(name)
            .and_then(|value| value.text().ok())
            .map(str::to_owned)
            .ok_or_else(|| format!("classic.color.background has no {name} colour"))
    };

    Ok((scheme("light")?, scheme("dark")?))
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
        "//! The tokens of the default token set, from the token files in `assets/tokens`.\n\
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
        eprintln!("xtask: the token files are not in assets/tokens");

        return false;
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
    fn the_background_of_the_app_is_read_for_both_schemes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let (light, dark) = background_colours_in(&root).expect("the classic tokens");

        assert!(light.starts_with('#') && dark.starts_with('#'));
        assert_ne!(light, dark);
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
